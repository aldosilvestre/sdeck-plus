//! The step panel's scrollbars never cover a control (odd/tasks/plugin-sidebar-style.md S10,
//! now in the step panel): "la barra de scroll se superpone a los iconos y terminamos haciendo
//! click erroneos".
//!
//! The preview and the steps scroll in the panel's scroller (`step-scroll`), whose overlay
//! scrollbar is drawn over the right edge of what it scrolls, thin at rest and wider while the
//! pointer is on it (the `hovering` style class), so whatever sat at that edge would be under it
//! and a click there would land on the bar. The picker's list (`picker-scroll`) keeps its bar
//! beside its rows. The test measures both in a real window: a [`Survey`] holds each scroller's
//! viewport and scrollbar at rest and at its widest, and every interactive control and control
//! part (drag grips, chevrons) the panel shows, with what each one's bounds and picks (at its
//! centre and at its right edge) say.
use super::preview_model_tests::descendants_of;
use super::studio_sidebar_tests::{content, studio_window, visit_selections};
use super::*;
use gtk::graphene::Rect;
use sdeck_plus::device_model::{DeviceModel, PLUS, PLUS_XL};

/// The panel's scrollers that are drawn now, each with its name.
fn scrollers_of(window: &gtk::Widget) -> Vec<(&'static str, gtk::ScrolledWindow)> {
    [
        ("panel scroller", "step-scroll"),
        ("picker scroller", "picker-scroll"),
    ]
    .into_iter()
    .filter_map(|(name, class)| {
        descendants_of::<gtk::ScrolledWindow>(window)
            .into_iter()
            .find(|scroller| scroller.has_css_class(class) && scroller.is_mapped())
            .map(|scroller| (name, scroller))
    })
    .collect()
}
/// One interactive control, or one visible part of a control, of the library's list.
pub(super) struct Control {
    /// What it is: "action row", "action grip", "count capsule", "chevron", "plugin trash", ...
    pub kind: &'static str,
    pub name: String,
    pub widget: gtk::Widget,
    /// The control a click on this part belongs to: the part itself for a control, its button
    /// for a grip, a count or a chevron.
    pub owner: gtk::Widget,
    /// In the window's coordinates.
    pub bounds: Rect,
}

impl Control {
    pub(super) fn right(&self) -> f32 {
        self.bounds.x() + self.bounds.width()
    }

    fn describe(&self) -> String {
        format!("{} {:?} {}", self.kind, self.name, rect_text(&self.bounds))
    }
}

pub(super) fn rect_text(rect: &Rect) -> String {
    format!(
        "[x{:.0} y{:.0} {:.0}x{:.0}]",
        rect.x(),
        rect.y(),
        rect.width(),
        rect.height()
    )
}

/// What kind of control `widget` is, or `None` for anything that is not interactive or a part a
/// click can land on.
fn classify(widget: &gtk::Widget) -> Option<&'static str> {
    if let Some(image) = widget.downcast_ref::<gtk::Image>() {
        if widget.has_css_class("picker-grip") {
            return Some("action grip");
        }
        return image
            .icon_name()
            .is_some_and(|name| name.starts_with("pan-"))
            .then_some("chevron");
    }
    if widget.is::<gtk::ListBoxRow>() {
        return widget.has_css_class("picker-row").then_some("action row");
    }
    if widget.is::<gtk::Switch>() {
        Some("switch")
    } else if widget.is::<gtk::SearchEntry>() {
        Some("search entry")
    } else if widget.is::<gtk::CheckButton>() {
        Some("check box")
    } else if widget.is::<gtk::DropDown>() {
        Some("drop-down")
    } else if widget.is::<gtk::MenuButton>() {
        Some("menu button")
    } else if widget.is::<gtk::SpinButton>() {
        Some("number entry")
    } else if widget.is::<Entry>() {
        Some("entry")
    } else if widget.is::<TextView>() {
        Some("text view")
    } else if widget.is::<Button>() {
        // A menu button's or a drop-down's own toggle is that control.
        if widget
            .parent()
            .is_some_and(|parent| parent.is::<gtk::MenuButton>())
            || widget.ancestor(gtk::DropDown::static_type()).is_some()
        {
            return None;
        }
        Some(if widget.has_css_class("step-header") {
            "step header"
        } else if widget.has_css_class("event-segment") {
            "event segment"
        } else if widget.has_css_class("picker-chip") {
            // The chips scroll sideways on purpose.
            return None;
        } else {
            "button"
        })
    } else {
        None
    }
}

/// The widget a click on `widget` is for: its nearest button, switch or entry, else itself.
fn owner_of(widget: &gtk::Widget) -> gtk::Widget {
    std::iter::successors(Some(widget.clone()), |current| current.parent())
        .find(|current| {
            current.is::<Button>()
                || current.is::<gtk::MenuButton>()
                || current.is::<gtk::Switch>()
                || current.is::<gtk::SearchEntry>()
                || current.is::<gtk::CheckButton>()
                || current.is::<gtk::DropDown>()
                || current.is::<Entry>()
                || current.is::<gtk::SpinButton>()
                || current.is::<TextView>()
                || current.is::<gtk::Scale>()
        })
        .unwrap_or_else(|| widget.clone())
}

fn name_of(widget: &gtk::Widget) -> String {
    if let Some(tip) = widget.tooltip_text() {
        if let Some(line) = tip.lines().next() {
            return line.to_owned();
        }
    }
    let owner = owner_of(widget);
    if let Some(label) = descendants_of::<Label>(&owner).first() {
        return label.text().to_string();
    }
    if let Some(image) = widget.downcast_ref::<gtk::Image>() {
        if let Some(icon) = image.icon_name() {
            return icon.to_string();
        }
    }
    widget.type_().name().to_owned()
}

/// Every control and control part under `root` that `classify` recognises and is drawn now,
/// with its bounds in `window`.
fn controls_in(
    window: &gtk::Widget,
    root: &gtk::Widget,
    classify: fn(&gtk::Widget) -> Option<&'static str>,
) -> Vec<Control> {
    descendants_of::<gtk::Widget>(root)
        .into_iter()
        .filter(|widget| widget.is_mapped() && widget.is_child_visible())
        .filter_map(|widget| {
            let kind = classify(&widget)?;
            let bounds = widget.compute_bounds(window)?;
            (bounds.width() > 0.0 && bounds.height() > 0.0).then(|| Control {
                kind,
                name: name_of(&widget),
                owner: owner_of(&widget),
                widget,
                bounds,
            })
        })
        .collect()
}

/// One scroller of the library at one moment.
pub(super) struct Strip {
    pub name: &'static str,
    pub scroller: gtk::ScrolledWindow,
    pub viewport: Rect,
    /// The scrollbar's strip at rest and at its widest (pointer on it), in the window's
    /// coordinates: the right edge of the viewport, the full height of the viewport.
    pub widest: Rect,
}

impl Strip {
    /// Where `scroller`'s scrollbar strip lies in its current state: the scrollbar's own bounds
    /// while GTK shows it, else the width it would measure, at the viewport's right edge.
    fn lie(window: &gtk::Widget, scroller: &gtk::ScrolledWindow) -> Rect {
        let bar = scroller.vscrollbar();
        let viewport = scroller.compute_bounds(window).expect("viewport bounds");
        let measured = bar.measure(gtk::Orientation::Horizontal, -1).0 as f32;
        let width = if bar.is_child_visible() {
            bar.compute_bounds(window)
                .map_or(measured, |bounds| bounds.width())
        } else {
            measured
        };
        Rect::new(
            viewport.x() + viewport.width() - width,
            viewport.y(),
            width,
            viewport.height(),
        )
    }

    /// `scroller` as it is at rest; the widest strip is that of the next frame, with the
    /// scrollbar's `hovering` class on (see [`Strip::widen`]).
    fn at_rest(window: &gtk::Widget, name: &'static str, scroller: &gtk::ScrolledWindow) -> Self {
        Self {
            name,
            scroller: scroller.clone(),
            viewport: scroller.compute_bounds(window).expect("viewport bounds"),
            widest: Self::lie(window, scroller),
        }
    }

    /// Reads the widest strip, once the scrollbar has the `hovering` class and has been laid out.
    fn widen(&mut self, window: &gtk::Widget) {
        self.widest = Self::lie(window, &self.scroller);
    }
}

/// The panel's scrollbars and what it holds, at one moment.
pub(super) struct Survey {
    pub strips: Vec<Strip>,
    pub controls: Vec<Control>,
}

impl Survey {
    /// The scrollers' strips (at rest, then at their widest: the scrollbars get the style class
    /// `hovering` for as long as the survey lives) and the controls under `root`.
    fn of(
        window: &gtk::Widget,
        scrollers: Vec<(&'static str, gtk::ScrolledWindow)>,
        root: &gtk::Widget,
        classify: fn(&gtk::Widget) -> Option<&'static str>,
    ) -> Self {
        let mut strips: Vec<Strip> = scrollers
            .iter()
            .map(|(name, scroller)| Strip::at_rest(window, name, scroller))
            .collect();
        for strip in &strips {
            strip.scroller.vscrollbar().add_css_class("hovering");
        }
        wait_for_frame(window);
        for strip in &mut strips {
            strip.widen(window);
        }
        Self {
            strips,
            controls: controls_in(window, root, classify),
        }
    }

    /// The step panel: its scrollers and every control in it.
    fn panel(window: &gtk::Widget) -> Self {
        let panel: gtk::Widget = descendants_of::<gtk::Widget>(window)
            .into_iter()
            .find(|widget| widget.has_css_class("studio-panel"))
            .expect("the step panel");
        Self::of(window, scrollers_of(window), &panel, classify)
    }

    /// How many pixels of `control`'s width lie in the columns `strip` covers. Where the control
    /// is vertically does not matter: the scrollbar slides along the whole viewport as the list
    /// scrolls, so a control that reaches into its columns is under it at some scroll position.
    fn under(control: &Control, strip: &Rect) -> f32 {
        let left = control.bounds.x().max(strip.x());
        let right = control.right().min(strip.x() + strip.width());
        (right - left).max(0.0)
    }

    /// Whether `strip`'s scrollbar is drawn over `control`: only over what its scroller holds
    /// (the picker's list sits inside the panel's scroller).
    fn scrolls(strip: &Strip, control: &Control) -> bool {
        control.widget.is_ancestor(&strip.scroller)
    }

    /// The controls whose bounds reach into a scrollbar at its widest, with the scroller's name
    /// and how far.
    pub(super) fn covered(&self) -> Vec<(&Control, &'static str, f32)> {
        let mut covered = Vec::new();
        for control in &self.controls {
            for strip in self
                .strips
                .iter()
                .filter(|strip| Self::scrolls(strip, control))
            {
                let px = Self::under(control, &strip.widest);
                if px > 0.01 {
                    covered.push((control, strip.name, px));
                }
            }
        }
        covered
    }

    /// The controls that no scrollbar covers but that end less than `clearance` px before the
    /// widest one, with the scroller's name and the gap.
    pub(super) fn crowded(&self, clearance: f32) -> Vec<(&Control, &'static str, f32)> {
        let mut crowded = Vec::new();
        for control in &self.controls {
            for strip in self
                .strips
                .iter()
                .filter(|strip| Self::scrolls(strip, control))
            {
                let gap = strip.widest.x() - control.right();
                if gap >= 0.0 && gap < clearance {
                    crowded.push((control, strip.name, gap));
                }
            }
        }
        crowded
    }

    /// Where `control` is now, if a click can reach it: it is still drawn and its centre is in the
    /// visible part of the scroller it sits in. The bounds are taken again because a layout can
    /// have moved the control since the survey (an audio device list that arrives later, say).
    fn reachable(&self, window: &gtk::Widget, control: &Control) -> Option<Rect> {
        if !control.widget.is_mapped() || !control.widget.is_child_visible() {
            return None;
        }
        let bounds = control.widget.compute_bounds(window)?;
        let (x, y) = (
            f64::from(bounds.x() + bounds.width() / 2.0),
            f64::from(bounds.y() + bounds.height() / 2.0),
        );
        // Every scroller the control is in decides what shows of it: the picker's list is
        // inside the panel's scroller.
        let visible = self
            .strips
            .iter()
            .filter(|strip| control.widget.is_ancestor(&strip.scroller))
            .all(|strip| {
                y > f64::from(strip.viewport.y()) + 1.0
                    && y < f64::from(strip.viewport.y() + strip.viewport.height()) - 1.0
                    && x > f64::from(strip.viewport.x())
                    && x < f64::from(strip.viewport.x() + strip.viewport.width())
            });
        visible.then_some(bounds)
    }

    /// The reachable controls where a pick in `window`, the scrollbars at their widest, is
    /// not the control (or one of its parts) but something else, the scrollbar first of all, as
    /// `(control, where, what)`, the first such place of each control. A control is picked at its
    /// centre and along its right end (every 2px, 1 to 25px inside its right edge), where a
    /// scrollbar that covers the control's end takes the click.
    pub(super) fn mispicked(&self, window: &gtk::Widget) -> Vec<(&Control, String, String)> {
        let bars: Vec<gtk::Widget> = self
            .strips
            .iter()
            .map(|strip| strip.scroller.vscrollbar())
            .collect();
        let mut wrong = Vec::new();
        for control in &self.controls {
            let Some(bounds) = self.reachable(window, control) else {
                continue;
            };
            let right_edge = f64::from(bounds.x() + bounds.width());
            let y = f64::from(bounds.y() + bounds.height() / 2.0);
            let left = f64::from(bounds.x());
            let places = std::iter::once((
                "centre".to_owned(),
                f64::from(bounds.x() + bounds.width() / 2.0),
            ))
            .chain(
                (0..13)
                    .map(|step| 1.0 + 2.0 * f64::from(step))
                    .map(|inset| (format!("right edge, {inset:.0}px in"), right_edge - inset))
                    .filter(|(_, x)| *x > left),
            );
            for (place, x) in places {
                let picked = window.pick(x, y, gtk::PickFlags::INSENSITIVE);
                let right = picked.as_ref().is_some_and(|picked| {
                    picked == &control.owner
                        || picked.is_ancestor(&control.owner)
                        || picked == &control.widget
                        || picked.is_ancestor(&control.widget)
                });
                if !right {
                    let what = match &picked {
                        Some(picked)
                            if bars
                                .iter()
                                .any(|bar| picked == bar || picked.is_ancestor(bar)) =>
                        {
                            "the scrollbar".to_owned()
                        }
                        Some(picked) => format!(
                            "{} {:?} {}",
                            picked.type_().name(),
                            picked.css_classes(),
                            picked.compute_bounds(window).map_or_else(
                                || "[unplaced]".to_owned(),
                                |bounds| rect_text(&bounds)
                            )
                        ),
                        None => "nothing".to_owned(),
                    };
                    wrong.push((control, place, what));
                    break;
                }
            }
        }
        wrong
    }

    /// Every way a scrollbar covers or steals from a control now: bounds that reach into its
    /// widest strip or end less than `clearance` px before it, and picks that give a click to
    /// something else.
    pub(super) fn problems(&self, window: &gtk::Widget, what: &str, clearance: f32) -> Vec<String> {
        let mut problems: Vec<String> = self
            .covered()
            .into_iter()
            .map(|(control, name, px)| {
                format!(
                    "{what}: the {name}'s scrollbar covers {} by {px:.0}px",
                    control.describe()
                )
            })
            .collect();
        problems.extend(
            self.crowded(clearance)
                .into_iter()
                .map(|(control, name, gap)| {
                    format!(
                "{what}: {} ends {gap:.0}px before the {name}'s scrollbar, {clearance:.0}px wanted",
                control.describe()
            )
                }),
        );
        problems.extend(
            self.mispicked(window)
                .into_iter()
                .map(|(control, place, picked)| {
                    format!(
                        "{what}: a click at the {place} of {} lands on {picked}",
                        control.describe()
                    )
                }),
        );
        problems
    }
}

impl Drop for Survey {
    fn drop(&mut self) {
        for strip in &self.strips {
            strip.scroller.vscrollbar().remove_css_class("hovering");
        }
    }
}

/// Fails with how many problems there are and the first of them.
fn assert_none(problems: &[String]) {
    let shown = problems.len().min(30);
    assert!(
        problems.is_empty(),
        "{} problems, the first {shown}: {:#?}",
        problems.len(),
        &problems[..shown]
    );
}

/// The models the panel is surveyed for.
const SURVEYED: [&DeviceModel; 2] = [&PLUS, &PLUS_XL];

/// For the + and the + XL, at the default window and at the smallest one the app allows, in
/// every selection and step the panel shows (each control, each action and More actions choice,
/// the picker, a multi action with long steps, live information, button text, a plugin's form),
/// scrolled to the top, the middle and the bottom: no control of the panel reaches into the
/// scrollbar at its widest, and a click at the centre and at the right edge of each reaches that
/// control.
#[test]
fn nothing_in_the_step_panel_sits_under_its_scrollbar() {
    run_gtk_test(|| {
        let mut problems = Vec::new();
        let mut seen: Vec<&'static str> = Vec::new();
        let mut states = 0;
        for model in SURVEYED {
            for size in [Some((DEFAULT_WIDTH, DEFAULT_HEIGHT)), None] {
                let Some(f) = studio_window(model, size) else {
                    return;
                };
                let window = content(&f);
                let size_name = match size {
                    Some(_) => "default window".to_owned(),
                    None => format!("smallest window ({}x{})", window.width(), window.height()),
                };
                visit_selections(&f, |state| {
                    let scroller = scrollers_of(&window)
                        .into_iter()
                        .find(|(name, _)| *name == "panel scroller")
                        .map(|(_, scroller)| scroller);
                    for fraction in [0.0, 0.5, 1.0] {
                        if let Some(scroller) = &scroller {
                            let adjustment = scroller.vadjustment();
                            let reach = (adjustment.upper() - adjustment.page_size()).max(0.0);
                            adjustment.set_value(reach * fraction);
                            wait_for_frame(&window);
                        }
                        let survey = Survey::panel(&window);
                        states += 1;
                        for control in &survey.controls {
                            if !seen.contains(&control.kind) {
                                seen.push(control.kind);
                            }
                        }
                        problems.extend(survey.problems(
                            &window,
                            &format!("{} {size_name}, {state}, {fraction}", model.id),
                            0.0,
                        ));
                    }
                });
            }
        }
        assert!(states >= 300, "the survey visited {states} states");
        // The survey is not empty: every kind of control the panel has was seen.
        for kind in [
            "step header",
            "event segment",
            "action row",
            "action grip",
            "chevron",
            "search entry",
            "check box",
            "entry",
            "text view",
            "button",
        ] {
            assert!(seen.contains(&kind), "no {kind} was surveyed: {seen:?}");
        }
        assert_none(&problems);
    });
}
