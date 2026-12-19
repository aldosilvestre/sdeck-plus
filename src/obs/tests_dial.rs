//! A dial turned on an OBS source's volume: what one tick is, where the fader stops, and one
//! connection that serves every turn of a spin. Everything runs against a scripted local
//! WebSocket server.
use super::*;
use crate::desktop_actions::VolumeDirection;
use crate::obs::{volume_after, VolumeDial};
use std::collections::BTreeMap;
use std::io;
use std::net::TcpListener;

fn volume(direction: VolumeDirection, db: u8) -> ObsAction {
    ObsAction::InputVolume {
        input: "Mic".into(),
        direction,
        db,
    }
}

fn turns(entries: &[(&str, f64)]) -> BTreeMap<String, f64> {
    entries
        .iter()
        .map(|(input, delta)| ((*input).to_owned(), *delta))
        .collect()
}

type Socket = WebSocket<TcpStream>;

/// One exchange of a turn: answers `GetInputVolume` with `current` dB and, when `target` is
/// given, expects `SetInputVolume` to that level.
fn serve_step(socket: &mut Socket, input: &str, current: f64, target: Option<f64>) {
    let get = read(socket);
    assert_eq!(get["d"]["requestType"], "GetInputVolume");
    assert_eq!(get["d"]["requestData"], json!({"inputName":input}));
    respond(
        socket,
        &get,
        json!({"inputVolumeDb":current,"inputVolumeMul":0.5}),
    );
    if let Some(target) = target {
        let set = read(socket);
        assert_eq!(set["d"]["requestType"], "SetInputVolume");
        assert_eq!(
            set["d"]["requestData"],
            json!({"inputName":input,"inputVolumeDb":target})
        );
        respond(socket, &set, json!({}));
    }
}

/// Waits for the client to close the connection, failing on any request it still sends.
fn expect_silence(socket: &mut Socket) {
    match socket.read() {
        Err(_) | Ok(Message::Close(_)) => {}
        Ok(message) => panic!("the client sent {message} instead of leaving OBS alone"),
    }
}

type Handler = Box<dyn FnOnce(&mut Socket) + Send>;

/// A server that accepts one connection per handler, in order, and hands back its listener so
/// a test can look for a connection that was never meant to happen.
fn serve_connections(handlers: Vec<Handler>) -> (ObsConfig, JoinHandle<TcpListener>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let config = ObsConfig {
        endpoint: format!("ws://{}", listener.local_addr().unwrap()),
        password: String::new(),
    };
    let peer = thread::spawn(move || {
        for handler in handlers {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            handshake(&mut socket, false);
            handler(&mut socket);
        }
        listener
    });
    (config, peer)
}

fn refused() -> ObsConfig {
    ObsConfig {
        endpoint: "ws://127.0.0.1:1".into(),
        password: String::new(),
    }
}

#[test]
fn a_tick_is_the_step_and_every_tick_of_an_event_counts() {
    use VolumeDirection::{Down, Up};
    assert_eq!(volume(Up, 2).volume_turn(1), Some(("Mic", 2.0)));
    assert_eq!(volume(Up, 2).volume_turn(3), Some(("Mic", 6.0)));
    assert_eq!(volume(Down, 3).volume_turn(2), Some(("Mic", -6.0)));
    assert_eq!(volume(Up, 20).volume_turn(127), Some(("Mic", 2540.0)));
    assert_eq!(
        volume(Up, 2).volume_turn(-3),
        Some(("Mic", 6.0)),
        "the binding says which way, the ticks only say how many"
    );
    assert_eq!(volume(Up, 2).volume_turn(i8::MIN), Some(("Mic", 256.0)));
    assert_eq!(volume(Up, 2).volume_turn(0), None, "no tick, no step");
    for other in [
        ObsAction::ToggleMute("Mic".into()),
        ObsAction::Scene("Main".into()),
        ObsAction::ToggleRecording,
    ] {
        assert_eq!(other.volume_turn(1), None, "{other:?}");
    }
}

#[test]
fn the_fader_never_leaves_the_range_obs_accepts() {
    for (current, delta, expected) in [
        (-10.0, 6.0, -4.0),
        (-10.0, -6.0, -16.0),
        (25.0, 5.0, 26.0),
        (26.0, 2.0, 26.0),
        (0.0, 2540.0, 26.0),
        (-99.0, -5.0, -100.0),
        (-100.0, -1.0, -100.0),
        (0.0, -2540.0, -100.0),
    ] {
        assert_eq!(volume_after(current, delta), expected, "{current} {delta}");
    }
}

#[test]
fn a_turn_reads_the_level_then_sets_it_moved_by_the_whole_step() {
    let (config, peer) = server(false, |mut socket| {
        serve_step(&mut socket, "Mic", -10.0, Some(-4.0));
        expect_silence(&mut socket);
    });
    let mut dial = VolumeDial::new();
    assert!(!dial.is_connected());
    dial.apply(&config, &turns(&[("Mic", 6.0)])).unwrap();
    assert!(
        dial.is_connected(),
        "the connection stays for the next turn"
    );
    drop(dial);
    peer.join().unwrap();
}

#[test]
fn every_source_of_a_batch_is_moved_on_its_own() {
    let (config, peer) = server(false, |mut socket| {
        // Sources are served in name order, whatever order the turns came in.
        serve_step(&mut socket, "Desktop", -20.0, Some(-22.0));
        serve_step(&mut socket, "Mic", -6.0, Some(-3.0));
        expect_silence(&mut socket);
    });
    let mut dial = VolumeDial::new();
    dial.apply(&config, &turns(&[("Mic", 3.0), ("Desktop", -2.0)]))
        .unwrap();
    drop(dial);
    peer.join().unwrap();
}

#[test]
fn a_turn_at_the_end_of_the_range_or_that_cancels_out_sets_nothing() {
    let (config, peer) = server(false, |mut socket| {
        // At the top, up changes nothing: OBS is read, never written.
        serve_step(&mut socket, "Mic", 26.0, None);
        serve_step(&mut socket, "Mic", -100.0, None);
        expect_silence(&mut socket);
    });
    let mut dial = VolumeDial::new();
    dial.apply(&config, &turns(&[("Mic", 4.0)])).unwrap();
    dial.apply(&config, &turns(&[("Mic", -4.0)])).unwrap();
    // A spin that came back to where it started asks OBS nothing at all.
    dial.apply(&config, &turns(&[("Mic", 0.0)])).unwrap();
    drop(dial);
    peer.join().unwrap();
}

#[test]
fn nothing_to_do_never_connects() {
    let mut dial = VolumeDial::new();
    dial.apply(&refused(), &turns(&[])).unwrap();
    dial.apply(&refused(), &turns(&[("Mic", 0.0)])).unwrap();
    assert!(!dial.is_connected());
}

#[test]
fn one_connection_serves_every_turn_until_it_has_been_idle() {
    let (config, peer) = server(false, |mut socket| {
        serve_step(&mut socket, "Mic", -10.0, Some(-8.0));
        serve_step(&mut socket, "Mic", -8.0, Some(-6.0));
        expect_silence(&mut socket);
    });
    let mut dial = VolumeDial::new();
    dial.apply(&config, &turns(&[("Mic", 2.0)])).unwrap();
    dial.apply(&config, &turns(&[("Mic", 2.0)])).unwrap();
    dial.release_if_idle(Duration::from_secs(3600));
    assert!(dial.is_connected(), "it was used a moment ago");
    dial.release_if_idle(Duration::ZERO);
    assert!(!dial.is_connected(), "an idle connection is closed");
    // The server saw the close, not a second connection.
    peer.join().unwrap();
}

#[test]
fn a_source_obs_does_not_know_fails_the_turn_and_keeps_the_connection() {
    let (config, peer) = server(false, |mut socket| {
        let get = read(&mut socket);
        assert_eq!(get["d"]["requestType"], "GetInputVolume");
        send(
            &mut socket,
            json!({"op":7,"d":{
                "requestType":"GetInputVolume","requestId":get["d"]["requestId"],
                "requestStatus":{"result":false,"code":600,"comment":"No input was found"}
            }}),
        );
        // The same connection still works for the next turn.
        serve_step(&mut socket, "Mic", -10.0, Some(-8.0));
        expect_silence(&mut socket);
    });
    let mut dial = VolumeDial::new();
    let error = dial.apply(&config, &turns(&[("Gone", 2.0)])).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(!error.to_string().contains("No input"), "{error}");
    assert!(dial.is_connected());
    dial.apply(&config, &turns(&[("Mic", 2.0)])).unwrap();
    drop(dial);
    peer.join().unwrap();
}

#[test]
fn a_connection_obs_dropped_meanwhile_is_replaced_and_the_turn_still_lands() {
    let (config, peer) = serve_connections(vec![
        Box::new(|socket| {
            serve_step(socket, "Mic", -10.0, Some(-8.0));
            // OBS restarts: this connection ends.
        }),
        Box::new(|socket| {
            serve_step(socket, "Mic", -8.0, Some(-6.0));
            expect_silence(socket);
        }),
    ]);
    let mut dial = VolumeDial::new();
    dial.apply(&config, &turns(&[("Mic", 2.0)])).unwrap();
    // Closed by the server; only a later request notices.
    dial.apply(&config, &turns(&[("Mic", 2.0)])).unwrap();
    drop(dial);
    peer.join().unwrap();
}

#[test]
fn a_turn_is_never_repeated_once_obs_may_have_applied_it() {
    let (config, peer) = serve_connections(vec![Box::new(|socket| {
        let get = read(socket);
        respond(socket, &get, json!({"inputVolumeDb":-10.0}));
        let set = read(socket);
        assert_eq!(set["d"]["requestType"], "SetInputVolume");
        // The connection ends before the answer: the fader may or may not have moved.
    })]);
    let mut dial = VolumeDial::new();
    assert!(dial.apply(&config, &turns(&[("Mic", 2.0)])).is_err());
    assert!(!dial.is_connected(), "a broken connection is not kept");
    let listener = peer.join().unwrap();
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock,
        "no second connection was made to try the same turn again"
    );
}

#[test]
fn an_invalid_source_is_refused_before_connecting() {
    let mut dial = VolumeDial::new();
    for name in ["", "  ", "Mi\nc", &"x".repeat(513)] {
        let error = dial.apply(&refused(), &turns(&[(name, 2.0)])).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{name:?}");
    }
    assert!(!dial.is_connected());
}

#[test]
fn a_changed_obs_address_is_not_served_by_the_old_connection() {
    let (first, one) = server(false, |mut socket| {
        serve_step(&mut socket, "Mic", -10.0, Some(-8.0));
        expect_silence(&mut socket);
    });
    let (second, two) = server(false, |mut socket| {
        serve_step(&mut socket, "Mic", -3.0, Some(-1.0));
        expect_silence(&mut socket);
    });
    let mut dial = VolumeDial::new();
    dial.apply(&first, &turns(&[("Mic", 2.0)])).unwrap();
    dial.apply(&second, &turns(&[("Mic", 2.0)])).unwrap();
    drop(dial);
    one.join().unwrap();
    two.join().unwrap();
}
