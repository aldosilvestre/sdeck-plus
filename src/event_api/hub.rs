//! The HID hub: one thread enumerates every supported device, one worker thread
//! serves each, and artwork and controls are addressed to a MODEL and fanned
//! out to every live device of it. An attached virtual deck is listed with
//! the devices and served the same way (see `virtual_device`).
//!
//! Lock rule: [`Shared`] is locked only to route messages between channels. It
//! is never held across a HID call, a send that can block, or a join.

use super::{
    command_target,
    device_controls::Controls,
    device_worker::{DeviceWorker, Prepare},
    not_found_message,
    virtual_device::{Served, VirtualSlot},
    ArtworkCommand, ConnectionState, Device, DeviceAction, DeviceId, DeviceKey, HidController,
    HidHandle, HubClosed, MonitorEvent, StopSignal,
};
use crate::{device_control::DesiredState, device_model::DeviceModel, image_output};
use std::{
    collections::{HashMap, HashSet},
    marker::PhantomData,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, Receiver, RecvTimeoutError, Sender},
        Arc, Mutex, MutexGuard,
    },
    thread,
    time::{Duration, Instant},
};

/// How often the hub looks at the clock while it waits.
const SLICE: Duration = Duration::from_millis(50);
/// How often a router looks at stop while it waits for a command.
const ROUTE_POLL: Duration = Duration::from_millis(100);

/// How long the hub waits between enumerations.
#[derive(Clone, Copy)]
pub(super) struct Cadence {
    pub(super) search: Duration,
    pub(super) after_unplug: Duration,
}

impl Default for Cadence {
    fn default() -> Self {
        Self {
            search: Duration::from_secs(2),
            after_unplug: Duration::from_secs(1),
        }
    }
}

/// A supported device that was listed; opened only if the hub wants it.
pub(super) struct Candidate<D> {
    pub(super) key: DeviceKey,
    pub(super) open: Box<dyn FnOnce() -> Result<D, String> + Send>,
}

/// Models are told apart by id: a virtual model has no product id.
type ModelKey = &'static str;

struct Slot {
    id: DeviceId,
    model: &'static DeviceModel,
    artwork: Sender<ArtworkCommand>,
    controls: Sender<DeviceAction>,
}

#[derive(Default)]
struct State {
    /// Live workers in the order they attached; the first is the active one.
    workers: Vec<Slot>,
    /// Paths with a worker that has not finished with its device yet.
    occupied: HashSet<String>,
    /// Paths a worker let go of since the current listing began: what it
    /// lists there may be the device that just left.
    freed: HashSet<String>,
    /// Work addressed to a model that had no live device, in send order.
    pending: HashMap<Option<ModelKey>, Vec<ArtworkCommand>>,
    /// The latest complete picture of each model: its last snapshot plus the
    /// single newest command of every target since.
    snapshots: HashMap<ModelKey, Vec<ArtworkCommand>>,
    /// What each model was last asked for, for devices that attach later.
    /// `None` is intent sent before any model was known.
    desired: HashMap<Option<ModelKey>, DesiredState>,
    /// The model last attached on each path.
    last_model: HashMap<String, ModelKey>,
    last_active: Option<ModelKey>,
    served: bool,
    closed: bool,
}

impl State {
    fn refresh_active(&mut self) {
        if let Some(slot) = self.workers.first() {
            self.last_active = Some(slot.model.id);
        }
    }
}

/// Work queued for a device that is not there. It is coalesced like the
/// snapshot cache, so the hold is bounded by the number of targets: a newer
/// command for a target replaces the older one and a snapshot replaces all.
fn hold(list: &mut Vec<ArtworkCommand>, command: ArtworkCommand) {
    remember(list, &command);
}

/// Keep the newest command per target so the cache stays as small as the
/// device it describes.
fn remember(list: &mut Vec<ArtworkCommand>, command: &ArtworkCommand) {
    let Some(target) = command_target(command) else {
        *list = vec![command.clone()];
        return;
    };
    for held in list.iter_mut() {
        if let ArtworkCommand::Replace(inner) = held {
            inner.retain(|old| command_target(old) != Some(target));
        }
    }
    list.retain(|old| command_target(old).is_none_or(|old| old != target));
    list.push(command.clone());
}

/// What a worker starts from.
pub(super) struct Attachment {
    pub(super) artwork: Receiver<ArtworkCommand>,
    pub(super) controls: Receiver<DeviceAction>,
    pub(super) desired: DesiredState,
}

pub(super) struct Shared {
    state: Mutex<State>,
    events: Sender<MonitorEvent>,
}

impl Shared {
    fn new(events: Sender<MonitorEvent>) -> Self {
        Self {
            state: Mutex::default(),
            events,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// Send artwork to the model the one-session adapter addresses: the first
    /// connected device's, or the last one's while none is. The model is read
    /// under the same lock that queues the command, so a device attaching in
    /// between cannot leave it held for nobody.
    fn send_artwork_to_active(&self, command: ArtworkCommand) -> Result<(), HubClosed> {
        let state = self.lock();
        let model = state.last_active;
        Self::queue_artwork(state, model, command)
    }

    /// [`Self::send_artwork_to_active`] for a control. With no model yet the
    /// intent is retained for the first device.
    fn send_control_to_active(&self, action: DeviceAction) -> Result<(), HubClosed> {
        let state = self.lock();
        let model = state.last_active;
        self.queue_control(state, model, action)
    }

    /// Send artwork to every live device of the model; with none, hold it for
    /// the next. `None` is "no model yet", for work sent before any device.
    pub(super) fn send_artwork(
        &self,
        model: Option<ModelKey>,
        command: ArtworkCommand,
    ) -> Result<(), HubClosed> {
        Self::queue_artwork(self.lock(), model, command)
    }

    fn queue_artwork(
        mut guard: MutexGuard<'_, State>,
        model: Option<ModelKey>,
        command: ArtworkCommand,
    ) -> Result<(), HubClosed> {
        let state = &mut *guard;
        if state.closed {
            return Err(HubClosed);
        }
        let mut delivered = false;
        if let Some(id) = model {
            remember(state.snapshots.entry(id).or_default(), &command);
            for slot in state.workers.iter().filter(|slot| slot.model.id == id) {
                delivered |= slot.artwork.send(command.clone()).is_ok();
            }
        }
        if !delivered {
            hold(state.pending.entry(model).or_default(), command);
        }
        Ok(())
    }

    /// Send a control to every live device of the model. The model remembers
    /// it either way, and a model with no device says so.
    pub(super) fn send_control(
        &self,
        model: Option<ModelKey>,
        action: DeviceAction,
    ) -> Result<(), HubClosed> {
        self.queue_control(self.lock(), model, action)
    }

    fn queue_control(
        &self,
        mut guard: MutexGuard<'_, State>,
        model: Option<ModelKey>,
        action: DeviceAction,
    ) -> Result<(), HubClosed> {
        let state = &mut *guard;
        if state.closed {
            return Err(HubClosed);
        }
        let applied = state
            .desired
            .entry(model)
            .or_default()
            .apply(&action)
            .map_err(|error| error.to_string());
        let mut delivered = false;
        if let Some(id) = model {
            for slot in state.workers.iter().filter(|slot| slot.model.id == id) {
                delivered |= slot.controls.send(action.clone()).is_ok();
            }
        }
        drop(guard);
        if !delivered {
            let result = applied
                .and_then(|()| Err("HID device disconnected; control intent retained".to_owned()));
            let _ = self.events.send(MonitorEvent::DeviceResult {
                device: None,
                action,
                result,
            });
        }
        Ok(())
    }

    fn live(&self) -> usize {
        self.lock().workers.len()
    }

    /// A listing is about to be taken; what was freed before it is in it.
    fn begin_listing(&self) {
        self.lock().freed.clear();
    }

    /// Reserve a path; false when a worker still has it, or had it while the
    /// current listing was taken: the next one says what is there now.
    fn claim(&self, path: &str) -> bool {
        let mut state = self.lock();
        !state.freed.contains(path) && state.occupied.insert(path.to_owned())
    }

    pub(super) fn release(&self, path: &str) {
        let mut state = self.lock();
        state.occupied.remove(path);
        state.freed.insert(path.to_owned());
    }

    /// Start routing to a new device. A device that is not a mirror of a live
    /// one gets what was held for its model; a mirror, or a path never seen
    /// before, gets the model's whole current picture.
    fn attach(&self, key: &DeviceKey) -> Attachment {
        let mut guard = self.lock();
        let state = &mut *guard;
        let id = key.model.id;
        let seen = state.last_model.insert(key.path.clone(), id);
        if let Some(previous) = seen.filter(|previous| *previous != id) {
            // The same port now has another model. What was held for the old
            // model (artwork, controls, its picture) means nothing to the new
            // one, and must not replay stale if the old model returns later.
            // It is dropped only when no other live device of the old model
            // remains to take it; then it is kept.
            if !state.workers.iter().any(|slot| slot.model.id == previous) {
                state.pending.remove(&Some(previous));
                state.desired.remove(&Some(previous));
                state.snapshots.remove(&previous);
            }
        }
        let mirrored = state.workers.iter().any(|slot| slot.model.id == id);
        let unaddressed = if state.served {
            Vec::new()
        } else {
            state.pending.remove(&None).unwrap_or_default()
        };
        for command in &unaddressed {
            remember(state.snapshots.entry(id).or_default(), command);
        }
        if !state.served {
            // Intent sent before any model was known goes to the first one.
            if let Some(early) = state.desired.remove(&None) {
                state.desired.entry(Some(id)).or_insert(early);
            }
        }
        let held = state.pending.remove(&Some(id)).unwrap_or_default();
        // What was sent before any model was known is in the snapshot by now,
        // and only the first device, on a path never seen, finds any of it.
        let replay = if mirrored || seen.is_none() {
            state.snapshots.get(&id).cloned().unwrap_or_default()
        } else {
            held
        };
        state.served = true;
        let (artwork, artwork_commands) = channel();
        let (controls, control_commands) = channel();
        for command in replay {
            let _ = artwork.send(command);
        }
        state.workers.push(Slot {
            id: key.id(),
            model: key.model,
            artwork,
            controls,
        });
        state.refresh_active();
        Attachment {
            artwork: artwork_commands,
            controls: control_commands,
            desired: state.desired.get(&Some(id)).cloned().unwrap_or_default(),
        }
    }

    /// Stop routing to a worker; what it never got is held for the next device
    /// of its model, as it would have waited in a queue.
    pub(super) fn detach(&self, id: DeviceId, artwork: &Receiver<ArtworkCommand>) {
        let mut guard = self.lock();
        let state = &mut *guard;
        let Some(at) = state.workers.iter().position(|slot| slot.id == id) else {
            return;
        };
        let slot = state.workers.remove(at);
        let held = state.pending.entry(Some(slot.model.id)).or_default();
        for command in artwork.try_iter() {
            hold(held, command);
        }
        state.refresh_active();
    }

    fn close(&self) {
        self.lock().closed = true;
    }
}

fn route_artwork(shared: &Shared, stop: &StopSignal, commands: Receiver<ArtworkCommand>) {
    while stop.live() {
        match commands.recv_timeout(ROUTE_POLL) {
            Ok(command) => {
                if shared.send_artwork_to_active(command).is_err() {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn route_controls(shared: &Shared, stop: &StopSignal, commands: Receiver<DeviceAction>) {
    while stop.live() {
        match commands.recv_timeout(ROUTE_POLL) {
            Ok(action) => {
                if shared.send_control_to_active(action).is_err() {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// A router thread for the senders of one model: everything sent into them is
/// addressed to `model`.
pub(super) fn route_artwork_to(
    shared: Arc<Shared>,
    stop: StopSignal,
    model: &'static DeviceModel,
    commands: Receiver<ArtworkCommand>,
) -> std::io::Result<thread::JoinHandle<()>> {
    thread::Builder::new()
        .name(format!("hid-art-{}", model.id))
        .spawn(move || {
            while stop.live() {
                match commands.recv_timeout(ROUTE_POLL) {
                    Ok(command) => {
                        if shared.send_artwork(Some(model.id), command).is_err() {
                            return;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        })
}

/// [`route_artwork_to`] for brightness and sleep actions.
pub(super) fn route_controls_to(
    shared: Arc<Shared>,
    stop: StopSignal,
    model: &'static DeviceModel,
    commands: Receiver<DeviceAction>,
) -> std::io::Result<thread::JoinHandle<()>> {
    thread::Builder::new()
        .name(format!("hid-ctl-{}", model.id))
        .spawn(move || {
            while stop.live() {
                match commands.recv_timeout(ROUTE_POLL) {
                    Ok(action) => {
                        if shared.send_control(Some(model.id), action).is_err() {
                            return;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        })
}

/// What the hub last told its consumer while no device was open.
#[derive(PartialEq)]
enum Announced {
    Nothing,
    Searching,
    Unavailable(String),
    Connected,
}

struct Running {
    stop: StopSignal,
    thread: thread::JoinHandle<()>,
}

struct Hub<D, E> {
    enumerate: E,
    sender: Sender<MonitorEvent>,
    prepare: Prepare,
    cadence: Cadence,
    stop: StopSignal,
    shared: Arc<Shared>,
    ended: Arc<AtomicBool>,
    /// The controller's virtual deck; an attach cuts the wait short.
    virtual_deck: VirtualSlot,
    workers: Vec<Running>,
    announced: Announced,
    devices: PhantomData<fn() -> D>,
}

impl<D, E> Hub<D, E>
where
    D: Device + Send + 'static,
    E: FnMut(&StopSignal) -> Result<Vec<Candidate<D>>, String>,
{
    fn serve(&mut self) {
        while self.stop.live() {
            self.reap();
            if !self.say(MonitorEvent::Heartbeat) {
                return;
            }
            // Before looking at what is live: a path freed from here on waits
            // for the next listing, and a device lost from here on is reported
            // by the next pass. So `Searching` comes first after the last one.
            self.shared.begin_listing();
            let idle = self.shared.live() == 0;
            if idle && matches!(self.announced, Announced::Nothing | Announced::Connected) {
                self.announced = Announced::Searching;
                if !self.say(MonitorEvent::Connection(ConnectionState::Searching)) {
                    return;
                }
            }
            let failure = self.cycle();
            if !self.stop.live() {
                return;
            }
            if let Some(reason) = failure.filter(|_| idle && self.shared.live() == 0) {
                let unchanged = self.announced == Announced::Unavailable(reason.clone());
                if !unchanged {
                    self.announced = Announced::Unavailable(reason.clone());
                    let state = ConnectionState::Unavailable(reason);
                    if !self.say(MonitorEvent::Connection(state)) {
                        return;
                    }
                }
            }
            if !self.pause() {
                return;
            }
        }
    }

    /// One enumeration: open every listed device that has no worker yet. A
    /// device that cannot be used never keeps the others from starting.
    fn cycle(&mut self) -> Option<String> {
        let mut candidates = match (self.enumerate)(&self.stop) {
            Ok(candidates) => candidates,
            Err(error) => return Some(error),
        };
        let mut failure = candidates.is_empty().then(not_found_message);
        // The path is the order, whatever order the OS listed them in.
        candidates.sort_by(|a, b| a.key.path.cmp(&b.key.path));
        for candidate in candidates {
            if !self.stop.live() {
                return None;
            }
            if !self.shared.claim(&candidate.key.path) {
                continue;
            }
            if let Err(error) = self.start(candidate) {
                failure.get_or_insert(error);
            }
        }
        failure
    }

    fn start(&mut self, candidate: Candidate<D>) -> Result<(), String> {
        let Candidate { key, open } = candidate;
        let release = |shared: &Shared| shared.release(&key.path);
        let device = match open() {
            Ok(device) => device,
            Err(error) => {
                release(&self.shared);
                return Err(error);
            }
        };
        // Never drive a family without a handler.
        if let Err(error) = key.model.ensure_protocol() {
            drop(device);
            release(&self.shared);
            return Err(error);
        }
        let (id, model) = (key.id(), key.model);
        if !self.stop.live() {
            drop(device);
            release(&self.shared);
            return Ok(());
        }
        self.announced = Announced::Connected;
        // Routed before it is announced: whatever the consumer sends on seeing
        // `Connected` reaches this device.
        let attachment = self.shared.attach(&key);
        if !self.say(MonitorEvent::Connection(ConnectionState::Connected {
            device: id,
            model,
        })) {
            self.shared.detach(id, &attachment.artwork);
            drop(device);
            release(&self.shared);
            return Ok(());
        }
        let stop = self.stop.child();
        let worker = DeviceWorker {
            id,
            path: key.path.clone(),
            model,
            device,
            stop: stop.clone(),
            hub_stop: self.stop.clone(),
            sender: self.sender.clone(),
            artwork: attachment.artwork,
            controls: Controls::for_device(id, model, attachment.controls, attachment.desired),
            prepare: self.prepare.clone(),
            shared: self.shared.clone(),
            ended: self.ended.clone(),
        };
        let spawned = thread::Builder::new()
            .name(format!("streamdeck-hid-{id}"))
            .spawn(move || worker.run());
        match spawned {
            Ok(thread) => {
                self.workers.push(Running { stop, thread });
                Ok(())
            }
            Err(error) => {
                // The worker never ran, so nothing else will free its slot.
                self.shared.detach(id, &channel().1);
                release(&self.shared);
                Err(format!("Could not start the HID worker: {error}"))
            }
        }
    }

    /// Join the workers that have finished.
    fn reap(&mut self) {
        let mut at = 0;
        while at < self.workers.len() {
            if self.workers[at].thread.is_finished() {
                let _ = self.workers.swap_remove(at).thread.join();
            } else {
                at += 1;
            }
        }
    }

    /// Tell the consumer; losing it stops everything.
    fn say(&self, event: MonitorEvent) -> bool {
        let delivered = self.sender.send(event).is_ok();
        if !delivered {
            self.stop.request();
        }
        delivered
    }

    /// Wait for the next enumeration: the search interval, or the shorter one
    /// once a device has gone. False when stopped.
    fn pause(&self) -> bool {
        let mut deadline = Instant::now() + self.cadence.search;
        loop {
            if self.virtual_deck.take_rescan() {
                return true;
            }
            if self.ended.swap(false, Ordering::AcqRel) {
                deadline = deadline.min(Instant::now() + self.cadence.after_unplug);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return true;
            }
            if !self.stop.wait(left.min(SLICE)) {
                return false;
            }
        }
    }

    /// Stop every worker, then wait for each to blank and release its device.
    fn finish(&mut self) {
        self.stop.request();
        self.shared.close();
        for worker in &self.workers {
            worker.stop.request();
        }
        for worker in self.workers.drain(..) {
            let _ = worker.thread.join();
        }
    }
}

/// Start the hub on its own thread. `enumerate` lists the supported devices
/// without opening them; `prepare` turns artwork into reports for a model.
/// The virtual deck the controller attaches is listed after them.
pub(super) fn spawn<D, E, P>(
    sender: Sender<MonitorEvent>,
    enumerate: E,
    prepare: P,
    cadence: Cadence,
) -> HidController
where
    D: Device + Send + 'static,
    E: FnMut(&StopSignal) -> Result<Vec<Candidate<D>>, String> + Send + 'static,
    P: Fn(&DeviceModel, ArtworkCommand) -> Result<Vec<image_output::OutputReport>, String>
        + Send
        + Sync
        + 'static,
{
    let (artwork, artwork_commands) = channel();
    let (controls, control_commands) = channel();
    let stop = StopSignal::default();
    let shared = Arc::new(Shared::new(sender.clone()));
    let virtual_deck = VirtualSlot::default();
    let mut hub: Hub<Served<D>, _> = Hub {
        enumerate: virtual_deck.around(enumerate),
        sender,
        prepare: Arc::new(prepare),
        cadence,
        stop: stop.clone(),
        shared: shared.clone(),
        ended: Arc::default(),
        virtual_deck: virtual_deck.clone(),
        workers: Vec::new(),
        announced: Announced::Nothing,
        devices: PhantomData,
    };
    let thread = thread::Builder::new()
        .name("streamdeck-hid".into())
        .spawn(move || {
            let shared = hub.shared.clone();
            let stop = hub.stop.clone();
            thread::scope(|scope| {
                scope.spawn(|| route_artwork(&shared, &stop, artwork_commands));
                scope.spawn(|| route_controls(&shared, &stop, control_commands));
                hub.serve();
                hub.finish();
            });
        })
        .expect("failed to start HID reader thread");
    HidController {
        stop,
        hub: Some(thread),
        handle: HidHandle {
            artwork,
            controls,
            shared: Some(shared),
        },
        routes: Mutex::default(),
        virtual_deck,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_artwork::ArtworkTarget;

    fn clear(key: u8) -> ArtworkCommand {
        ArtworkCommand::Clear {
            target: ArtworkTarget::Keypad(key),
        }
    }

    #[test]
    fn held_artwork_is_bounded_by_the_number_of_targets_on_both_paths() {
        let (events, _received) = channel();
        let shared = Shared::new(events);
        for round in 0..100_000u32 {
            let key = 1 + (round % 8) as u8;
            // The addressed path and the one-session adapter path (no model yet).
            shared.send_artwork(Some("plus-xl"), clear(key)).unwrap();
            shared.send_artwork(None, clear(key)).unwrap();
        }
        let state = shared.lock();
        assert_eq!(state.pending[&Some("plus-xl")].len(), 8);
        assert_eq!(state.pending[&None].len(), 8);
        assert_eq!(state.snapshots["plus-xl"].len(), 8);
    }

    fn plus_on(path: &str) -> DeviceKey {
        DeviceKey {
            path: path.into(),
            serial: None,
            model: &crate::device_model::PLUS,
        }
    }

    #[test]
    fn artwork_sent_before_any_model_is_known_reaches_the_first_device_once() {
        let (events, _received) = channel();
        let shared = Shared::new(events);
        shared.send_artwork(None, clear(1)).unwrap();
        shared.send_artwork(None, clear(2)).unwrap();
        let attachment = shared.attach(&plus_on("p"));
        let drawn: Vec<_> = attachment
            .artwork
            .try_iter()
            .map(|command| command_target(&command))
            .collect();
        assert_eq!(
            drawn,
            [
                Some(ArtworkTarget::Keypad(1)),
                Some(ArtworkTarget::Keypad(2))
            ]
        );
    }

    struct Idle;

    impl Device for Idle {
        fn read(&self, _: &mut [u8]) -> Result<usize, String> {
            thread::park_timeout(Duration::from_millis(1));
            Ok(0)
        }
        fn write(&self, report: &[u8]) -> Result<usize, String> {
            Ok(report.len())
        }
        fn write_feature(&self, report: &[u8]) -> Result<usize, String> {
            Ok(report.len())
        }
    }

    /// What a consumer sends on seeing `Connected` must reach that device, so
    /// the announcement may not overtake the routing. The test holds the
    /// routing table while the device opens: nothing can be routed to it, so
    /// it must not be announced yet.
    #[test]
    fn a_device_is_announced_only_once_commands_can_reach_it() {
        let limit = Duration::from_secs(10);
        let (events, received) = channel();
        let (opening, opened) = channel();
        let (resume, resumed) = channel::<()>();
        let resumed = Arc::new(Mutex::new(resumed));
        let mut hid = spawn(
            events,
            move |_| {
                let (opening, resumed) = (opening.clone(), resumed.clone());
                Ok(vec![Candidate {
                    key: plus_on("p"),
                    open: Box::new(move || {
                        let _ = opening.send(());
                        let _ = resumed.lock().unwrap().recv_timeout(limit);
                        Ok(Idle)
                    }),
                }])
            },
            |_, _| Ok(Vec::new()),
            Cadence::default(),
        );
        let connected = |event: &MonitorEvent| matches!(event, MonitorEvent::Connection(state) if state.is_connected());
        opened.recv_timeout(limit).unwrap();
        let shared = hid.handle.shared.clone().unwrap();
        let routing = shared.lock();
        resume.send(()).unwrap();
        // An event that must not come has no signal to wait for.
        let deadline = Instant::now() + Duration::from_millis(500);
        let mut early = false;
        while let Ok(event) =
            received.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            early |= connected(&event);
        }
        // Released before asserting, so a failure does not poison the hub.
        drop(routing);
        assert!(!early, "announced before it can be reached");
        while !connected(&received.recv_timeout(limit).expect("the announcement")) {}
        hid.shutdown();
    }

    #[test]
    fn a_snapshot_clears_the_hold_and_newer_commands_replace_older_ones() {
        let mut held = vec![clear(1), clear(2)];
        hold(&mut held, clear(1));
        assert_eq!(held.len(), 2);
        hold(&mut held, ArtworkCommand::Replace(vec![clear(3)]));
        assert_eq!(held.len(), 1);
        hold(&mut held, clear(3));
        assert_eq!(held.len(), 2);
        let ArtworkCommand::Replace(inner) = &held[0] else {
            panic!("the snapshot stays first");
        };
        assert!(inner.is_empty(), "the newer command supersedes its entry");
    }
}
