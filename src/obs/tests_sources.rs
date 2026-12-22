//! Audio inputs OBS reports, and the fader level of a chosen input.
use super::*;
use crate::obs::InputVolume;
use std::collections::BTreeMap;
use std::io;
use std::sync::mpsc;

type Peer = Box<dyn FnOnce(WebSocket<TcpStream>) + Send>;

/// Answers the unauthenticated opening of a connection: Hello, Identify, Identified.
fn handshake(socket: &mut WebSocket<TcpStream>) {
    send(socket, json!({"op":0,"d":{"rpcVersion":1}}));
    let identify = read(socket);
    assert_eq!(identify["op"], 1);
    assert_eq!(identify["d"]["eventSubscriptions"], 0);
    send(socket, json!({"op":2,"d":{"negotiatedRpcVersion":1}}));
}

/// One thread per connection: the n-th connection runs the n-th peer. A stray connection that
/// is not a WebSocket upgrade (a port scanner, say) is dropped without using up a peer.
fn serve(peers: Vec<Peer>) -> (ObsConfig, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("ws://{}", listener.local_addr().unwrap());
    let acceptor = thread::spawn(move || {
        let mut running = Vec::new();
        for peer in peers {
            let mut socket = loop {
                let (stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_millis(500)))
                    .unwrap();
                if let Ok(socket) = tungstenite::accept(stream) {
                    break socket;
                }
            };
            for result in [
                socket
                    .get_ref()
                    .set_read_timeout(Some(Duration::from_secs(5))),
                socket
                    .get_ref()
                    .set_write_timeout(Some(Duration::from_secs(5))),
            ] {
                result.unwrap();
            }
            running.push(thread::spawn(move || {
                handshake(&mut socket);
                peer(socket);
            }));
        }
        for peer in running {
            peer.join().unwrap();
        }
    });
    (
        ObsConfig {
            endpoint,
            password: String::new(),
        },
        acceptor,
    )
}

fn reject(socket: &mut WebSocket<TcpStream>, request: &Value, code: u16) {
    send(
        socket,
        json!({"op":7,"d":{
            "requestType":request["d"]["requestType"],"requestId":request["d"]["requestId"],
            "requestStatus":{"result":false,"code":code,"comment":"secret details"}
        }}),
    );
}

fn input(name: &str, kind: &str, index: usize) -> Value {
    json!({"inputName":name,"inputKind":kind,"unversionedInputKind":kind,"inputUuid":name,"inputIndex":index})
}

/// Serves one listing: the input list, then each audio query answered by `has_audio`.
fn listing(inputs: Vec<Value>, audio: Vec<(&'static str, u16)>) -> Peer {
    Box::new(move |mut socket| {
        let list = read(&mut socket);
        assert_eq!(list["d"]["requestType"], "GetInputList");
        assert_eq!(list["d"]["requestData"], json!({}));
        respond(&mut socket, &list, json!({"inputs":inputs}));
        for (name, code) in audio {
            let query = read(&mut socket);
            assert_eq!(query["d"]["requestType"], "GetInputAudioTracks");
            assert_eq!(query["d"]["requestData"], json!({"inputName":name}));
            if code == 100 {
                respond(&mut socket, &query, json!({"inputAudioTracks":{"1":true}}));
            } else {
                reject(&mut socket, &query, code);
            }
        }
    })
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn audio_inputs_keep_only_the_inputs_that_have_audio_in_obs_order() {
    // Given OBS with two capture devices, a media source, a camera and an input that is
    // removed while the list is being read.
    let (config, peer) = serve(vec![listing(
        vec![
            input("Desktop Audio", "pulse_output_capture", 0),
            input("Mic/Aux", "pulse_input_capture", 1),
            input("Camera", "v4l2_input", 2),
            input("Gone", "ffmpeg_source", 3),
            input("Music", "ffmpeg_source", 4),
        ],
        vec![
            ("Desktop Audio", 100),
            ("Mic/Aux", 100),
            // 604: the input does not support audio; 600: it no longer exists.
            ("Camera", 604),
            ("Gone", 600),
            ("Music", 100),
        ],
    )]);
    // When the client lists the audio inputs.
    let result = Client::new(config).audio_inputs();
    // Then only the inputs with audio remain, in OBS's order.
    assert_eq!(
        result.unwrap(),
        names(&["Desktop Audio", "Mic/Aux", "Music"])
    );
    peer.join().unwrap();
}

#[test]
fn audio_inputs_skip_names_a_binding_could_not_store() {
    let long = "x".repeat(513);
    let (config, peer) = serve(vec![Box::new(move |mut socket| {
        let list = read(&mut socket);
        respond(
            &mut socket,
            &list,
            json!({"inputs":[input("Mic", "k", 0), input("Bad\nName", "k", 1), input(&long, "k", 2)]}),
        );
        let query = read(&mut socket);
        assert_eq!(query["d"]["requestData"], json!({"inputName":"Mic"}));
        respond(&mut socket, &query, json!({"inputAudioTracks":{}}));
    })]);
    assert_eq!(Client::new(config).audio_inputs().unwrap(), names(&["Mic"]));
    peer.join().unwrap();
}

#[test]
fn audio_inputs_fail_when_obs_does_not_know_the_audio_request_or_goes_away() {
    // OBS that has no GetInputAudioTracks would otherwise look like "no audio sources".
    let (config, peer) = serve(vec![listing(
        vec![input("Mic", "k", 0)],
        vec![("Mic", 204)],
    )]);
    let error = Client::new(config).audio_inputs().unwrap_err();
    assert!(error.to_string().contains("code 204"), "{error}");
    assert!(!error.to_string().contains("secret"), "{error}");
    peer.join().unwrap();
    // A connection that drops mid-list is an error, never a shorter list.
    let (config, peer) = serve(vec![Box::new(|mut socket| {
        let list = read(&mut socket);
        respond(&mut socket, &list, json!({"inputs":[input("Mic", "k", 0)]}));
        let _ = read(&mut socket);
        socket.close(None).unwrap();
    })]);
    assert!(Client::new(config).audio_inputs().is_err());
    peer.join().unwrap();
}

/// The connection that only listens: it subscribes to input events and then sends the ones the
/// test releases, one batch per `go` signal.
fn events(batches: Vec<Vec<Value>>, go: mpsc::Receiver<()>) -> Peer {
    Box::new(move |mut socket| {
        // Input events only, never the high-volume mixer meters.
        assert_eq!(
            read(&mut socket),
            json!({"op":3,"d":{"eventSubscriptions":8}})
        );
        send(&mut socket, json!({"op":2,"d":{"negotiatedRpcVersion":1}}));
        for batch in batches {
            go.recv_timeout(Duration::from_secs(5)).unwrap();
            for event in batch {
                send(&mut socket, json!({"op":5,"d":event}));
            }
        }
        // The client ends the watch by closing its side.
        while socket.read().is_ok() {}
    })
}

#[test]
fn audio_inputs_are_listed_again_when_obs_creates_removes_or_renames_one() {
    let (release, go) = mpsc::channel();
    let kinds = |list: &[&'static str]| {
        let inputs: Vec<_> = list
            .iter()
            .enumerate()
            .map(|(index, name)| input(name, "k", index))
            .collect();
        listing(inputs, list.iter().map(|name| (*name, 100)).collect())
    };
    let (config, peer) = serve(vec![
        events(
            vec![
                // A fader move is not a change of the list: no listing follows it.
                vec![
                    json!({"eventType":"InputVolumeChanged","eventData":{"inputName":"Mic/Aux","inputVolumeMul":0.5,"inputVolumeDb":-6.0}}),
                    json!({"eventType":"InputCreated","eventData":{"inputName":"Music"}}),
                ],
                vec![json!({"eventType":"InputRemoved","eventData":{"inputName":"Mic/Aux"}})],
                vec![
                    json!({"eventType":"InputNameChanged","eventData":{"oldInputName":"Desktop Audio","inputName":"Desktop"}}),
                ],
            ],
            go,
        ),
        kinds(&["Desktop Audio", "Mic/Aux"]),
        kinds(&["Desktop Audio", "Mic/Aux", "Music"]),
        kinds(&["Desktop Audio", "Music"]),
        kinds(&["Desktop", "Music"]),
    ]);
    let mut lists = Vec::new();
    Client::new(config)
        .watch_audio_inputs(
            |list| {
                lists.push(list);
                release.send(()).ok();
                lists.len() < 4
            },
            || true,
        )
        .unwrap();
    assert_eq!(
        lists,
        vec![
            names(&["Desktop Audio", "Mic/Aux"]),
            names(&["Desktop Audio", "Mic/Aux", "Music"]),
            names(&["Desktop Audio", "Music"]),
            names(&["Desktop", "Music"]),
        ]
    );
    peer.join().unwrap();
}

#[test]
fn watching_audio_inputs_stops_when_asked_and_fails_when_obs_goes_away() {
    // Idle: nothing changes, and the caller's stop request ends the watch without an error.
    let (release, go) = mpsc::channel::<()>();
    let (config, peer) = serve(vec![
        events(vec![], go),
        listing(vec![input("Mic", "k", 0)], vec![("Mic", 100)]),
    ]);
    let mut asked = 0;
    Client::new(config)
        .watch_audio_inputs(
            |_| true,
            || {
                asked += 1;
                asked < 3
            },
        )
        .unwrap();
    drop(release);
    peer.join().unwrap();
    // OBS closing the connection that carries the events ends the watch with an error.
    let (config, peer) = serve(vec![Box::new(|mut socket| {
        let _ = read(&mut socket);
        socket.close(None).unwrap();
        while socket.read().is_ok() {}
    })]);
    let error = Client::new(config)
        .watch_audio_inputs(|_| true, || true)
        .unwrap_err();
    assert!(
        matches!(
            error.kind(),
            io::ErrorKind::ConnectionAborted
                | io::ErrorKind::InvalidData
                | io::ErrorKind::BrokenPipe
        ),
        "{error:?}"
    );
    peer.join().unwrap();
}

#[test]
fn watching_audio_inputs_reports_an_unreachable_obs() {
    let config = ObsConfig {
        endpoint: "ws://127.0.0.1:1".into(),
        password: String::new(),
    };
    assert!(Client::new(config)
        .watch_audio_inputs(|_| true, || true)
        .is_err());
}

fn volume_state(multiplier: f64, db: f64, muted: bool) -> InputVolume {
    InputVolume {
        multiplier,
        db,
        muted,
    }
}

/// The opening of a volume watch: each name's fader level, then its mute state; a name OBS
/// does not know is rejected with 600 and gets no mute query.
fn answer_volume_queries(socket: &mut WebSocket<TcpStream>, known: &[(&str, f64, f64, bool)]) {
    for name in ["Desktop Audio", "Music", "Mic"] {
        let level = read(socket);
        assert_eq!(level["d"]["requestType"], "GetInputVolume");
        assert_eq!(level["d"]["requestData"], json!({"inputName":name}));
        let Some(&(_, mul, db, muted)) = known.iter().find(|entry| entry.0 == name) else {
            reject(socket, &level, 600);
            continue;
        };
        respond(
            socket,
            &level,
            json!({"inputVolumeMul":mul,"inputVolumeDb":db}),
        );
        let mute = read(socket);
        assert_eq!(mute["d"]["requestType"], "GetInputMute");
        assert_eq!(mute["d"]["requestData"], json!({"inputName":name}));
        respond(socket, &mute, json!({"inputMuted":muted}));
    }
    // Input events only: the fader and the mute state, never the mixer's peak meters.
    assert_eq!(read(socket), json!({"op":3,"d":{"eventSubscriptions":8}}));
    send(socket, json!({"op":2,"d":{"negotiatedRpcVersion":1}}));
}

#[test]
fn input_volumes_start_from_the_fader_and_follow_volume_mute_and_removal_events() {
    let (config, peer) = serve(vec![Box::new(|mut socket| {
        answer_volume_queries(
            &mut socket,
            &[
                ("Desktop Audio", 0.5, -6.02, false),
                ("Mic", 1.0, 0.0, true),
            ],
        );
        for event in [
            // Not watched: no snapshot for it.
            json!({"eventType":"InputVolumeChanged","eventData":{"inputName":"Other","inputVolumeMul":0.1,"inputVolumeDb":-20.0}}),
            json!({"eventType":"InputVolumeChanged","eventData":{"inputName":"Desktop Audio","inputVolumeMul":0.25,"inputVolumeDb":-12.04}}),
            json!({"eventType":"InputMuteStateChanged","eventData":{"inputName":"Mic","inputMuted":false}}),
            json!({"eventType":"InputRemoved","eventData":{"inputName":"Desktop Audio"}}),
            json!({"eventType":"InputNameChanged","eventData":{"oldInputName":"Mic","inputName":"Microphone"}}),
        ] {
            send(&mut socket, json!({"op":5,"d":event}));
        }
        while socket.read().is_ok() {}
    })]);
    let mut snapshots: Vec<BTreeMap<String, InputVolume>> = Vec::new();
    Client::new(config)
        .watch_input_volumes(
            &["Desktop Audio", "Music", "Mic"],
            |values| {
                snapshots.push(values);
                snapshots.len() < 5
            },
            || true,
        )
        .unwrap();
    let state = |entries: &[(&str, InputVolume)]| {
        entries
            .iter()
            .map(|(name, volume)| ((*name).to_owned(), *volume))
            .collect::<BTreeMap<_, _>>()
    };
    assert_eq!(
        snapshots,
        vec![
            // Music is not in OBS: absent, never a zero level.
            state(&[
                ("Desktop Audio", volume_state(0.5, -6.02, false)),
                ("Mic", volume_state(1.0, 0.0, true)),
            ]),
            state(&[
                ("Desktop Audio", volume_state(0.25, -12.04, false)),
                ("Mic", volume_state(1.0, 0.0, true)),
            ]),
            state(&[
                ("Desktop Audio", volume_state(0.25, -12.04, false)),
                ("Mic", volume_state(1.0, 0.0, false)),
            ]),
            state(&[("Mic", volume_state(1.0, 0.0, false))]),
            // A rename takes the old name away.
            state(&[]),
        ]
    );
    peer.join().unwrap();
}

#[test]
fn input_volumes_ask_to_be_read_again_when_a_watched_name_appears() {
    for event in [
        json!({"eventType":"InputCreated","eventData":{"inputName":"Music"}}),
        json!({"eventType":"InputNameChanged","eventData":{"oldInputName":"Old","inputName":"Music"}}),
    ] {
        let (config, peer) = serve(vec![Box::new(move |mut socket| {
            answer_volume_queries(&mut socket, &[("Desktop Audio", 0.5, -6.02, false)]);
            send(&mut socket, json!({"op":5,"d":event}));
            while socket.read().is_ok() {}
        })]);
        let mut snapshots = 0;
        // Returning Ok, not an error: the caller reads everything again from a fresh connection.
        Client::new(config)
            .watch_input_volumes(
                &["Desktop Audio", "Music", "Mic"],
                |_| {
                    snapshots += 1;
                    true
                },
                || true,
            )
            .unwrap();
        assert_eq!(snapshots, 1, "only the opening snapshot");
        peer.join().unwrap();
    }
}

#[test]
fn input_volumes_stop_when_asked_and_validate_names_before_connecting() {
    let (config, peer) = serve(vec![Box::new(|mut socket| {
        answer_volume_queries(&mut socket, &[("Desktop Audio", 0.5, -6.02, false)]);
        while socket.read().is_ok() {}
    })]);
    let mut asked = 0;
    Client::new(config)
        .watch_input_volumes(
            &["Desktop Audio", "Music", "Mic"],
            |_| true,
            || {
                asked += 1;
                asked < 3
            },
        )
        .unwrap();
    peer.join().unwrap();
    let unreachable = ObsConfig {
        endpoint: "ws://127.0.0.1:1".into(),
        password: String::new(),
    };
    for name in ["", "  ", "Mi\nc"] {
        let error = Client::new(unreachable.clone())
            .watch_input_volumes(&[name], |_| true, || true)
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{name:?}");
    }
    // No names: nothing to watch, nothing to connect to.
    Client::new(unreachable)
        .watch_input_volumes(&[], |_| true, || true)
        .unwrap();
}
