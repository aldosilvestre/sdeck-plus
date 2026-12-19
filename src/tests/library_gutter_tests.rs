//! The Action library's scrollbars never cover a control (odd/tasks/plugin-sidebar-style.md S10):
//! "la barra de scroll se superpone a los iconos y terminamos haciendo click erroneos".
//!
//! The library scrolls vertically inside two scrollers with overlay scrollbars: the list of the
//! Actions tab (`catalog-scroll`) and, around the three tabs, the tabs' own (`library-scroll`,
//! which scrolls when a tab is taller than the panel). A scrollbar is drawn over the right edge
//! of what it scrolls, thin at rest and wider while the pointer is on it (the `hovering` style
//! class), so whatever sits at the right edge of the list is under it and a click there lands on
//! the bar. The library therefore keeps a gutter (`LIBRARY_GUTTER`) at the right of its content,
//! as wide as a scrollbar at its widest plus a margin.
//!
//! The helpers here measure that in a real window and are shared with the plugin section
//! captures: a [`Survey`] holds each scroller's viewport and scrollbar at rest and at its widest,
//! and every interactive control and control part (drag grips, count capsules, chevrons) the
//! library shows, with what each one's bounds and picks (at its centre and at its right edge)
//! say. The Inspector's scroller (`settings-scroll`) is surveyed the same way.
use super::model_session_tests::{remember, start, Harness};
use super::preview_model_tests::descendants_of;
use super::studio_sidebar_tests::{content, studio_window, visit_selections};
use super::*;
use gtk::graphene::Rect;
use sdeck_plus::device_model::{DeviceModel, PLUS, PLUS_XL};

/// The library's scrollers that are drawn now: the tabs' (around the Actions, Dials and Binding
/// tabs) and the Actions list's, each with its name.
pub(super) fn scrollers_of(window: &gtk::Widget) -> Vec<(&'static str, gtk::ScrolledWindow)> {
    [
        ("tab scroller", "library-scroll"),
        ("list scroller", "catalog-scroll"),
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

/// The scroller around the tabs, drawn or not.
pub(super) fn tab_scroller_of(window: &gtk::Widget) -> gtk::ScrolledWindow {
    descendants_of::<gtk::ScrolledWindow>(window)
        .into_iter()
        .find(|scroller| scroller.has_css_class("library-scroll"))
        .expect("the library's tab scroller")
}

/// The stack of the library's tabs, inside the tab scroller.
pub(super) fn tabs_of(window: &gtk::Widget) -> gtk::Stack {
    tab_scroller_of(window)
        .child()
        .and_downcast::<gtk::Viewport>()
        .and_then(|view| view.child())
        .and_downcast::<gtk::Stack>()
        .expect("the library tabs")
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
        if widget.has_css_class("catalog-grip") {
            return Some("action grip");
        }
        return image
            .icon_name()
            .is_some_and(|name| name.starts_with("pan-"))
            .then_some("chevron");
    }
    if widget.is::<Label>() {
        return widget
            .has_css_class("catalog-count")
            .then_some("count capsule");
    }
    if widget.is::<gtk::Switch>() {
        return Some("plugin switch");
    }
    if widget.is::<gtk::SearchEntry>() {
        return Some("search entry");
    }
    if widget.is::<gtk::CheckButton>() {
        return Some("check box");
    }
    if widget.is::<gtk::DropDown>() {
        return Some("drop-down");
    }
    let tip = widget.tooltip_text().unwrap_or_default();
    let first_line = tip.lines().next().unwrap_or_default();
    if widget.is::<gtk::MenuButton>() {
        return Some(if first_line == "Details" {
            "Details"
        } else if widget.has_css_class("plugin-binding-name") {
            "binding name"
        } else if widget.has_css_class("plugin-skipped") {
            "skipped-folders info"
        } else if widget.has_css_class("plugin-warning") {
            "warning mark"
        } else {
            "menu button"
        });
    }
    if widget.is::<Button>() {
        // A menu button's or a drop-down's own toggle is that control.
        if widget
            .parent()
            .is_some_and(|parent| parent.is::<gtk::MenuButton>())
            || widget.ancestor(gtk::DropDown::static_type()).is_some()
        {
            return None;
        }
        return Some(if widget.has_css_class("catalog-category") {
            "category header"
        } else if widget.has_css_class("catalog-action") {
            "action row"
        } else if widget.has_css_class("destructive-action") {
            "plugin trash"
        } else if widget.has_css_class("plugin-apply") {
            "binding Apply"
        } else {
            "button"
        });
    }
    None
}

/// What kind of control `widget` is in the Inspector, where every form control counts, or
/// `None` for anything that is not one.
fn classify_any(widget: &gtk::Widget) -> Option<&'static str> {
    if let Some(kind) = classify(widget) {
        return Some(kind);
    }
    if widget.is::<gtk::SpinButton>() {
        Some("number entry")
    } else if widget.is::<Entry>() {
        Some("entry")
    } else if widget.is::<TextView>() {
        Some("text view")
    } else if widget.is::<gtk::Scale>() {
        Some("scale")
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
    pub idle: Rect,
    pub widest: Rect,
    /// Whether GTK shows the scrollbar now (the content is taller than the viewport).
    pub shown: bool,
    /// The scrollbar's CSS classes at rest.
    pub classes: String,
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
        let bar = scroller.vscrollbar();
        let classes = bar
            .css_classes()
            .iter()
            .map(|class| class.to_string())
            .collect::<Vec<_>>()
            .join(" ");
        let idle = Self::lie(window, scroller);
        Self {
            name,
            scroller: scroller.clone(),
            viewport: scroller.compute_bounds(window).expect("viewport bounds"),
            idle,
            widest: idle,
            shown: bar.is_child_visible() && bar.is_mapped(),
            classes,
        }
    }

    /// Reads the widest strip, once the scrollbar has the `hovering` class and has been laid out.
    fn widen(&mut self, window: &gtk::Widget) {
        self.widest = Self::lie(window, &self.scroller);
    }

    fn describe(&self) -> String {
        format!(
            "{}: viewport {}, scrollbar classes [{}], shown {}, strip at rest {} ({:.0}px wide), at its widest (class hovering) {} ({:.0}px wide)",
            self.name,
            rect_text(&self.viewport),
            self.classes,
            self.shown,
            rect_text(&self.idle),
            self.idle.width(),
            rect_text(&self.widest),
            self.widest.width(),
        )
    }
}

/// The library's scrollbars and what its tabs hold, at one moment.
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

    /// The Action library: its scrollers and every control of its tabs.
    pub(super) fn take(window: &gtk::Widget) -> Self {
        let tabs: gtk::Widget = tabs_of(window).upcast();
        Self::of(window, scrollers_of(window), &tabs, classify)
    }

    /// The Inspector: its form scroller and every form control.
    pub(super) fn inspector(window: &gtk::Widget) -> Self {
        let scroller = descendants_of::<gtk::ScrolledWindow>(window)
            .into_iter()
            .find(|scroller| scroller.has_css_class("settings-scroll"))
            .expect("the Inspector's scroller");
        let form: gtk::Widget = scroller
            .child()
            .and_downcast::<gtk::Viewport>()
            .and_then(|view| view.child())
            .expect("the Inspector's form");
        Self::of(
            window,
            vec![("form scroller", scroller)],
            &form,
            classify_any,
        )
    }

    /// How many pixels of `control`'s width lie in the columns `strip` covers. Where the control
    /// is vertically does not matter: the scrollbar slides along the whole viewport as the list
    /// scrolls, so a control that reaches into its columns is under it at some scroll position.
    fn under(control: &Control, strip: &Rect) -> f32 {
        let left = control.bounds.x().max(strip.x());
        let right = control.right().min(strip.x() + strip.width());
        (right - left).max(0.0)
    }

    /// The controls whose bounds reach into a scrollbar at its widest, with the scroller's name
    /// and how far.
    pub(super) fn covered(&self) -> Vec<(&Control, &'static str, f32)> {
        let mut covered = Vec::new();
        for control in &self.controls {
            for strip in &self.strips {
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
            for strip in &self.strips {
                let gap = strip.widest.x() - control.right();
                if gap >= 0.0 && gap < clearance {
                    crowded.push((control, strip.name, gap));
                }
            }
        }
        crowded
    }

    /// What the widest scrollbars cover, one line per kind of control and scroller: how many
    /// controls and the most pixels of one.
    pub(super) fn covered_summary(&self) -> Vec<String> {
        let mut groups: Vec<(&'static str, &'static str, usize, f32)> = Vec::new();
        for (control, name, px) in self.covered() {
            match groups
                .iter_mut()
                .find(|(kind, scroller, ..)| *kind == control.kind && *scroller == name)
            {
                Some((_, _, count, most)) => {
                    *count += 1;
                    *most = most.max(px);
                }
                None => groups.push((control.kind, name, 1, px)),
            }
        }
        groups
            .into_iter()
            .map(|(kind, name, count, most)| {
                format!(
                    "   COVERED by the {name}'s scrollbar at its widest: {count} x {kind}, by up to {most:.0}px"
                )
            })
            .collect()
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
        // The innermost scroller the control is in decides what shows of it.
        let strip = self
            .strips
            .iter()
            .rfind(|strip| control.widget.is_ancestor(&strip.scroller));
        let visible = strip.is_none_or(|strip| {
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

    /// What [`Self::mispicked`] finds, one line per kind of control: how many, the first place
    /// of the first one that a pick gives away, and to whom.
    pub(super) fn mispicked_summary(&self, window: &gtk::Widget) -> Vec<String> {
        let mut groups: Vec<(&'static str, usize, String)> = Vec::new();
        for (control, place, picked) in self.mispicked(window) {
            match groups.iter_mut().find(|(kind, ..)| *kind == control.kind) {
                Some((_, count, _)) => *count += 1,
                None => groups.push((
                    control.kind,
                    1,
                    format!(
                        "e.g. at the {place} of {}, a click lands on {picked}",
                        control.describe()
                    ),
                )),
            }
        }
        groups
            .into_iter()
            .map(|(kind, count, example)| {
                format!("   MISPICKED: {count} x {kind} lose a click to something else, {example}")
            })
            .collect()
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

    /// One line per kind of control: how many, and how the rightmost one sits against the
    /// nearest scrollbar strip at rest and at its widest (a negative gap is a cover, in px).
    pub(super) fn gaps(&self) -> Vec<String> {
        let (Some(idle), Some(widest)) = (
            self.strips
                .iter()
                .map(|strip| strip.idle.x())
                .reduce(f32::min),
            self.strips
                .iter()
                .map(|strip| strip.widest.x())
                .reduce(f32::min),
        ) else {
            return Vec::new();
        };
        let mut kinds: Vec<&'static str> = Vec::new();
        for control in &self.controls {
            if !kinds.contains(&control.kind) {
                kinds.push(control.kind);
            }
        }
        kinds
            .into_iter()
            .map(|kind| {
                let of_kind = || self.controls.iter().filter(|control| control.kind == kind);
                let rightmost = of_kind()
                    .max_by(|a, b| a.right().total_cmp(&b.right()))
                    .expect("one of the kind");
                format!(
                    "{kind} x{}: rightmost ends at x{:.0} ({:?}), {:+.0}px from the scrollbar at rest (x{idle:.0}), {:+.0}px from it at its widest (x{widest:.0})",
                    of_kind().count(),
                    rightmost.right(),
                    rightmost.name,
                    idle - rightmost.right(),
                    widest - rightmost.right(),
                )
            })
            .collect()
    }
}

impl Drop for Survey {
    fn drop(&mut self) {
        for strip in &self.strips {
            strip.scroller.vscrollbar().remove_css_class("hovering");
        }
    }
}

/// Waits until the library's scrollers have stopped moving by themselves (opening an item scrolls
/// it into view a few frames later).
pub(super) fn settle(window: &gtk::Widget) {
    let adjustments: Vec<gtk::Adjustment> = scrollers_of(window)
        .iter()
        .map(|(_, scroller)| scroller.vadjustment())
        .collect();
    let value = || adjustments.iter().map(|a| a.value()).collect::<Vec<_>>();
    let (mut steady, mut last) = (0, value());
    for _ in 0..40 {
        wait_for_frame(window);
        let now = value();
        let still = now
            .iter()
            .zip(&last)
            .all(|(now, last)| (now - last).abs() < 0.01);
        steady = if still { steady + 1 } else { 0 };
        last = now;
        if steady >= 4 {
            break;
        }
    }
}

/// Opens every category and plugin item of the Actions list that is closed (each through its
/// header, as a click does) and returns the headers it clicked, so a caller can close them again.
pub(super) fn open_everything(window: &gtk::Widget) -> Vec<Button> {
    let mut opened = Vec::new();
    let tabs: gtk::Widget = tabs_of(window).upcast();
    for section in descendants_of::<GtkBox>(&tabs)
        .into_iter()
        .filter(|section| section.has_css_class("catalog-section"))
    {
        let Some(revealer) = section.last_child().and_downcast::<gtk::Revealer>() else {
            continue;
        };
        if revealer.reveals_child() {
            continue;
        }
        if let Some(header) = descendants_of::<Button>(section.upcast_ref())
            .into_iter()
            .find(|button| button.has_css_class("catalog-category"))
        {
            header.emit_clicked();
            settle(window);
            opened.push(header);
        }
    }
    opened
}

/// Scrolls every scroller of the library that is drawn to `fraction` (0 = top, 1 = bottom) of
/// what it can scroll.
pub(super) fn scroll_to_fraction(window: &gtk::Widget, fraction: f64) {
    for (_, scroller) in scrollers_of(window) {
        let adjustment = scroller.vadjustment();
        let reach = (adjustment.upper() - adjustment.page_size()).max(0.0);
        adjustment.set_value(reach * fraction);
    }
    settle(window);
}

/// The stack's visible tabs, by name.
fn visible_tabs(tabs: &gtk::Stack) -> Vec<String> {
    ["actions", "dials", "binding"]
        .into_iter()
        .filter(|name| {
            tabs.child_by_name(name)
                .is_some_and(|page| tabs.page(&page).is_visible())
        })
        .map(str::to_owned)
        .collect()
}

/// The real window over scratch roots (a session of `model`, so every opened plugin item has its
/// Remove trash beside Details) with the plugin fixtures of the section captures installed: an enabled plugin with
/// every row kind, a disabled one, one with missing requirements, and two malformed folders. At
/// the smallest size the window allows when `minimum`, else at the default size. `None`
/// without a display.
fn library_window(model: &'static DeviceModel, minimum: bool) -> Option<Harness> {
    let harness = start("library-gutter", |roots| {
        remember(roots, model);
        super::plugin_section_capture_tests::write_fixtures(&roots.data_dir.join("plugins"));
    })?;
    assert_eq!(harness.model(), model);
    harness
        .session
        .runtime()
        .binding_ui()
        .plugins
        .load(harness.roots.data_dir.join("plugins"));
    wait_for_frame(&harness.window);
    if minimum {
        // Asking for a 1x1 window gives the smallest one the panels allow.
        harness.window.set_default_size(1, 1);
        let (mut width, mut steady) = (harness.window.width(), 0);
        for _ in 0..60 {
            wait_for_frame(&harness.window);
            let now = harness.window.width();
            steady = if now == width { steady + 1 } else { 0 };
            width = now;
            if steady >= 5 {
                break;
            }
        }
        assert!(
            harness.window.width() < DEFAULT_WIDTH && harness.window.height() < DEFAULT_HEIGHT,
            "the window shrank to its minimum: {}x{}",
            harness.window.width(),
            harness.window.height()
        );
    }
    Some(harness)
}

/// Visits every state of the library the gutter has to hold in (`live_info` is the Binding tab's
/// "Show live information" check): each visible tab; in the Actions tab as it opens and with
/// every item open (closed again afterwards); each one with every scroller at its top, a third,
/// the middle, two thirds and the bottom; the Binding tab with and without live information.
/// Calls `visit` with the state's name once it is laid out. The library is left on its Actions
/// tab, scrolled to the top.
pub(super) fn visit_library(
    live_info: &gtk::CheckButton,
    window: &gtk::Widget,
    mut visit: impl FnMut(&str),
) {
    let tabs = tabs_of(window);
    for tab in visible_tabs(&tabs) {
        tabs.set_visible_child_name(&tab);
        wait_for_frame(window);
        let stages: &[(&str, bool)] = match tab.as_str() {
            "actions" => &[("as it opens", false), ("every item open", true)],
            "binding" => &[("", false), ("with live information", true)],
            _ => &[("", false)],
        };
        for (stage, extra) in stages {
            let mut opened = Vec::new();
            if *extra {
                match tab.as_str() {
                    "actions" => opened = open_everything(window),
                    _ => live_info.set_active(true),
                }
                wait_for_frame(window);
            }
            for fraction in [0.0, 0.5, 1.0] {
                scroll_to_fraction(window, fraction);
                let stage = if stage.is_empty() {
                    String::new()
                } else {
                    format!(", {stage}")
                };
                visit(&format!(
                    "{tab} tab{stage}, scrolled to {:.0}%",
                    fraction * 100.0
                ));
            }
            // What the stage opened is closed again, so the next one starts as this one did.
            for header in opened {
                header.emit_clicked();
            }
            scroll_to_fraction(window, 0.0);
        }
        if tab == "binding" {
            live_info.set_active(false);
        }
    }
    tabs.set_visible_child_name("actions");
    scroll_to_fraction(window, 0.0);
}

/// The scrollbars and the controls of the library in every state [`visit_library`] visits, as the
/// lines of a report: each scroller's viewport and scrollbar at rest and at its widest, and for
/// each state each kind of control with the rightmost one's gap to the scrollbar (negative =
/// covered), the controls the widest scrollbar covers and the centres a pick gives to something
/// else.
pub(super) fn report(live_info: &gtk::CheckButton, window: &gtk::Widget) -> Vec<String> {
    let mut lines = Vec::new();
    lines.extend(
        Survey::take(window)
            .strips
            .iter()
            .map(|strip| format!("library {}", strip.describe())),
    );
    visit_library(live_info, window, |state| {
        let survey = Survey::take(window);
        lines.push(format!("-- {state}: {} controls --", survey.controls.len()));
        for strip in &survey.strips {
            let adjustment = strip.scroller.vadjustment();
            lines.push(format!(
                "   {}: scroll value {:.0} of {:.0}, scrollbar shown {}, strip at rest {} / widest {}",
                strip.name,
                adjustment.value(),
                (adjustment.upper() - adjustment.page_size()).max(0.0),
                strip.shown,
                rect_text(&strip.idle),
                rect_text(&strip.widest),
            ));
        }
        lines.extend(survey.gaps().into_iter().map(|line| format!("   {line}")));
        lines.extend(survey.covered_summary());
        lines.extend(survey.mispicked_summary(window));
    });
    lines
}

/// The Inspector's scroller and every form control in it, as the lines of a report (the same
/// ones as [`report`] gives for one state of the library).
pub(super) fn inspector_report(window: &gtk::Widget) -> Vec<String> {
    let survey = Survey::inspector(window);
    let mut lines: Vec<String> = survey
        .strips
        .iter()
        .map(|strip| format!("Inspector {}", strip.describe()))
        .collect();
    lines.push(format!(
        "-- the Inspector as it opens: {} controls --",
        survey.controls.len()
    ));
    lines.extend(survey.gaps().into_iter().map(|line| format!("   {line}")));
    lines.extend(survey.covered_summary());
    lines.extend(survey.mispicked_summary(window));
    lines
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

/// The least room, in px, between a control of the library and its scrollbar at its widest.
const CLEARANCE: f32 = 4.0;

/// The models the library is surveyed for.
const SURVEYED: [&DeviceModel; 2] = [&PLUS, &PLUS_XL];

/// For the + and the + XL, at the default window and at the smallest one the app allows, in every
/// tab, with every item open and scrolled from top to bottom: no control of the library reaches
/// into a scrollbar at its widest, and a click at the centre of each reaches that control.
#[test]
fn nothing_in_the_library_sits_under_its_scrollbar() {
    run_gtk_test(|| {
        let mut problems = Vec::new();
        let mut seen: Vec<&'static str> = Vec::new();
        let mut states = 0;
        let mut paired = 0;
        for model in SURVEYED {
            for minimum in [false, true] {
                let Some(harness) = library_window(model, minimum) else {
                    return;
                };
                let window: gtk::Widget = harness.window.clone().upcast();
                let size_name = format!(
                    "{} window ({}x{})",
                    if minimum { "smallest" } else { "default" },
                    window.width(),
                    window.height()
                );
                let live_info = harness.session.runtime().binding_ui().info_toggle.clone();
                visit_library(&live_info, &window, |state| {
                    let survey = Survey::take(&window);
                    states += 1;
                    for control in &survey.controls {
                        if !seen.contains(&control.kind) {
                            seen.push(control.kind);
                        }
                    }
                    // The gutter is sized for the scrollbar: a theme with a wider one needs a
                    // wider gutter.
                    for strip in &survey.strips {
                        if strip.widest.width() > LIBRARY_GUTTER as f32 {
                            problems.push(format!(
                                "{} {size_name}, {state}: the {}'s scrollbar is {:.0}px wide at its widest, wider than the {LIBRARY_GUTTER}px gutter",
                                model.id,
                                strip.name,
                                strip.widest.width()
                            ));
                        }
                    }
                    problems.extend(survey.problems(
                        &window,
                        &format!("{} {size_name}, {state}", model.id),
                        CLEARANCE,
                    ));
                    // odd/tasks/plugin-sidebar-style.md S9.4 (L23): every plugin trash is right
                    // after its item's Details (the ⓘ) on the same line, and the pair is the
                    // row's right end, so both are held clear of the scrollbar above.
                    for trash in survey.controls.iter().filter(|c| c.kind == "plugin trash") {
                        paired += 1;
                        let line = trash.bounds.y() + trash.bounds.height() / 2.0;
                        let beside = survey.controls.iter().any(|details| {
                            let gap = trash.bounds.x() - details.right();
                            details.kind == "Details"
                                && (line - (details.bounds.y() + details.bounds.height() / 2.0))
                                    .abs()
                                    <= 2.0
                                && (-0.5..=8.0).contains(&gap)
                        });
                        if !beside {
                            problems.push(format!(
                                "{} {size_name}, {state}: {} is not right after a Details button on its line",
                                model.id,
                                trash.describe()
                            ));
                        }
                    }
                });
            }
        }
        assert!(states >= 40, "the survey visited {states} states");
        assert!(
            paired >= 4,
            "the survey saw {paired} trash buttons beside Details"
        );
        // The survey is not empty: every row kind the library has was seen.
        for kind in [
            "category header",
            "action row",
            "action grip",
            "count capsule",
            "chevron",
            "plugin trash",
            "plugin switch",
            "Details",
            "binding Apply",
            "skipped-folders info",
            "search entry",
            "check box",
        ] {
            assert!(seen.contains(&kind), "no {kind} was surveyed: {seen:?}");
        }
        assert_none(&problems);
    });
}

/// The same for the Inspector's form: in every selection the Inspector shows (each control, each
/// action and More actions choice, a multi action with long steps, a plugin's form), no form
/// control reaches into the form scroller's scrollbar at its widest, and a click at the centre
/// and at the right edge of each reaches that control.
#[test]
fn nothing_in_the_inspector_sits_under_its_scrollbar() {
    run_gtk_test(|| {
        let mut problems = Vec::new();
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
                    states += 1;
                    problems.extend(Survey::inspector(&window).problems(
                        &window,
                        &format!("{} {size_name}, {state}", model.id),
                        0.0,
                    ));
                });
            }
        }
        assert!(states >= 100, "the survey visited {states} selections");
        assert_none(&problems);
    });
}
