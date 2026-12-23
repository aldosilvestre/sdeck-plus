//! What the Virtual Deck's two pages do in a phone's browser, capability by capability
//! (odd/parity-guided-workspace.md P258-P266; odd/tasks/guided-workspace.md S11): the real
//! [`VirtualDeckServer`] on 127.0.0.1 and the real pages it serves in headless Chromium, driven
//! over the DevTools protocol. A short Node.js script only relays that protocol between this
//! test and Chromium (`--remote-debugging-pipe`); taps, fingers, mouse and keyboard are sent as
//! input events, and what the person sees is read back from the page and from screenshots.
//!
//! The pictures of the deck page come from the real HID hub serving the virtual device, carried
//! to the server as the app's glue carries them. The page is opened as `http://deck.test:<port>/`
//! (mapped to 127.0.0.1), an insecure context like a phone's LAN address.
//!
//! Skipped with a note when Chromium or Node.js is missing (`SDECK_CHROMIUM` names another
//! Chromium). No display is used; the browser profile lives in a fresh system temp directory.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use gtk::gdk_pixbuf::{Colorspace, Pixbuf};
use sdeck_plus::{
    button_text::ButtonText,
    device_control::DeviceAction,
    device_model::VIRTUAL_CLASSIC,
    event_api::{
        test_support::{start_hub, SimBus},
        virtual_deck_pair, ArtworkCommand, ConnectionState, HidController, MonitorEvent,
        VirtualDeckLink, VirtualFrame,
    },
    info::{Glyph, InfoValue},
    key_hold::{KeyHoldRecognizer, HOLD_DURATION},
    layers::{Action, LayerStore, Trigger},
    local_artwork::ArtworkTarget,
    protocol::Event,
    virtual_deck::{
        build_verifier, DeckFrame, DeckInput, ServerConfig, Snapshot, VirtualDeckServer,
    },
};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    net::{IpAddr, Ipv4Addr, Shutdown, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const PASSWORD: &str = "correct horse";
const NEW_PASSWORD: &str = "battery staple";
const HOST: &str = "deck.test";
/// Upper bound of every wait on a real signal; never a fixed sleep.
const WAIT: Duration = Duration::from_secs(30);

/// Forwards the DevTools protocol: one JSON message per line on stdin and stdout, NUL
/// terminated towards Chromium (fd 3 in, fd 4 out). `argv`: Chromium, its profile, the host.
const RELAY: &str = r##"
"use strict";
const { spawn } = require("node:child_process");
const [chrome, profile, host] = process.argv.slice(2);
const env = Object.assign({}, process.env);
delete env.DISPLAY;
delete env.WAYLAND_DISPLAY;
const browser = spawn(chrome, [
  "--headless=new", "--remote-debugging-pipe", "--user-data-dir=" + profile,
  "--no-first-run", "--no-default-browser-check", "--disable-gpu", "--disable-extensions",
  "--disable-background-networking", "--disable-component-update", "--disable-sync",
  "--disable-default-apps", "--mute-audio", "--password-store=basic", "--no-proxy-server",
  "--host-resolver-rules=MAP " + host + " 127.0.0.1", "about:blank"
], { env, stdio: ["ignore", "ignore", "ignore", "pipe", "pipe"] });
const toChrome = browser.stdio[3];
const fromChrome = browser.stdio[4];
toChrome.on("error", () => {});
fromChrome.on("error", () => {});
let unread = Buffer.alloc(0);
fromChrome.on("data", (chunk) => {
  unread = Buffer.concat([unread, chunk]);
  let end;
  while ((end = unread.indexOf(0)) >= 0) {
    process.stdout.write(unread.subarray(0, end).toString("utf8") + "\n");
    unread = unread.subarray(end + 1);
  }
});
const lines = require("node:readline").createInterface({ input: process.stdin });
lines.on("line", (line) => toChrome.write(line + "\0"));
lines.on("close", () => {
  toChrome.write(JSON.stringify({ id: 1000000000, method: "Browser.close" }) + "\0");
  setTimeout(() => browser.kill("SIGKILL"), 5000).unref();
});
browser.on("exit", () => process.exit(0));
browser.on("error", (error) => { process.stderr.write(String(error)); process.exit(1); });
"##;

fn chromium() -> Option<PathBuf> {
    if let Some(path) = env::var_os("SDECK_CHROMIUM") {
        return Some(PathBuf::from(path));
    }
    let names = [
        "chromium",
        "chromium-browser",
        "google-chrome-stable",
        "google-chrome",
    ];
    let path = env::var_os("PATH")?;
    env::split_paths(&path)
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|candidate| candidate.is_file())
}

/// Chromium, or `None` (with a note) when it or Node.js is missing.
fn available() -> Option<PathBuf> {
    let Some(chrome) = chromium() else {
        eprintln!("Chromium is not installed: the pages were not run in a browser.");
        return None;
    };
    let node = Command::new("node")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !node {
        eprintln!("node is not installed: the pages were not run in a browser.");
        return None;
    }
    Some(chrome)
}

/// A fresh directory in the system temp directory, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default();
        let path = env::temp_dir().join(format!(
            "sdeck-page-{tag}-{}-{}-{nanos}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).expect("a new scratch directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A headless Chromium with one page, sized as a phone held sideways.
struct Browser {
    relay: Child,
    input: Option<ChildStdin>,
    messages: Receiver<Value>,
    next: u64,
    session: Option<String>,
    exceptions: Vec<String>,
    _scratch: Scratch,
}

impl Browser {
    fn start(chrome: &Path) -> Self {
        let scratch = Scratch::new("browser");
        let script = scratch.path().join("relay.js");
        fs::write(&script, RELAY).unwrap();
        let mut relay = Command::new("node")
            .arg(&script)
            .arg(chrome)
            .arg(scratch.path().join("profile"))
            .arg(HOST)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("start node");
        let input = relay.stdin.take().unwrap();
        let output = BufReader::new(relay.stdout.take().unwrap());
        let (sender, messages) = mpsc::channel();
        thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                let Ok(message) = serde_json::from_str(&line) else {
                    continue;
                };
                if sender.send(message).is_err() {
                    return;
                }
            }
        });
        let mut browser = Self {
            relay,
            input: Some(input),
            messages,
            next: 0,
            session: None,
            exceptions: Vec::new(),
            _scratch: scratch,
        };
        let target = browser.call("Target.createTarget", json!({"url": "about:blank"}));
        let attached = browser.call(
            "Target.attachToTarget",
            json!({"targetId": target["targetId"], "flatten": true}),
        );
        browser.session = Some(attached["sessionId"].as_str().unwrap().to_owned());
        browser.call("Page.enable", json!({}));
        browser.call("Runtime.enable", json!({}));
        browser.screen(844, 390);
        browser.call(
            "Emulation.setTouchEmulationEnabled",
            json!({"enabled": true, "maxTouchPoints": 5}),
        );
        browser
    }

    fn try_call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        let mut message = json!({"id": id, "method": method, "params": params});
        if let Some(session) = &self.session {
            message["sessionId"] = json!(session);
        }
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{message}").expect("the browser relay takes a command");
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let reply = self
                .messages
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("the browser did not answer {method}"));
            if reply["method"] == "Runtime.exceptionThrown" {
                self.exceptions
                    .push(reply["params"]["exceptionDetails"].to_string());
            }
            if reply["id"] != id {
                continue;
            }
            return match reply.get("error") {
                Some(error) => Err(error["message"].to_string()),
                None => Ok(reply["result"].clone()),
            };
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        self.try_call(method, params)
            .unwrap_or_else(|error| panic!("{method}: {error}"))
    }

    fn try_eval(&mut self, expression: &str) -> Result<Value, String> {
        let result = self.try_call(
            "Runtime.evaluate",
            json!({"expression": expression, "awaitPromise": true, "returnByValue": true}),
        )?;
        match result.get("exceptionDetails") {
            Some(details) => Err(details.to_string()),
            None => Ok(result["result"]["value"].clone()),
        }
    }

    fn eval(&mut self, expression: &str) -> Value {
        self.try_eval(expression)
            .unwrap_or_else(|error| panic!("{expression}: {error}"))
    }

    /// The truthy value of `condition` once the page shows it, checked on every frame; a page
    /// load in between is waited through.
    fn until(&mut self, condition: &str) -> Value {
        let script = format!(
            r#"new Promise((resolve) => {{
                const end = performance.now() + 2000;
                const check = () => {{
                    let value = null;
                    try {{ value = ({condition}); }} catch (error) {{ value = null; }}
                    if (value) resolve(value);
                    else if (performance.now() > end) resolve(null);
                    else requestAnimationFrame(check);
                }};
                check();
            }})"#
        );
        let deadline = Instant::now() + WAIT;
        let mut last = String::new();
        while Instant::now() < deadline {
            match self.try_eval(&script) {
                Ok(Value::Null) => {}
                Ok(value) => return value,
                // The page was replaced while it was being asked.
                Err(error) => last = error,
            }
        }
        let shown = self.try_eval("document.body.innerText");
        panic!("never: {condition}\n{last}\npage: {shown:?}");
    }

    fn screen(&mut self, width: u32, height: u32) {
        let (kind, angle) = if width > height {
            ("landscapePrimary", 90)
        } else {
            ("portraitPrimary", 0)
        };
        self.call(
            "Emulation.setDeviceMetricsOverride",
            json!({"width": width, "height": height, "deviceScaleFactor": 1, "mobile": true,
                   "screenOrientation": {"type": kind, "angle": angle}}),
        );
    }

    /// `[left, top, width, height]` of the element, in screen pixels.
    fn rect(&mut self, selector: &str) -> [f64; 4] {
        let value = self.until(&format!(
            r#"(() => {{ const r = document.querySelector({selector:?}).getBoundingClientRect();
               return r.width > 0 && r.height > 0 && [r.left, r.top, r.width, r.height]; }})()"#
        ));
        std::array::from_fn(|index| value[index].as_f64().unwrap())
    }

    fn centre(&mut self, selector: &str) -> (f64, f64) {
        let [left, top, width, height] = self.rect(selector);
        (left + width / 2.0, top + height / 2.0)
    }

    /// `touchStart` and `touchMove` list the fingers on the screen; `touchEnd` lists the ones
    /// lifted, or none to lift them all.
    fn touch(&mut self, kind: &str, fingers: &[(u32, (f64, f64))]) {
        let points: Vec<Value> = fingers
            .iter()
            .map(|(id, (x, y))| json!({"id": id, "x": x, "y": y}))
            .collect();
        self.call(
            "Input.dispatchTouchEvent",
            json!({"type": kind, "touchPoints": points}),
        );
    }

    fn tap(&mut self, selector: &str) {
        let at = self.centre(selector);
        self.touch("touchStart", &[(1, at)]);
        self.touch("touchEnd", &[]);
    }

    fn mouse(&mut self, kind: &str, (x, y): (f64, f64), held: bool) {
        self.call(
            "Input.dispatchMouseEvent",
            json!({"type": kind, "x": x, "y": y, "button": "left",
                   "buttons": u8::from(held), "clickCount": 1}),
        );
    }

    fn keyboard(&mut self, kind: &str, key: &str, code: &str, number: u32, repeat: bool) {
        let mut event = json!({"type": kind, "key": key, "code": code,
            "windowsVirtualKeyCode": number, "nativeVirtualKeyCode": number,
            "autoRepeat": repeat});
        if kind == "keyDown" {
            event["text"] = json!(match key {
                "Enter" => "\r",
                "Tab" => "",
                other => other,
            });
        }
        self.call("Input.dispatchKeyEvent", event);
    }

    fn open(&mut self, address: &str) {
        self.call("Page.navigate", json!({"url": address}));
        self.until("document.readyState === 'complete'");
    }

    fn type_password(&mut self, password: &str) {
        self.until("!document.getElementById('login').hidden");
        self.tap("#password");
        self.call("Input.insertText", json!({"text": password}));
    }

    fn on_login_page(&mut self) {
        self.until(
            "document.querySelector(\"meta[name='sdeck-page']\").content === 'login' && \
             !document.getElementById('login').hidden",
        );
    }

    /// The deck page, connected and done fading in from its offline look.
    fn connected(&mut self) {
        self.until(
            "document.querySelector(\"meta[name='sdeck-page']\").content === 'deck' && \
             document.body.classList.contains('connected') && \
             document.getElementById('stage').getAnimations().length === 0 && \
             getComputedStyle(document.getElementById('stage')).opacity === '1'",
        );
    }

    fn log_in(&mut self, password: &str) {
        self.type_password(password);
        self.tap("#submit");
        self.connected();
    }

    fn text(&mut self, selector: &str) -> String {
        self.eval(&format!("document.querySelector({selector:?}).textContent"))
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// What the screen shows.
    fn screenshot(&mut self) -> Pixbuf {
        let shot = self.call("Page.captureScreenshot", json!({"format": "png"}));
        let png = STANDARD.decode(shot["data"].as_str().unwrap()).unwrap();
        Pixbuf::from_read(std::io::Cursor::new(png)).unwrap()
    }

    fn assert_no_script_errors(&mut self) {
        self.eval("1");
        assert_eq!(self.exceptions, Vec::<String>::new());
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        drop(self.input.take());
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if matches!(self.relay.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::yield_now();
        }
        let _ = self.relay.kill();
        let _ = self.relay.wait();
    }
}

fn pixel(picture: &Pixbuf, x: f64, y: f64) -> [u8; 3] {
    let bytes = picture.read_pixel_bytes();
    let at = y as usize * picture.rowstride() as usize + x as usize * picture.n_channels() as usize;
    [bytes[at], bytes[at + 1], bytes[at + 2]]
}

/// The pixels inside key `[left, top, width, height]`, away from its border.
fn inside(picture: &Pixbuf, [left, top, width, height]: [f64; 4]) -> Vec<[u8; 3]> {
    let inset = 8;
    let mut found = Vec::new();
    for y in inset..height as usize - inset {
        for x in inset..width as usize - inset {
            found.push(pixel(picture, left + x as f64, top + y as f64));
        }
    }
    found
}

fn bright(pixels: &[[u8; 3]]) -> usize {
    pixels
        .iter()
        .filter(|[r, g, b]| *r > 180 && *g > 180 && *b > 180)
        .count()
}

fn near(found: [u8; 3], wanted: [u8; 3]) -> bool {
    found
        .iter()
        .zip(wanted)
        .all(|(found, wanted)| found.abs_diff(wanted) <= 24)
}

fn key(number: u8) -> String {
    format!(".key:nth-child({number})")
}

fn start_server(snapshot: Snapshot) -> (VirtualDeckServer, Receiver<DeckInput>) {
    let (sender, inputs) = mpsc::channel();
    let server = VirtualDeckServer::start(
        ServerConfig {
            port: 0,
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
        },
        build_verifier(PASSWORD).expect("a verifier of the test password"),
        sender,
        snapshot,
    )
    .expect("start the virtual deck server");
    (server, inputs)
}

fn plain_server() -> (VirtualDeckServer, Receiver<DeckInput>) {
    start_server(Box::new(|| vec![DeckFrame::Brightness(80)]))
}

fn address(port: u16) -> String {
    format!("http://{HOST}:{port}/")
}

fn next_input(inputs: &Receiver<DeckInput>) -> DeckInput {
    inputs.recv_timeout(WAIT).expect("a key from the page")
}

fn pressed(key: u8) -> DeckInput {
    DeckInput { key, pressed: true }
}

fn released(key: u8) -> DeckInput {
    DeckInput {
        key,
        pressed: false,
    }
}

/// A logged-in deck page over a fresh server.
fn deck_page(chrome: &Path) -> (VirtualDeckServer, Receiver<DeckInput>, Browser) {
    let (server, inputs) = plain_server();
    let mut browser = Browser::start(chrome);
    browser.open(&address(server.local_port()));
    browser.log_in(PASSWORD);
    (server, inputs, browser)
}

#[test]
fn p258_the_eye_button_shows_and_hides_the_typed_password() {
    let Some(chrome) = available() else {
        return;
    };
    let (server, _inputs) = plain_server();
    let mut browser = Browser::start(&chrome);
    browser.open(&address(server.local_port()));
    browser.type_password(PASSWORD);
    const LOOK: &str = r#"(() => {
        const input = document.getElementById("password");
        const eye = document.getElementById("toggle");
        const shown = (part) => getComputedStyle(eye.querySelector(part)).display !== "none";
        return [input.type, input.value, eye.getAttribute("aria-label"),
                eye.getAttribute("aria-pressed"), shown(".eye-on"), shown(".eye-off")];
    })()"#;
    let hidden = json!(["password", PASSWORD, "Show password", "false", true, false]);
    assert_eq!(browser.eval(LOOK), hidden);
    browser.tap("#toggle");
    browser.until("document.getElementById('password').type === 'text'");
    assert_eq!(
        browser.eval(LOOK),
        json!(["text", PASSWORD, "Hide password", "true", false, true])
    );
    browser.tap("#toggle");
    browser.until("document.getElementById('password').type === 'password'");
    assert_eq!(browser.eval(LOOK), hidden);
    // Neither press of the eye sent the form: the same password still logs in.
    browser.tap("#submit");
    browser.connected();
    browser.assert_no_script_errors();
}

/// A picture of one colour, or of a left and a right one.
fn picture(
    folder: &Path,
    name: &str,
    (width, height): (i32, i32),
    left: u32,
    right: u32,
) -> PathBuf {
    let image = Pixbuf::new(Colorspace::Rgb, false, 8, width, height).unwrap();
    image.fill(left);
    for y in 0..height {
        for x in width / 2..width {
            let [r, g, b, _] = right.to_be_bytes();
            image.put_pixel(x as u32, y as u32, r, g, b, 255);
        }
    }
    let path = folder.join(name);
    image.savev(&path, "png", &[]).unwrap();
    path
}

/// The deck's frame as the app's glue hands it to the server.
fn deck_frame(frame: VirtualFrame) -> DeckFrame {
    match frame {
        VirtualFrame::Key { key, jpeg } => DeckFrame::Key { key, jpeg },
        VirtualFrame::Background { jpeg } => DeckFrame::Background { jpeg },
        VirtualFrame::Brightness(percent) => DeckFrame::Brightness(percent),
        VirtualFrame::Reset => DeckFrame::Reset,
    }
}

/// The real HID hub serving a virtual deck.
struct Hub {
    hid: HidController,
    events: Receiver<MonitorEvent>,
    link: VirtualDeckLink,
}

impl Hub {
    fn start() -> Self {
        let (sender, events) = mpsc::channel();
        let hid = start_hub(&SimBus::default(), sender);
        let (deck, link) = virtual_deck_pair();
        hid.attach_virtual(deck);
        let hub = Self { hid, events, link };
        hub.wait(|event| {
            matches!(
                event,
                MonitorEvent::Connection(ConnectionState::Connected { .. })
            )
        });
        hub
    }

    fn wait(&self, found: impl Fn(&MonitorEvent) -> bool) {
        loop {
            let event = self.events.recv_timeout(WAIT).expect("a hub event");
            if found(&event) {
                return;
            }
        }
    }

    /// Draws `command` and waits until the hub has sent it to the deck.
    fn draw(&self, command: ArtworkCommand) {
        self.hid.send_artwork(&VIRTUAL_CLASSIC, command).unwrap();
        self.wait(|event| {
            if let MonitorEvent::ArtworkResult { result, .. } = event {
                assert_eq!(*result, Ok(()));
                return true;
            }
            false
        });
    }
}

#[test]
fn p259_the_page_shows_the_fifteen_keys_with_pictures_text_live_values_background_and_dimming() {
    let Some(chrome) = available() else {
        return;
    };
    let scratch = Scratch::new("pictures");
    let hub = Hub::start();
    let frames = hub.link.frames();
    let snapshot_link = hub.link.clone();
    let (server, _inputs) = start_server(Box::new(move || {
        snapshot_link
            .snapshot()
            .into_iter()
            .map(deck_frame)
            .collect()
    }));
    let server = Arc::new(server);
    let publisher = server.clone();
    thread::spawn(move || {
        for frame in frames {
            publisher.publish(deck_frame(frame));
        }
    });

    hub.draw(ArtworkCommand::Assign {
        target: ArtworkTarget::Keypad(1),
        path: picture(
            scratch.path(),
            "red.png",
            (72, 72),
            0xff00_00ff,
            0xff00_00ff,
        ),
    });
    let text = |words: &str| ArtworkCommand::ComposeButton {
        key: 2,
        path: None,
        text: ButtonText {
            text: words.into(),
            ..ButtonText::default()
        },
    };
    hub.draw(text("WW"));
    let live = |words: &str| ArtworkCommand::ComposeInfo {
        target: ArtworkTarget::Keypad(3),
        path: None,
        strip_path: None,
        value: InfoValue::text(Glyph::None, words),
    };
    hub.draw(live("12:34"));
    hub.draw(ArtworkCommand::Assign {
        target: ArtworkTarget::TouchStripBackground,
        path: picture(
            scratch.path(),
            "background.png",
            (480, 272),
            0x0000_ffff,
            0x00ff_00ff,
        ),
    });
    hub.hid
        .send_control(&VIRTUAL_CLASSIC, DeviceAction::Brightness(100))
        .unwrap();

    let mut browser = Browser::start(&chrome);
    browser.open(&address(server.local_port()));
    browser.log_in(PASSWORD);
    // Fifteen keys, five across and three down.
    let places = browser.eval(
        "Array.from(document.querySelectorAll('.key'), (key) => { \
            const r = key.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.top)]; })",
    );
    let places = places.as_array().unwrap();
    assert_eq!(places.len(), 15);
    let different = |axis: usize| {
        let mut values: Vec<i64> = places.iter().map(|at| at[axis].as_i64().unwrap()).collect();
        values.sort_unstable();
        values.dedup();
        values.len()
    };
    assert_eq!((different(0), different(1)), (5, 3));
    browser.until(
        "document.querySelectorAll('.pic img').length === 3 && \
         document.getElementById('grid').style.getPropertyValue('--bg') && \
         document.getElementById('grid').style.getPropertyValue('--dim') === '0.000'",
    );
    let rects: Vec<[f64; 4]> = (1..=15).map(|number| browser.rect(&key(number))).collect();
    let centre = |shot: &Pixbuf, number: usize| {
        let [left, top, width, height] = rects[number - 1];
        pixel(shot, left + width / 2.0, top + height / 2.0)
    };
    let shot = browser.screenshot();
    // The key's picture.
    assert!(
        near(centre(&shot, 1), [255, 0, 0]),
        "{:?}",
        centre(&shot, 1)
    );
    // The text and the live value are drawn on their keys.
    assert!(bright(&inside(&shot, rects[1])) > 20, "the key's text");
    assert!(bright(&inside(&shot, rects[2])) > 20, "the live value");
    // Each key without a picture is a window onto its part of the background.
    for (number, colour) in [
        (6, [0, 0, 255]),
        (10, [0, 255, 0]),
        (11, [0, 0, 255]),
        (15, [0, 255, 0]),
    ] {
        assert!(
            near(centre(&shot, number), colour),
            "key {number}: {:?}",
            centre(&shot, number)
        );
    }

    // New text and a new reading replace the pictures on the open page.
    let pictures = |browser: &mut Browser| {
        browser
            .eval("[2, 3].map((n) => document.querySelector(`.key:nth-child(${n}) .pic img`).src)")
    };
    let before = pictures(&mut browser);
    let (text_before, live_before) = (inside(&shot, rects[1]), inside(&shot, rects[2]));
    hub.draw(text("I"));
    hub.draw(live("99%"));
    let [old_text, old_live] = [before[0].clone(), before[1].clone()];
    browser.until(&format!(
        "[[2, {old_text}], [3, {old_live}]].every(([n, old]) => \
         document.querySelector(`.key:nth-child(${{n}}) .pic img`).src !== old)"
    ));
    let shot = browser.screenshot();
    assert_ne!(inside(&shot, rects[1]), text_before, "the new text");
    assert_ne!(inside(&shot, rects[2]), live_before, "the new reading");

    // The deck's brightness dims pictures and background alike.
    hub.hid
        .send_control(&VIRTUAL_CLASSIC, DeviceAction::Brightness(20))
        .unwrap();
    browser.until("document.getElementById('grid').style.getPropertyValue('--dim') === '0.720'");
    let shot = browser.screenshot();
    let dimmed = |found: [u8; 3], channel: usize| {
        let expected = (255.0 * (1.0 - 0.72_f64)) as u8;
        assert!(found[channel].abs_diff(expected) <= 16, "{found:?}");
    };
    dimmed(centre(&shot, 1), 0);
    dimmed(centre(&shot, 6), 2);
    dimmed(centre(&shot, 10), 1);
    browser.assert_no_script_errors();
}

#[test]
fn p260_keys_are_pressed_with_the_mouse_or_several_fingers_and_sliding_off_releases() {
    let Some(chrome) = available() else {
        return;
    };
    let (_server, inputs, mut browser) = deck_page(&chrome);
    let shown_pressed = |browser: &mut Browser| {
        browser.eval(
            "Array.from(document.querySelectorAll('.key'), (key, index) => \
             key.classList.contains('pressed') ? index + 1 : 0).filter(Boolean)",
        )
    };

    // Two fingers at once, lifted one by one.
    let (one, five) = (browser.centre(&key(1)), browser.centre(&key(5)));
    browser.touch("touchStart", &[(1, one)]);
    browser.touch("touchStart", &[(1, one), (2, five)]);
    assert_eq!(next_input(&inputs), pressed(1));
    assert_eq!(next_input(&inputs), pressed(5));
    assert_eq!(shown_pressed(&mut browser), json!([1, 5]));
    browser.touch("touchEnd", &[(1, one)]);
    assert_eq!(next_input(&inputs), released(1));
    assert_eq!(shown_pressed(&mut browser), json!([5]));
    browser.touch("touchEnd", &[]);
    assert_eq!(next_input(&inputs), released(5));
    assert_eq!(shown_pressed(&mut browser), json!([]));

    // A finger that slides off lets go at once, and presses nothing where it goes.
    let (two, seven) = (browser.centre(&key(2)), browser.centre(&key(7)));
    browser.touch("touchStart", &[(1, two)]);
    assert_eq!(next_input(&inputs), pressed(2));
    browser.touch("touchMove", &[(1, seven)]);
    assert_eq!(next_input(&inputs), released(2));
    assert_eq!(shown_pressed(&mut browser), json!([]));
    browser.touch("touchEnd", &[]);

    // The mouse: press, release, and sliding off.
    browser.call(
        "Emulation.setTouchEmulationEnabled",
        json!({"enabled": false}),
    );
    let (four, nine) = (browser.centre(&key(4)), browser.centre(&key(9)));
    browser.mouse("mouseMoved", four, false);
    browser.mouse("mousePressed", four, true);
    assert_eq!(next_input(&inputs), pressed(4));
    assert_eq!(shown_pressed(&mut browser), json!([4]));
    browser.mouse("mouseReleased", four, false);
    assert_eq!(next_input(&inputs), released(4));
    browser.mouse("mousePressed", four, true);
    assert_eq!(next_input(&inputs), pressed(4));
    browser.mouse("mouseMoved", nine, true);
    assert_eq!(next_input(&inputs), released(4));
    assert_eq!(shown_pressed(&mut browser), json!([]));
    browser.mouse("mouseReleased", nine, false);
    // Nothing else was sent: the next key is the next thing the deck hears.
    browser.mouse("mousePressed", nine, true);
    assert_eq!(next_input(&inputs), pressed(9));
    browser.mouse("mouseReleased", nine, false);
    assert_eq!(next_input(&inputs), released(9));
    browser.assert_no_script_errors();
}

#[test]
fn p261_a_focused_key_is_pressed_with_enter_or_space() {
    let Some(chrome) = available() else {
        return;
    };
    let (_server, inputs, mut browser) = deck_page(&chrome);
    for _ in 0..3 {
        browser.keyboard("rawKeyDown", "Tab", "Tab", 9, false);
        browser.keyboard("keyUp", "Tab", "Tab", 9, false);
    }
    browser.until("document.activeElement.getAttribute('aria-label') === 'Key 3'");
    for (name, code, number) in [("Enter", "Enter", 13), (" ", "Space", 32)] {
        browser.keyboard("keyDown", name, code, number, false);
        assert_eq!(next_input(&inputs), pressed(3), "{code}");
        browser.until("document.activeElement.classList.contains('pressed')");
        // The keyboard's own repeats of a held key press nothing again.
        browser.keyboard("keyDown", name, code, number, true);
        browser.keyboard("keyDown", name, code, number, true);
        browser.keyboard("keyUp", name, code, number, false);
        assert_eq!(next_input(&inputs), released(3), "{code}");
        browser.until("!document.activeElement.classList.contains('pressed')");
    }
    assert!(inputs.try_recv().is_err(), "two presses, two releases");
    browser.assert_no_script_errors();
}

#[test]
fn p262_holding_a_key_for_two_seconds_shows_progress_and_runs_its_hold_action() {
    let Some(chrome) = available() else {
        return;
    };
    let scratch = Scratch::new("hold");
    let mut store = LayerStore::open_at_model(scratch.path(), &VIRTUAL_CLASSIC).unwrap();
    for (trigger, name) in [
        (Trigger::KeyPress(1), "tapped"),
        (Trigger::KeyHold(1), "held"),
    ] {
        store
            .bind("Base", trigger, Action::Emit(name.into()))
            .unwrap();
    }
    let hub = Hub::start();
    let (server, inputs) = plain_server();
    let link = hub.link.clone();
    thread::spawn(move || {
        for input in inputs {
            link.press(input.key, input.pressed);
        }
    });
    // The app's own tap and hold recognition over the hub's key reports.
    let mut recognizer = KeyHoldRecognizer::new(&VIRTUAL_CLASSIC);
    let started = Instant::now();
    // What one report from the page runs: it states every key, the last one closes it.
    let report = |recognizer: &mut KeyHoldRecognizer| {
        let mut run = Vec::new();
        loop {
            let event = hub.events.recv_timeout(WAIT).expect("a key report");
            if let MonitorEvent::Input {
                event: Event::Key { index, pressed },
                ..
            } = event
            {
                let now = started.elapsed();
                run.extend(recognizer.update(&store, index, pressed, now));
                if index == 14 {
                    return run;
                }
            }
        }
    };

    let mut browser = Browser::start(&chrome);
    browser.open(&address(server.local_port()));
    browser.log_in(PASSWORD);
    // The moments the key shows pressed, then its bar.
    browser.eval(
        r#"window.marks = {};
        const watched = document.querySelector(".key");
        new MutationObserver(() => {
            for (const name of ["pressed", "holding"]) {
                if (watched.classList.contains(name) && !(name in window.marks)) {
                    window.marks[name] = performance.now();
                }
            }
        }).observe(watched, { attributes: true, attributeFilter: ["class"] });"#,
    );
    let at = browser.centre(&key(1));

    // A short press is a tap, and shows no bar.
    browser.touch("touchStart", &[(1, at)]);
    let down = report(&mut recognizer);
    assert_eq!(down, [], "a key with a hold action waits for the release");
    browser.touch("touchEnd", &[]);
    let up = report(&mut recognizer);
    assert_eq!(up.len(), 1);
    assert_eq!(up[0].trigger, Trigger::KeyPress(1));
    assert_eq!(up[0].action, Action::Emit("tapped".into()));
    assert_eq!(browser.eval("'holding' in window.marks"), json!(false));

    // Held: the bar fills, and at two seconds the hold action is due.
    browser.eval("window.marks = {}");
    let pressed_at = Instant::now();
    browser.touch("touchStart", &[(1, at)]);
    assert_eq!(report(&mut recognizer), []);
    let bar = browser.until(
        r#"(() => {
            const key = document.querySelector(".key");
            const fill = key.querySelector(".hold > span");
            const animation = fill.getAnimations()[0];
            return key.classList.contains("holding") && animation && {
                opacity: getComputedStyle(key.querySelector(".hold")).opacity,
                duration: animation.effect.getTiming().duration,
                wait: window.marks.holding - window.marks.pressed
            };
        })()"#,
    );
    assert_eq!(bar["opacity"], "1", "{bar}");
    assert_eq!(bar["duration"], 1700, "{bar}");
    let wait = bar["wait"].as_f64().unwrap();
    assert!((290.0..1500.0).contains(&wait), "{bar}");
    assert_eq!(recognizer.poll(&store, started.elapsed()), []);
    let filled = browser.eval(
        r#"(async () => {
            const fill = document.querySelector(".key .hold > span");
            await fill.getAnimations()[0].finished;
            return fill.getBoundingClientRect().width /
                   fill.parentElement.getBoundingClientRect().width;
        })()"#,
    );
    assert!((filled.as_f64().unwrap() - 1.0).abs() < 0.01, "{filled}");
    let deadline = recognizer.next_deadline().expect("a hold is pending");
    let held = loop {
        let due = recognizer.poll(&store, started.elapsed());
        if !due.is_empty() {
            break due;
        }
        assert!(
            started.elapsed() < deadline + WAIT,
            "the hold never came due"
        );
        thread::yield_now();
    };
    assert!(pressed_at.elapsed() >= HOLD_DURATION);
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].trigger, Trigger::KeyHold(1));
    assert_eq!(held[0].action, Action::Emit("held".into()));
    browser.touch("touchEnd", &[]);
    let up = report(&mut recognizer);
    assert_eq!(up, [], "the release after a hold runs nothing");
    browser.until("!document.querySelector('.key').classList.contains('holding')");
    browser.assert_no_script_errors();
}

#[test]
fn p263_the_deck_menu_goes_full_screen_and_back() {
    let Some(chrome) = available() else {
        return;
    };
    let (_server, inputs, mut browser) = deck_page(&chrome);
    for (label, full, after) in [
        ("Full screen", true, "Exit full screen"),
        ("Exit full screen", false, "Full screen"),
    ] {
        browser.tap("#menu");
        browser.until("!document.getElementById('sheet').hidden");
        assert_eq!(browser.text("#fullscreen-label"), label);
        browser.tap("#fullscreen");
        browser.until(&format!(
            "!!document.fullscreenElement === {full} && \
             document.getElementById('fullscreen-label').textContent === {after:?}"
        ));
        assert_eq!(
            browser.eval("document.getElementById('sheet').hidden"),
            json!(true),
            "the menu closes"
        );
    }
    // The deck still works.
    browser.tap(&key(2));
    assert_eq!(next_input(&inputs), pressed(2));
    assert_eq!(next_input(&inputs), released(2));
    browser.assert_no_script_errors();
}

#[test]
fn p264_leave_logs_out() {
    let Some(chrome) = available() else {
        return;
    };
    let (server, _inputs, mut browser) = deck_page(&chrome);
    let port = server.local_port();
    assert_eq!(server.viewers().len(), 1);
    browser.tap("#menu");
    browser.until("!document.getElementById('sheet').hidden");
    browser.tap("#leave");
    browser.on_login_page();
    let deadline = Instant::now() + WAIT;
    while !server.viewers().is_empty() {
        assert!(Instant::now() < deadline, "the viewer is still listed");
        thread::yield_now();
    }
    // The session is over: opening the address again asks for the password.
    browser.open(&address(port));
    browser.on_login_page();
    browser.log_in(PASSWORD);
    browser.assert_no_script_errors();
}

#[test]
fn p265_the_menu_shows_the_connection_status_and_address_and_upright_asks_to_turn_the_phone() {
    let Some(chrome) = available() else {
        return;
    };
    let (server, inputs, mut browser) = deck_page(&chrome);
    browser.tap("#menu");
    browser.until("!document.getElementById('sheet').hidden");
    assert_eq!(browser.text("#status"), "Connected to sdeck-plus.");
    assert_eq!(
        browser.text("#host"),
        format!("{HOST}:{}", server.local_port())
    );
    assert!(browser.rect("#status")[2] > 0.0 && browser.rect("#host")[2] > 0.0);
    assert_eq!(
        browser.eval("document.getElementById('dot').getAttribute('aria-label')"),
        json!("Connected")
    );
    browser.tap("#menu");
    browser.until("document.getElementById('sheet').hidden");

    const HINT: &str = "getComputedStyle(document.getElementById('turn')).display";
    assert_eq!(browser.eval(HINT), json!("none"), "sideways: no hint");
    browser.screen(390, 844);
    browser.until(&format!("{HINT} !== 'none'"));
    assert!(browser.rect("#turn")[3] > 0.0);
    assert_eq!(
        browser.text("#turn").trim(),
        "Turn your phone sideways for bigger keys. The deck still works here."
    );
    // It still does: fifteen keys on the screen, and they press.
    browser.until(
        "Array.from(document.querySelectorAll('.key'), (k) => k.getBoundingClientRect())\
         .filter((r) => r.width > 0 && r.left >= 0 && r.right <= 390 && r.bottom <= 844)\
         .length === 15",
    );
    browser.tap(&key(15));
    assert_eq!(next_input(&inputs), pressed(15));
    assert_eq!(next_input(&inputs), released(15));
    browser.screen(844, 390);
    browser.until(&format!("{HINT} === 'none'"));
    browser.assert_no_script_errors();
}

/// A TCP relay between the browser and the server that can lose the network.
struct Network {
    port: u16,
    state: Arc<Mutex<Line>>,
    refused: Receiver<String>,
}

struct Line {
    server: u16,
    down: bool,
    open: Vec<TcpStream>,
}

impl Network {
    fn start(server: u16) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(Line {
            server,
            down: false,
            open: Vec::new(),
        }));
        let (sender, refused) = mpsc::channel();
        let shared = state.clone();
        thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let (down, server) = {
                    let line = shared.lock().unwrap();
                    (line.down, line.server)
                };
                if down {
                    let sender = sender.clone();
                    thread::spawn(move || {
                        let mut stream = stream;
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        let mut head = [0u8; 64];
                        let read = stream.read(&mut head).unwrap_or(0);
                        let _ = sender.send(String::from_utf8_lossy(&head[..read]).into_owned());
                    });
                    continue;
                }
                let Ok(upstream) = TcpStream::connect((Ipv4Addr::LOCALHOST, server)) else {
                    continue;
                };
                shared
                    .lock()
                    .unwrap()
                    .open
                    .extend([stream.try_clone().unwrap(), upstream.try_clone().unwrap()]);
                for (from, to) in [
                    (stream.try_clone().unwrap(), upstream.try_clone().unwrap()),
                    (upstream, stream),
                ] {
                    thread::spawn(move || {
                        let (mut from, mut to) = (from, to);
                        let _ = std::io::copy(&mut from, &mut to);
                        let _ = to.shutdown(Shutdown::Both);
                    });
                }
            }
        });
        Self {
            port,
            state,
            refused,
        }
    }

    fn lose(&self) {
        let mut line = self.state.lock().unwrap();
        line.down = true;
        for stream in line.open.drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn restore(&self) {
        self.state.lock().unwrap().down = false;
    }

    /// Waits until the page has tried its WebSocket `count` times with the network down.
    fn attempts(&self, count: usize) {
        let mut seen = 0;
        while seen < count {
            let request = self
                .refused
                .recv_timeout(WAIT)
                .expect("the page tries again by itself");
            if request.starts_with("GET /ws ") {
                seen += 1;
            }
        }
    }
}

const OVERLAY: &str = r#"(() => {
    const overlay = document.getElementById("overlay");
    if (overlay.hidden) return null;
    const action = document.getElementById("action");
    return [document.getElementById("message").textContent, action.textContent,
            document.getElementById("stage").inert];
})()"#;

#[test]
fn p266_a_lost_connection_comes_back_by_itself_or_with_try_now() {
    let Some(chrome) = available() else {
        return;
    };
    let (server, inputs) = plain_server();
    let network = Network::start(server.local_port());
    let mut browser = Browser::start(&chrome);
    browser.open(&address(network.port));
    browser.log_in(PASSWORD);
    let lost = json!(["Connection lost. Reconnecting\u{2026}", "Try now", true]);

    // By itself.
    network.lose();
    browser.until(&format!("!!{OVERLAY}"));
    assert_eq!(browser.eval(OVERLAY), lost);
    network.attempts(1);
    network.restore();
    browser.connected();
    assert_eq!(browser.eval(OVERLAY), Value::Null);

    // With Try now, long before the next attempt of its own: after three failures that one
    // is eight seconds away.
    network.lose();
    browser.until(&format!("!!{OVERLAY}"));
    network.attempts(3);
    // The third attempt's own check of the session has ended: the next retry is set.
    browser.until("!document.getElementById('overlay').hidden");
    network.restore();
    let asked = Instant::now();
    browser.tap("#action");
    browser.connected();
    assert!(
        asked.elapsed() < Duration::from_secs(5),
        "Try now waited {:?}",
        asked.elapsed()
    );
    assert_eq!(browser.eval(OVERLAY), Value::Null);
    browser.tap(&key(1));
    assert_eq!(next_input(&inputs), pressed(1));
    assert_eq!(next_input(&inputs), released(1));
    browser.assert_no_script_errors();
}

#[test]
fn p266_the_page_says_it_was_turned_off_disconnected_or_to_log_in_again() {
    let Some(chrome) = available() else {
        return;
    };
    let (server, _inputs) = plain_server();
    let network = Network::start(server.local_port());
    let mut browser = Browser::start(&chrome);
    browser.open(&address(network.port));
    browser.log_in(PASSWORD);

    // Disconnected by the app.
    server.disconnect(server.viewers()[0].id);
    browser.until(&format!("!!{OVERLAY}"));
    assert_eq!(
        browser.eval(OVERLAY),
        json!([
            "This device was disconnected from sdeck-plus.",
            "Log in again",
            true
        ])
    );
    browser.tap("#action");
    browser.on_login_page();
    browser.log_in(PASSWORD);

    // A new password.
    server.set_password(build_verifier(NEW_PASSWORD).unwrap());
    browser.until(&format!("!!{OVERLAY}"));
    assert_eq!(
        browser.eval(OVERLAY),
        json!(["The password changed. Log in again.", "Log in again", true])
    );
    browser.tap("#action");
    browser.on_login_page();
    browser.log_in(NEW_PASSWORD);

    // Turned off, and on again: the page waits, then comes back by itself to log in.
    server.stop();
    browser.until(&format!("!!{OVERLAY}"));
    assert_eq!(
        browser.eval(OVERLAY),
        json!([
            "The Virtual Deck was turned off in sdeck-plus.",
            "Try now",
            true
        ])
    );
    let (again, _inputs) = plain_server();
    network.state.lock().unwrap().server = again.local_port();
    browser.on_login_page();
    browser.log_in(PASSWORD);
    browser.assert_no_script_errors();
}
