//! Drives a session's sidebar tree, breadcrumb, forms and removal questions from GTK tests, as
//! a user does: rows are activated, their menus opened and commands chosen, names typed into the
//! popover and its button pressed.
use super::preview_model_tests::descendants_of;
use super::*;
use feature_runtime::FeatureRuntime;

/// Lets the tree bind, measure and place its rows.
pub(super) fn settle(runtime: &FeatureRuntime) {
    let sidebar = runtime.sidebar_root().expect("the sidebar");
    assert!(sidebar.is_mapped(), "the window shows the sidebar");
    wait_for_frame(&sidebar);
    wait_for_frame(&sidebar);
}

fn list(runtime: &FeatureRuntime) -> gtk::ListView {
    descendants_of::<gtk::ListView>(&runtime.sidebar_root().expect("the sidebar"))
        .into_iter()
        .find(|list| list.has_css_class("sidebar-tree"))
        .expect("the tree list")
}

/// The realized rows of the tree, top to bottom.
pub(super) fn rows(runtime: &FeatureRuntime) -> Vec<gtk::Widget> {
    settle(runtime);
    let list = list(runtime);
    let mut rows = Vec::new();
    let mut child = list.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if widget.css_name() == "row" && widget.is_mapped() && widget.is_child_visible() {
            let y = widget.compute_bounds(&list).unwrap().y();
            rows.push((y, widget));
        }
    }
    rows.sort_by(|left, right| left.0.total_cmp(&right.0));
    rows.into_iter().map(|(_, row)| row).collect()
}

fn text_of(row: &gtk::Widget, class: &str) -> String {
    descendants_of::<Label>(row)
        .into_iter()
        .find(|label| label.has_css_class(class) && label.is_visible())
        .map_or_else(String::new, |label| label.text().to_string())
}

pub(super) fn row_names(runtime: &FeatureRuntime) -> Vec<String> {
    rows(runtime)
        .iter()
        .map(|row| text_of(row, "sidebar-name"))
        .collect()
}

/// The names of the profile rows, which stand at the left edge of the tree.
pub(super) fn profile_names(runtime: &FeatureRuntime) -> Vec<String> {
    rows(runtime)
        .iter()
        .filter(|row| list_row(row).depth() == 0)
        .map(|row| text_of(row, "sidebar-name"))
        .collect()
}

/// The names of the rows filled as the page on screen.
pub(super) fn active_rows(runtime: &FeatureRuntime) -> Vec<String> {
    rows(runtime)
        .iter()
        .filter(|row| row.has_css_class("sidebar-active"))
        .map(|row| text_of(row, "sidebar-name"))
        .collect()
}

pub(super) fn row(runtime: &FeatureRuntime, name: &str) -> gtk::Widget {
    rows(runtime)
        .into_iter()
        .find(|row| text_of(row, "sidebar-name") == name)
        .unwrap_or_else(|| panic!("no row {name:?} in {:?}", row_names(runtime)))
}

/// The line under a row's name: its rule, or what it holds.
pub(super) fn row_detail(runtime: &FeatureRuntime, name: &str) -> String {
    text_of(&row(runtime, name), "sidebar-detail")
}

fn list_row(row: &gtk::Widget) -> gtk::TreeListRow {
    descendants_of::<gtk::TreeExpander>(row)
        .into_iter()
        .next()
        .and_then(|expander| expander.list_row())
        .expect("a bound row")
}

/// Opens or closes the rows under `name`, as its arrow does.
pub(super) fn expand(runtime: &FeatureRuntime, name: &str, open: bool) {
    list_row(&row(runtime, name)).set_expanded(open);
    settle(runtime);
}

/// Enter or a click on a row.
pub(super) fn open_row(runtime: &FeatureRuntime, name: &str) {
    let position = list_row(&row(runtime, name)).position();
    list(runtime).emit_by_name::<()>("activate", &[&position]);
}

/// Enter or a click on the row at `index` of [`rows`], for names that repeat.
pub(super) fn open_nth(runtime: &FeatureRuntime, index: usize) {
    let position = list_row(&rows(runtime)[index]).position();
    list(runtime).emit_by_name::<()>("activate", &[&position]);
}

/// Shows the profile `name` (the profile row does nothing but fold while it is the shown one).
pub(super) fn choose_profile(runtime: &FeatureRuntime, name: &str) {
    open_row(runtime, name);
}

/// The menu of the row `name`, opened as its "…" button opens it.
pub(super) fn menu_of(runtime: &FeatureRuntime, name: &str) -> gtk::Popover {
    let more = descendants_of::<gtk::MenuButton>(&row(runtime, name))
        .into_iter()
        .find(|button| button.has_css_class("sidebar-more"))
        .expect("the row's menu button");
    more.popup();
    settle(runtime);
    more.popover().expect("the row menu")
}

/// The menu of the row at `index` of [`rows`], for names that repeat.
pub(super) fn menu_at(runtime: &FeatureRuntime, index: usize) -> gtk::Popover {
    let more = descendants_of::<gtk::MenuButton>(&rows(runtime)[index])
        .into_iter()
        .find(|button| button.has_css_class("sidebar-more"))
        .expect("the row's menu button");
    more.popup();
    settle(runtime);
    more.popover().expect("the row menu")
}

/// Runs `caption` in the menu of the shown page's row, the filled one.
pub(super) fn run_shown(runtime: &FeatureRuntime, caption: &str) {
    let shown = rows(runtime)
        .iter()
        .position(|row| row.has_css_class("sidebar-active"))
        .expect("the shown page's row");
    command(&menu_at(runtime, shown), caption).emit_clicked();
}

/// The header's New menu.
pub(super) fn new_menu(runtime: &FeatureRuntime) -> gtk::Popover {
    let add = descendants_of::<gtk::MenuButton>(&runtime.sidebar_root().expect("the sidebar"))
        .into_iter()
        .find(|button| button.has_css_class("sidebar-add"))
        .expect("the New button");
    add.popup();
    settle(runtime);
    add.popover().expect("the New menu")
}

/// The command rows of a menu with their captions, without the key hint.
pub(super) fn commands(popover: &gtk::Popover) -> Vec<(String, Button)> {
    descendants_of::<Button>(popover.upcast_ref())
        .into_iter()
        .filter(|button| button.has_css_class("command-row"))
        .map(|button| {
            let caption = descendants_of::<Label>(button.upcast_ref())
                .into_iter()
                .filter(|label| !label.has_css_class("key-hint"))
                .map(|label| label.text().to_string())
                .collect::<Vec<_>>()
                .join(" ");
            (caption, button)
        })
        .collect()
}

pub(super) fn command(popover: &gtk::Popover, caption: &str) -> Button {
    let commands = commands(popover);
    let captions: Vec<_> = commands
        .iter()
        .map(|(caption, _)| caption.clone())
        .collect();
    commands
        .into_iter()
        .find(|(text, _)| text == caption)
        .map(|(_, button)| button)
        .unwrap_or_else(|| panic!("no command {caption:?} in {captions:?}"))
}

/// Chooses `caption` from the menu of the row `name`.
pub(super) fn run(runtime: &FeatureRuntime, name: &str, caption: &str) {
    let button = command(&menu_of(runtime, name), caption);
    assert!(button.is_sensitive(), "{caption} of {name} can be used");
    button.emit_clicked();
}

/// Chooses `caption` from the header's New menu.
pub(super) fn new_profile_description(runtime: &FeatureRuntime) -> String {
    let menu = new_menu(runtime);
    let words = command(&menu, "New profile…")
        .tooltip_text()
        .expect("what a new profile holds")
        .to_string();
    menu.popdown();
    words
}

pub(super) fn run_new(runtime: &FeatureRuntime, caption: &str) {
    command(&new_menu(runtime), caption).emit_clicked();
}

/// The entries of an open form, in order.
pub(super) fn entries(popover: &gtk::Popover) -> Vec<Entry> {
    descendants_of::<Entry>(popover.upcast_ref())
}

/// The primary button of a form.
pub(super) fn primary(popover: &gtk::Popover) -> Button {
    descendants_of::<Button>(popover.upcast_ref())
        .into_iter()
        .find(|button| button.has_css_class("suggested-action"))
        .expect("the form's primary button")
}

/// The dismissal of a form.
pub(super) fn cancel(popover: &gtk::Popover) -> Button {
    descendants_of::<Button>(popover.upcast_ref())
        .into_iter()
        .find(|button| {
            descendants_of::<Label>(button.upcast_ref())
                .first()
                .is_some_and(|label| label.text() == "Cancel")
        })
        .expect("the form's Cancel")
}

/// The errors a form shows under its fields.
pub(super) fn errors(popover: &gtk::Popover) -> Vec<String> {
    descendants_of::<GtkBox>(popover.upcast_ref())
        .into_iter()
        .filter(|line| line.has_css_class("overlay-field-error") && line.get_visible())
        .flat_map(|line| descendants_of::<Label>(line.upcast_ref()))
        .map(|label| label.text().to_string())
        .collect()
}

/// The open name form (new or renamed page or folder).
pub(super) fn name_form(runtime: &FeatureRuntime) -> gtk::Popover {
    let popover = runtime.name_form().popover().clone();
    assert!(popover.is_visible(), "the name form is open");
    popover
}

/// Types `name` into the open name form and presses its button.
pub(super) fn submit_name(runtime: &FeatureRuntime, name: &str) {
    let popover = name_form(runtime);
    entries(&popover)[0].set_text(name);
    primary(&popover).emit_clicked();
}

/// The removal question on screen.
pub(super) fn question(runtime: &FeatureRuntime) -> gtk::Dialog {
    runtime
        .removal_question()
        .expect("a removal question is open")
}

/// The words of a removal question, title first.
pub(super) fn words(dialog: &gtk::Dialog) -> Vec<String> {
    descendants_of::<Label>(dialog.content_area().upcast_ref())
        .into_iter()
        .map(|label| label.text().to_string())
        .collect()
}

/// The steps the breadcrumb shows, in order, without the ones folded into "…".
pub(super) fn crumbs(runtime: &FeatureRuntime) -> Vec<String> {
    let root = runtime.breadcrumb_root();
    descendants_of::<Label>(&root)
        .into_iter()
        .filter(|label| {
            label.is_child_visible()
                && !label.has_css_class("crumb-separator")
                && !label.has_css_class("page-position")
                && label
                    .ancestor(gtk::Popover::static_type())
                    .is_none_or(|popover| !popover.is_ancestor(&root))
                && label.ancestor(gtk::MenuButton::static_type()).is_none()
        })
        .map(|label| label.text().to_string())
        .collect()
}

/// "Page N of M" beside the path; empty while it does not show.
pub(super) fn page_position(runtime: &FeatureRuntime) -> String {
    text_of(&runtime.breadcrumb_root(), "page-position")
}

/// Previous, Next or Parent beside the breadcrumb.
pub(super) fn arrow(runtime: &FeatureRuntime, caption: &str) -> Button {
    descendants_of::<Button>(&runtime.breadcrumb_root())
        .into_iter()
        .find(|button| button.tooltip_text().as_deref() == Some(caption))
        .unwrap_or_else(|| panic!("the {caption} arrow"))
}

/// What the status line says, part by part, leaving out the parts that are hidden.
pub(super) fn status_line(root: &impl IsA<gtk::Widget>) -> Vec<String> {
    descendants_of::<GtkBox>(root.upcast_ref())
        .into_iter()
        .filter(|line| line.has_css_class("status-line"))
        .filter(|line| line.is_visible())
        .flat_map(|line| descendants_of::<Label>(line.upcast_ref()))
        .filter(|label| {
            label.is_visible()
                && label
                    .parent()
                    .is_some_and(|parent| parent.is_visible() && parent.is_child_visible())
        })
        .map(|label| label.text().to_string())
        .filter(|text| !text.is_empty())
        .collect()
}
