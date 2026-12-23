//! A window that is closed is let go of. The tests open one window after another in one process,
//! and each kept window, with its whole widget tree, added to the last.
//!
//! This guards the window itself, its content, the deck of each session and the session
//! registry. It says nothing about a session's stores or its editor's widgets: closures inside
//! the editor still hold those, which the app, with one window until it quits, can live with.
use super::model_session_tests::{start, Harness};
use super::*;
use sdeck_plus::device_model::PLUS_XL;
use std::time::Instant;

/// Says whether something is still there.
type Alive = Box<dyn Fn() -> bool>;

fn widget(widget: &impl IsA<gtk::Widget>) -> Alive {
    let weak = widget.upcast_ref::<gtk::Widget>().downgrade();
    Box::new(move || weak.upgrade().is_some())
}

fn shared<T: 'static>(value: &Rc<T>) -> Alive {
    let weak = Rc::downgrade(value);
    Box::new(move || weak.upgrade().is_some())
}

/// The shown session's deck, by name.
fn deck(harness: &Harness) -> (String, Alive) {
    let preview = harness.session.runtime().preview().expect("the deck");
    (
        format!("the deck of the {}", harness.model().name),
        shared(&preview),
    )
}

#[test]
fn a_closed_window_its_content_and_its_sessions_are_let_go_of() {
    run_gtk_test(|| {
        let Some(harness) = start("released", |_| {}) else {
            return;
        };
        let content = harness.window.child().expect("the window's content");
        let mut parts = vec![
            ("the window".to_owned(), widget(&harness.window)),
            ("its content".to_owned(), widget(&content)),
            ("the session registry".to_owned(), shared(&harness.session)),
            deck(&harness),
        ];
        drop(content);
        // A session built later, as a device of another model connects, is let go of too.
        harness.show_model(&PLUS_XL);
        parts.push(deck(&harness));
        drop(harness);
        let closed = Instant::now();
        super::harness::wait_within("the closed window", Duration::from_secs(20), || {
            closed.elapsed() > Duration::from_secs(5) || parts.iter().all(|(_, alive)| !alive())
        });
        let kept: Vec<_> = parts
            .iter()
            .filter(|(_, alive)| alive())
            .map(|(part, _)| part)
            .collect();
        assert!(kept.is_empty(), "kept after the window closed: {kept:#?}");
    });
}
