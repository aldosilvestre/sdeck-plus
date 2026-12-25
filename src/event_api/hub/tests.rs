use super::*;
use crate::{device_model::PLUS, local_artwork::ArtworkTarget};
use std::sync::mpsc::{sync_channel, SyncSender};

const LIMIT: Duration = Duration::from_secs(10);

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
    while let Ok(event) = received.recv_timeout(deadline.saturating_duration_since(Instant::now()))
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

// The routers: the two adapter threads of the hub and the two threads behind
// each pair of model senders.

type Router<T> = fn(
    Arc<Shared>,
    StopSignal,
    &'static DeviceModel,
    Receiver<T>,
) -> std::io::Result<thread::JoinHandle<()>>;

/// Hub state with one + attached by hand: what is routed to it arrives on the
/// attachment.
fn shared_with_a_plus() -> (Arc<Shared>, Attachment) {
    let shared = Arc::new(Shared::new(channel().0));
    let attachment = shared.attach(&plus_on("p"));
    (shared, attachment)
}

fn targets(commands: &[ArtworkCommand]) -> Vec<Option<ArtworkTarget>> {
    commands.iter().map(command_target).collect()
}

fn keys(keys: impl IntoIterator<Item = u8>) -> Vec<Option<ArtworkTarget>> {
    keys.into_iter()
        .map(|key| Some(ArtworkTarget::Keypad(key)))
        .collect()
}

fn levels(levels: impl IntoIterator<Item = u8>) -> Vec<DeviceAction> {
    levels.into_iter().map(DeviceAction::Brightness).collect()
}

/// A plain join would hang the test on a router that never ends.
fn join_within(router: thread::JoinHandle<()>) {
    let (done, ended) = channel();
    thread::spawn(move || {
        let _ = done.send(router.join());
    });
    ended
        .recv_timeout(LIMIT)
        .expect("the router ends")
        .expect("the router does not panic");
}

/// Offer `command` to a router over a rendezvous channel: true once it takes
/// it, false once it has dropped its receiver.
fn hand_over<T: Send + 'static>(sender: &SyncSender<T>, command: T) -> bool {
    let sender = sender.clone();
    let (done, answer) = channel();
    thread::spawn(move || {
        let _ = done.send(sender.send(command).is_ok());
    });
    answer
        .recv_timeout(LIMIT)
        .expect("the router takes the command or ends")
}

#[test]
fn model_routers_run_on_threads_named_after_their_model() {
    let (shared, _attachment) = shared_with_a_plus();
    let stop = StopSignal::default();
    let art = route_artwork_to(shared.clone(), stop.clone(), &PLUS, channel().1).unwrap();
    let ctl = route_controls_to(shared, stop, &PLUS, channel().1).unwrap();
    assert_eq!(art.thread().name(), Some("hid-art-plus"));
    assert_eq!(ctl.thread().name(), Some("hid-ctl-plus"));
    join_within(art);
    join_within(ctl);
}

#[test]
fn model_routers_deliver_all_that_was_sent_in_order_before_the_senders_were_dropped() {
    let (shared, attachment) = shared_with_a_plus();
    let stop = StopSignal::default();
    let (artwork, artwork_commands) = channel();
    let (controls, control_commands) = channel();
    for n in 1..=8 {
        artwork.send(clear(n)).unwrap();
        controls.send(DeviceAction::Brightness(n)).unwrap();
    }
    drop((artwork, controls));
    let art = route_artwork_to(shared.clone(), stop.clone(), &PLUS, artwork_commands).unwrap();
    let ctl = route_controls_to(shared, stop, &PLUS, control_commands).unwrap();
    // Stop is never requested: the dropped senders alone end both.
    join_within(art);
    join_within(ctl);
    let drawn: Vec<_> = attachment.artwork.try_iter().collect();
    assert_eq!(targets(&drawn), keys(1..=8));
    let applied: Vec<_> = attachment.controls.try_iter().collect();
    assert_eq!(applied, levels(1..=8));
}

/// Stop is requested while the router holds `first`, its sender still alive:
/// nothing more is taken and the router ends.
fn stop_while_holding<T: Send + 'static>(
    shared: &Arc<Shared>,
    router: Router<T>,
    first: T,
    second: T,
) {
    let stop = StopSignal::default();
    let (sender, commands) = sync_channel(0);
    let thread = router(shared.clone(), stop.clone(), &PLUS, commands).unwrap();
    // While the test holds the hub state the router cannot deliver.
    let held = shared.lock();
    let taken = hand_over(&sender, first);
    stop.request();
    drop(held);
    assert!(taken);
    assert!(!hand_over(&sender, second), "taken after stop");
    join_within(thread);
}

#[test]
fn model_routers_deliver_what_they_hold_at_stop_and_take_nothing_more() {
    let (shared, attachment) = shared_with_a_plus();
    stop_while_holding(&shared, route_artwork_to, clear(1), clear(2));
    let (first, second) = (DeviceAction::Brightness(1), DeviceAction::Brightness(2));
    stop_while_holding(&shared, route_controls_to, first, second);
    let drawn: Vec<_> = attachment.artwork.try_iter().collect();
    assert_eq!(targets(&drawn), keys([1]));
    let applied: Vec<_> = attachment.controls.try_iter().collect();
    assert_eq!(applied, levels([1]));
}

#[test]
fn model_routers_leave_what_is_queued_once_stop_is_requested() {
    let (shared, attachment) = shared_with_a_plus();
    let stop = StopSignal::default();
    stop.request();
    let (artwork, artwork_commands) = channel();
    let (controls, control_commands) = channel();
    artwork.send(clear(1)).unwrap();
    controls.send(DeviceAction::Wake).unwrap();
    let art = route_artwork_to(shared.clone(), stop.clone(), &PLUS, artwork_commands).unwrap();
    let ctl = route_controls_to(shared, stop, &PLUS, control_commands).unwrap();
    join_within(art);
    join_within(ctl);
    assert!(
        attachment.artwork.try_recv().is_err(),
        "delivered after stop"
    );
    assert!(
        attachment.controls.try_recv().is_err(),
        "delivered after stop"
    );
    assert!(artwork.send(clear(2)).is_err());
    assert!(controls.send(DeviceAction::Wake).is_err());
}

#[test]
fn model_routers_end_when_the_hub_refuses_a_command() {
    let (shared, _attachment) = shared_with_a_plus();
    shared.close();
    let stop = StopSignal::default();
    let (artwork, artwork_commands) = channel();
    let (controls, control_commands) = channel();
    artwork.send(clear(1)).unwrap();
    controls.send(DeviceAction::Wake).unwrap();
    // Stop is not requested and the senders stay alive: the refusal ends both.
    let art = route_artwork_to(shared.clone(), stop.clone(), &PLUS, artwork_commands).unwrap();
    let ctl = route_controls_to(shared, stop, &PLUS, control_commands).unwrap();
    join_within(art);
    join_within(ctl);
}

/// The real hub with a + attached by hand beside whatever `enumerate` lists.
fn hub_with_a_plus(
    enumerate: impl FnMut(&StopSignal) -> Result<Vec<Candidate<Idle>>, String> + Send + 'static,
) -> (HidController, Attachment, Receiver<MonitorEvent>) {
    let (events, received) = channel();
    let hid = spawn(events, enumerate, |_, _| Ok(Vec::new()), Cadence::default());
    let attachment = hid.handle.shared.as_ref().unwrap().attach(&plus_on("p"));
    (hid, attachment, received)
}

#[test]
fn adapter_routers_deliver_in_send_order() {
    let (mut hid, attachment, _events) = hub_with_a_plus(|_| Ok(Vec::new()));
    let (artwork, controls) = (hid.artwork_sender(), hid.control_sender());
    for n in 1..=8 {
        artwork.send(clear(n)).unwrap();
        controls.send(DeviceAction::Brightness(n)).unwrap();
    }
    let drawn: Vec<_> = (1..=8)
        .map(|_| attachment.artwork.recv_timeout(LIMIT).expect("artwork"))
        .collect();
    let applied: Vec<_> = (1..=8)
        .map(|_| attachment.controls.recv_timeout(LIMIT).expect("a control"))
        .collect();
    hid.shutdown();
    assert_eq!(targets(&drawn), keys(1..=8));
    assert_eq!(applied, levels(1..=8));
}

#[test]
fn adapter_routers_deliver_no_more_than_they_hold_at_stop() {
    let (entered, listing) = channel();
    let (release, released) = channel::<()>();
    let (mut hid, attachment, _events) = hub_with_a_plus(move |_| {
        let _ = entered.send(());
        let _ = released.recv_timeout(LIMIT);
        Ok(Vec::new())
    });
    // The hub thread stays in this listing, so it cannot close the state
    // before the routers have reacted to stop.
    listing.recv_timeout(LIMIT).unwrap();
    let (artwork, controls) = (hid.artwork_sender(), hid.control_sender());
    let shared = hid.handle.shared.clone().unwrap();
    let held = shared.lock();
    for n in 1..=3 {
        artwork.send(clear(n)).unwrap();
        controls.send(DeviceAction::Brightness(n)).unwrap();
    }
    hid.request_stop();
    drop(held);
    // A router's senders are refused once it has ended, though they are alive.
    let deadline = Instant::now() + LIMIT;
    while artwork.send(clear(8)).is_ok() || controls.send(DeviceAction::Wake).is_ok() {
        assert!(Instant::now() < deadline, "an adapter router did not stop");
        thread::yield_now();
    }
    release.send(()).unwrap();
    hid.shutdown();
    let drawn: Vec<_> = attachment.artwork.try_iter().collect();
    assert!(
        keys([1]).starts_with(&targets(&drawn)),
        "{:?}",
        targets(&drawn)
    );
    let applied: Vec<_> = attachment.controls.try_iter().collect();
    assert!(levels([1]).starts_with(&applied), "{applied:?}");
}
