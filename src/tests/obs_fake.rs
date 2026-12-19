//! A small obs-websocket v5 server for the editor and runtime tests: it lists inputs, answers
//! the read-only requests the app makes, and pushes the events a real OBS sends when its
//! inputs or faders change. It runs on loopback only and records every request it sees.
use serde_json::{json, Value};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

const EVENTS_INPUTS: u32 = 1 << 3;
const EVENTS_METERS: u32 = 1 << 16;

struct Input {
    name: String,
    audio: bool,
    multiplier: f64,
    muted: bool,
    peak: f64,
}

#[derive(Default)]
struct State {
    inputs: Vec<Input>,
    /// Events in the order they happened, with the subscription bit that selects them.
    events: Vec<(u32, Value)>,
    requests: Vec<String>,
    connections: usize,
}

struct Shared {
    state: Mutex<State>,
    stop: AtomicBool,
}

pub(super) struct FakeObs {
    shared: Arc<Shared>,
    address: SocketAddr,
    acceptor: Option<JoinHandle<()>>,
}

fn decibels(multiplier: f64) -> f64 {
    if multiplier <= 0.0 {
        -100.0
    } else {
        20.0 * multiplier.log10()
    }
}

impl FakeObs {
    /// OBS with the given inputs `(name, has audio)`, every fader at 100 %, unmuted and silent.
    pub(super) fn start(inputs: &[(&str, bool)]) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                inputs: inputs
                    .iter()
                    .map(|(name, audio)| Input {
                        name: (*name).to_owned(),
                        audio: *audio,
                        multiplier: 1.0,
                        muted: false,
                        peak: 0.0,
                    })
                    .collect(),
                ..State::default()
            }),
            stop: AtomicBool::new(false),
        });
        let accepting = shared.clone();
        let acceptor = std::thread::Builder::new()
            .name("fake-obs".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if accepting.stop.load(Ordering::Acquire) {
                        return;
                    }
                    let Ok(stream) = stream else { continue };
                    let connection = accepting.clone();
                    let _ = std::thread::Builder::new()
                        .name("fake-obs-connection".into())
                        .spawn(move || connection_loop(&connection, stream));
                }
            })
            .unwrap();
        Self {
            shared,
            address,
            acceptor: Some(acceptor),
        }
    }

    pub(super) fn endpoint(&self) -> String {
        format!("ws://{}", self.address)
    }

    /// An address where nothing listens: connecting is refused at once.
    pub(super) fn refused_endpoint() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("ws://{}", listener.local_addr().unwrap())
    }

    fn push(&self, bit: u32, event: &str, data: Value) {
        self.shared.state.lock().unwrap().events.push((
            bit,
            json!({"eventType":event,"eventIntent":bit,"eventData":data}),
        ));
    }

    /// Moves a fader, as dragging it in OBS does.
    pub(super) fn set_volume(&self, name: &str, multiplier: f64) {
        self.change(name, |input| input.multiplier = multiplier);
        self.push(
            EVENTS_INPUTS,
            "InputVolumeChanged",
            json!({"inputName":name,"inputVolumeMul":multiplier,"inputVolumeDb":decibels(multiplier)}),
        );
    }

    pub(super) fn set_muted(&self, name: &str, muted: bool) {
        self.change(name, |input| input.muted = muted);
        self.push(
            EVENTS_INPUTS,
            "InputMuteStateChanged",
            json!({"inputName":name,"inputMuted":muted}),
        );
    }

    /// The signal OBS's meters report for `name` from now on (linear peak).
    pub(super) fn set_peak(&self, name: &str, peak: f64) {
        self.change(name, |input| input.peak = peak);
    }

    pub(super) fn add_input(&self, name: &str, audio: bool) {
        self.shared.state.lock().unwrap().inputs.push(Input {
            name: name.to_owned(),
            audio,
            multiplier: 1.0,
            muted: false,
            peak: 0.0,
        });
        self.push(EVENTS_INPUTS, "InputCreated", json!({"inputName":name}));
    }

    pub(super) fn remove_input(&self, name: &str) {
        self.shared
            .state
            .lock()
            .unwrap()
            .inputs
            .retain(|input| input.name != name);
        self.push(EVENTS_INPUTS, "InputRemoved", json!({"inputName":name}));
    }

    pub(super) fn rename_input(&self, old: &str, new: &str) {
        self.change(old, |input| input.name = new.to_owned());
        self.push(
            EVENTS_INPUTS,
            "InputNameChanged",
            json!({"oldInputName":old,"inputName":new}),
        );
    }

    fn change(&self, name: &str, edit: impl FnOnce(&mut Input)) {
        let mut state = self.shared.state.lock().unwrap();
        let input = state
            .inputs
            .iter_mut()
            .find(|input| input.name == name)
            .unwrap_or_else(|| panic!("the fake OBS has no input {name}"));
        edit(input);
    }

    /// Every request type received so far, oldest first.
    pub(super) fn requests(&self) -> Vec<String> {
        self.shared.state.lock().unwrap().requests.clone()
    }

    pub(super) fn connections(&self) -> usize {
        self.shared.state.lock().unwrap().connections
    }
}

impl Drop for FakeObs {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        // A connection wakes the blocked accept so the acceptor sees the stop flag.
        let _ = TcpStream::connect(self.address);
        if let Some(acceptor) = self.acceptor.take() {
            let _ = acceptor.join();
        }
    }
}

type Socket = WebSocket<TcpStream>;

fn send(socket: &mut Socket, value: &Value) -> bool {
    socket.send(Message::Text(value.to_string().into())).is_ok()
}

fn respond(socket: &mut Socket, request: &Value, code: u16, data: Value) -> bool {
    send(
        socket,
        &json!({"op":7,"d":{
            "requestType":request["requestType"],"requestId":request["requestId"],
            "requestStatus":{"result":code == 100,"code":code},"responseData":data
        }}),
    )
}

fn connection_loop(shared: &Shared, stream: TcpStream) {
    for result in [
        stream.set_read_timeout(Some(Duration::from_secs(5))),
        stream.set_write_timeout(Some(Duration::from_secs(5))),
    ] {
        if result.is_err() {
            return;
        }
    }
    // A stray connection that is not a WebSocket upgrade (a port scanner, say) never counts.
    let Ok(mut socket) = tungstenite::accept(stream) else {
        return;
    };
    shared.state.lock().unwrap().connections += 1;
    if !send(&mut socket, &json!({"op":0,"d":{"rpcVersion":1}})) {
        return;
    }
    let Ok(Message::Text(text)) = socket.read() else {
        return;
    };
    let identify: Value = serde_json::from_str(&text).unwrap_or_default();
    let mut mask = identify["d"]["eventSubscriptions"].as_u64().unwrap_or(0) as u32;
    if !send(&mut socket, &json!({"op":2,"d":{"negotiatedRpcVersion":1}})) {
        return;
    }
    // Events that happened before the connection opened are not replayed to it.
    let mut delivered = shared.state.lock().unwrap().events.len();
    let mut last_meters = Instant::now();
    let _ = socket
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(20)));
    while !shared.stop.load(Ordering::Acquire) {
        let (events, meters) = {
            let state = shared.state.lock().unwrap();
            let events: Vec<Value> = state.events[delivered..]
                .iter()
                .filter(|(bit, _)| mask & bit != 0)
                .map(|(_, event)| event.clone())
                .collect();
            delivered = state.events.len();
            let meters: Vec<Value> = state
                .inputs
                .iter()
                .filter(|input| input.audio)
                .map(|input| {
                    json!({"inputName":input.name,"inputLevelsMul":[[0.0,input.peak,input.peak]]})
                })
                .collect();
            (events, meters)
        };
        for event in events {
            if !send(&mut socket, &json!({"op":5,"d":event})) {
                return;
            }
        }
        if mask & EVENTS_METERS != 0 && last_meters.elapsed() >= Duration::from_millis(50) {
            last_meters = Instant::now();
            let event = json!({"op":5,"d":{"eventType":"InputVolumeMeters","eventIntent":EVENTS_METERS,
                "eventData":{"inputs":meters}}});
            if !send(&mut socket, &event) {
                return;
            }
        }
        match socket.read() {
            Ok(Message::Text(text)) => {
                let frame: Value = serde_json::from_str(&text).unwrap_or_default();
                match frame["op"].as_u64() {
                    Some(3) => {
                        mask = frame["d"]["eventSubscriptions"].as_u64().unwrap_or(0) as u32;
                        if !send(&mut socket, &json!({"op":2,"d":{"negotiatedRpcVersion":1}})) {
                            return;
                        }
                    }
                    Some(6) if !answer(shared, &mut socket, &frame["d"]) => return,
                    _ => {}
                }
            }
            Ok(Message::Close(_)) => return,
            Ok(_) => {}
            Err(tungstenite::Error::Io(error))
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return,
        }
    }
}

/// Answers one request from the inputs' state; only reads are implemented.
fn answer(shared: &Shared, socket: &mut Socket, request: &Value) -> bool {
    let kind = request["requestType"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let name = request["requestData"]["inputName"]
        .as_str()
        .unwrap_or_default();
    let (code, data) = {
        let mut state = shared.state.lock().unwrap();
        state.requests.push(kind.clone());
        let input = state.inputs.iter().find(|input| input.name == name);
        match kind.as_str() {
            "GetInputList" => (
                100,
                json!({"inputs":state.inputs.iter().enumerate().map(|(index, input)| json!({
                    "inputName":input.name,
                    "inputKind":if input.audio { "pulse_output_capture" } else { "v4l2_input" },
                    "unversionedInputKind":"kind","inputUuid":input.name,"inputIndex":index
                })).collect::<Vec<_>>()}),
            ),
            // OBS rejects the audio request for an input that has no audio (604).
            "GetInputAudioTracks" => match input {
                None => (600, Value::Null),
                Some(input) if !input.audio => (604, Value::Null),
                Some(_) => (100, json!({"inputAudioTracks":{"1":true}})),
            },
            "GetInputVolume" => match input {
                None => (600, Value::Null),
                Some(input) => (
                    100,
                    json!({"inputVolumeMul":input.multiplier,"inputVolumeDb":decibels(input.multiplier)}),
                ),
            },
            "GetInputMute" => match input {
                None => (600, Value::Null),
                Some(input) => (100, json!({"inputMuted":input.muted})),
            },
            _ => (204, Value::Null),
        }
    };
    respond(socket, request, code, data)
}
