//! The numbered step list of a multi action, each step's menu and the Add/Edit step popover.
//!
//! Each row shows the step's number, icon and summary, which opens it, and a menu with Move up,
//! Move down, Edit and Remove; Add step and Add wait follow the list. Adding, editing or moving
//! a step never runs it: only Test action or the key does, through the multi action sequencer.
use crate::stable_width::StableWidth;
use crate::ui::overlay::{menu, ErrorLine, Field, Popover, Width};
use crate::*;
use action_form::ActionForm;
use sdeck_plus::{
    features::{FeatureAction, MultiStep, MAX_MULTI_STEPS, MULTI_WAIT_RANGE},
    organization::PageNames,
};
use std::{ops::Deref, sync::Arc};

type Callback = Rc<dyn Fn()>;

/// The step popover's width less its edge and the body's padding: the forms wrap inside it.
const FORM_WIDTH: i32 = 306;

/// What the step popover needs to describe a step: the pages to go to and the plugins.
struct Context {
    layers: Rc<RefCell<LayerStore>>,
    plugins: plugin_ui::PluginHub,
}

#[derive(Clone)]
pub(crate) struct StepList(Rc<ListState>);

pub(crate) struct ListState {
    root: GtkBox,
    list: GtkBox,
    empty: Label,
    pub(crate) add_step: Button,
    pub(crate) add_wait: Button,
    steps: RefCell<Vec<MultiStep>>,
    rows: RefCell<Vec<StepRow>>,
    changed: RefCell<Vec<Callback>>,
    context: RefCell<Option<Context>>,
    dialog: RefCell<Option<StepDialog>>,
}

impl Deref for StepList {
    type Target = ListState;

    fn deref(&self) -> &ListState {
        &self.0
    }
}

/// One row of the list.
#[derive(Clone)]
pub(crate) struct StepRow {
    pub(crate) root: GtkBox,
    #[allow(dead_code)] // read by tests and captures
    pub(crate) number: Label,
    #[allow(dead_code)] // read by tests and captures
    pub(crate) summary: Label,
    /// The step itself: pressing it edits it.
    open: Button,
    /// The button of the step's menu.
    more: Button,
    menu: Popover,
    // The menu's rows.
    #[allow(dead_code)] // read by tests and captures
    pub(crate) up: Button,
    #[allow(dead_code)] // read by tests and captures
    pub(crate) down: Button,
    #[allow(dead_code)] // read by tests and captures
    pub(crate) edit: Button,
    #[allow(dead_code)] // read by tests and captures
    pub(crate) remove: Button,
}

/// What the popover's primary button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    AddAction,
    AddWait,
    Edit(usize),
}

impl StepList {
    pub(crate) fn new() -> Self {
        let root = GtkBox::new(Orientation::Vertical, 8);
        root.add_css_class("multi-steps");
        let heading_row = GtkBox::new(Orientation::Horizontal, 8);
        let icon = gtk::Image::from_icon_name("sdeck-multi-symbolic");
        icon.set_pixel_size(16);
        icon.set_accessible_role(gtk::AccessibleRole::Presentation);
        heading_row.append(&icon);
        heading_row.append(&form_heading("Steps"));
        root.append(&heading_row);
        let list = GtkBox::builder()
            .orientation(Orientation::Vertical)
            .accessible_role(gtk::AccessibleRole::List)
            .build();
        list.add_css_class("multi-step-list");
        list.update_property(&[gtk::accessible::Property::Label("Steps")]);
        root.append(&list);
        let empty = ui::helper("No steps yet. Add the actions to run, in order.");
        empty.add_css_class("multi-step-empty");
        root.append(&empty);
        let buttons = GtkBox::new(Orientation::Horizontal, 8);
        let add_step = ui::button("list-add-symbolic", "Add step");
        let add_wait = ui::button("list-add-symbolic", "Add wait");
        for button in [&add_step, &add_wait] {
            button.update_property(&[gtk::accessible::Property::HasPopup(true)]);
        }
        buttons.append(&add_step);
        buttons.append(&add_wait);
        root.append(&buttons);
        let steps = Self(Rc::new(ListState {
            root,
            list,
            empty,
            add_step,
            add_wait,
            steps: RefCell::default(),
            rows: RefCell::default(),
            changed: RefCell::default(),
            context: RefCell::default(),
            dialog: RefCell::default(),
        }));
        for (button, target) in [
            (&steps.add_step, Target::AddAction),
            (&steps.add_wait, Target::AddWait),
        ] {
            let weak = Rc::downgrade(&steps.0);
            button.connect_clicked(move |button| {
                if let Some(state) = weak.upgrade() {
                    Self(state).open(target, button);
                }
            });
        }
        // A list that is hidden, or left for another control, takes its popover with it.
        let weak = Rc::downgrade(&steps.0);
        steps.0.root.connect_unmap(move |_| {
            if let Some(state) = weak.upgrade() {
                Self(state).dismiss();
            }
        });
        steps.rebuild(None);
        steps
    }

    pub(crate) fn root(&self) -> &GtkBox {
        &self.0.root
    }

    /// Lets the step popover offer the store's pages and the installed plugins.
    pub(crate) fn set_context(
        &self,
        layers: &Rc<RefCell<LayerStore>>,
        plugins: &plugin_ui::PluginHub,
    ) {
        *self.0.context.borrow_mut() = Some(Context {
            layers: layers.clone(),
            plugins: plugins.clone(),
        });
    }

    /// The steps, in order.
    pub(crate) fn steps(&self) -> Vec<MultiStep> {
        self.0.steps.borrow().clone()
    }

    /// The rows as shown, for tests and captures.
    #[allow(dead_code)]
    pub(crate) fn rows(&self) -> Vec<StepRow> {
        self.0.rows.borrow().clone()
    }

    /// The step popover, once Add step, Add wait or Edit opened it.
    #[allow(dead_code)]
    pub(crate) fn dialog(&self) -> Option<StepDialog> {
        self.0.dialog.borrow().clone()
    }

    pub(crate) fn populate(&self, steps: &[MultiStep]) {
        // A popover open for other steps no longer refers to anything.
        if *self.0.steps.borrow() != steps {
            self.dismiss();
        }
        *self.0.steps.borrow_mut() = steps.to_vec();
        self.rebuild(None);
        self.emit();
    }

    /// Empties the list: the editor shows something else now.
    pub(crate) fn clear(&self) {
        self.dismiss();
        self.populate(&[]);
    }

    /// Closes the step popover, if it is open, without adding or changing a step.
    fn dismiss(&self) {
        let dialog = self.0.dialog.borrow().clone();
        if let Some(dialog) = dialog {
            dialog.target.set(None);
            dialog.popover.close();
        }
    }

    /// Raw state, to tell whether the editor differs from a saved binding.
    pub(crate) fn snapshot(&self) -> String {
        format!("{:?}", self.0.steps.borrow())
    }

    /// Run `notify` whenever a step is added, changed, moved or removed.
    pub(crate) fn connect_changed(&self, notify: impl Fn() + 'static) {
        self.0.changed.borrow_mut().push(Rc::new(notify));
    }

    fn emit(&self) {
        let callbacks: Vec<Callback> = self.0.changed.borrow().clone();
        for callback in callbacks {
            callback();
        }
    }

    /// Rebuild the rows; `focus` names the row and button to give the keyboard focus to.
    fn rebuild(&self, focus: Option<(usize, Focus)>) {
        let state = &self.0;
        // Each menu goes with its row.
        for row in state.rows.borrow().iter() {
            row.menu.widget.unparent();
        }
        while let Some(child) = state.list.first_child() {
            state.list.remove(&child);
        }
        let steps = self.steps();
        let rows: Vec<StepRow> = steps
            .iter()
            .enumerate()
            .map(|(index, step)| self.row(index, step, steps.len()))
            .collect();
        for row in &rows {
            state.list.append(&row.root);
        }
        state.list.set_visible(!steps.is_empty());
        state.empty.set_visible(steps.is_empty());
        let full = steps.len() >= MAX_MULTI_STEPS;
        for (button, caption) in [(&state.add_step, "Add step"), (&state.add_wait, "Add wait")] {
            button.set_sensitive(!full);
            button.set_tooltip_text(Some(&if full {
                format!("{caption}\nA multi action holds at most {MAX_MULTI_STEPS} steps.")
            } else {
                caption.to_owned()
            }));
        }
        if let Some((index, focus)) = focus {
            let target = rows.get(index).map(|row| match focus {
                Focus::Menu => &row.more,
                Focus::Step => &row.open,
            });
            match target {
                Some(button) => button.grab_focus(),
                None => state.add_step.grab_focus(),
            };
        }
        *state.rows.borrow_mut() = rows;
    }

    fn row(&self, index: usize, step: &MultiStep, count: usize) -> StepRow {
        let position = index + 1;
        // One line: the step, which opens it, then its one menu.
        let root = GtkBox::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .accessible_role(gtk::AccessibleRole::ListItem)
            .build();
        root.add_css_class("multi-step-row");
        let number = Label::new(Some(&position.to_string()));
        number.add_css_class("multi-step-number");
        number.set_width_chars(2);
        number.set_xalign(1.0);
        root.append(&number);
        let icon = match step {
            MultiStep::Action(action) => BindingIcon::for_saved_action(action),
            MultiStep::Wait { .. } => BindingIcon::Timer,
        };
        root.append(&binding_icon::binding_icon(icon));
        let text = sdeck_plus::binding_editor::step_summary(step, &self.page_names());
        let summary = Label::new(Some(&text));
        summary.add_css_class("multi-step-summary");
        summary.set_xalign(0.0);
        summary.set_hexpand(true);
        // A number that tells two pages apart ends the text: the cut then goes in the middle.
        summary.set_ellipsize(if text.ends_with(')') {
            gtk::pango::EllipsizeMode::Middle
        } else {
            gtk::pango::EllipsizeMode::End
        });
        summary.set_width_chars(6);
        summary.set_max_width_chars(20);
        let open = Button::new();
        open.set_child(Some(&summary));
        open.add_css_class("multi-step-open");
        open.set_has_frame(false);
        open.set_hexpand(true);
        open.set_tooltip_text(Some(&format!(
            "{text}\nChanges step {position} without running it."
        )));
        open.update_property(&[gtk::accessible::Property::Label(&format!(
            "Edit step {position}: {text}"
        ))]);
        root.append(&open);
        root.update_property(&[gtk::accessible::Property::Label(&format!(
            "Step {position}: {text}"
        ))]);
        let options = format!("Step {position} options");
        let more = ui::icon_button("view-more-symbolic", &options);
        more.add_css_class("flat");
        more.add_css_class("multi-step-more");
        more.set_valign(gtk::Align::Center);
        more.update_property(&[gtk::accessible::Property::HasPopup(true)]);
        root.append(&more);

        let tool = |icon: &str, name: &str, explanation: String, unavailable: Option<&str>| {
            let row = menu::row(&menu::Row {
                icon,
                caption: name,
                hint: None,
                unavailable,
                destructive: name == "Remove step",
            });
            row.set_tooltip_text(Some(&format!("{name}\n{explanation}")));
            row
        };
        let up = tool(
            "go-up-symbolic",
            "Move up",
            format!("Runs step {position} one place earlier."),
            (index == 0).then_some("Already the first step."),
        );
        let down = tool(
            "go-down-symbolic",
            "Move down",
            format!("Runs step {position} one place later."),
            (position == count).then_some("Already the last step."),
        );
        let edit = tool(
            "document-edit-symbolic",
            "Edit step",
            format!("Changes step {position} without running it."),
            None,
        );
        let remove = tool(
            "user-trash-symbolic",
            "Remove step",
            format!("Deletes step {position} from this multi action."),
            None,
        );
        // The menu closes itself on a taken row before the commands below run.
        let menu = menu::menu(
            &more,
            &options,
            Some(&format!("Step {position} \u{b7} {text}")),
            &[
                &[up.clone(), down.clone(), edit.clone()],
                std::slice::from_ref(&remove),
            ],
        );
        let shown = menu.clone();
        more.connect_clicked(move |_| shown.open());
        for (button, command, anchor) in [
            (&up, Command::Up, &more),
            (&down, Command::Down, &more),
            (&edit, Command::Edit, &more),
            (&remove, Command::Remove, &more),
            (&open, Command::Edit, &open),
        ] {
            let weak = Rc::downgrade(&self.0);
            let anchor = anchor.downgrade();
            button.connect_clicked(move |_| {
                if let (Some(state), Some(anchor)) = (weak.upgrade(), anchor.upgrade()) {
                    Self(state).run(command, index, &anchor);
                }
            });
        }
        StepRow {
            root,
            number,
            summary,
            open,
            more,
            menu,
            up,
            down,
            edit,
            remove,
        }
    }

    fn run(&self, command: Command, index: usize, anchor: &Button) {
        let count = self.0.steps.borrow().len();
        if index >= count {
            return;
        }
        match command {
            Command::Up if index > 0 => {
                self.0.steps.borrow_mut().swap(index - 1, index);
                self.follow(|step| Some(swapped(step, index - 1, index)));
                self.rebuild(Some((index - 1, Focus::Menu)));
                self.emit();
            }
            Command::Down if index + 1 < count => {
                self.0.steps.borrow_mut().swap(index, index + 1);
                self.follow(|step| Some(swapped(step, index, index + 1)));
                self.rebuild(Some((index + 1, Focus::Menu)));
                self.emit();
            }
            Command::Edit => self.open(Target::Edit(index), anchor),
            Command::Remove => {
                self.0.steps.borrow_mut().remove(index);
                self.follow(|step| (step != index).then(|| step - usize::from(step > index)));
                self.rebuild(Some((index.min(count - 1), Focus::Step)));
                self.emit();
            }
            Command::Up | Command::Down => {}
        }
    }

    /// Keeps an open step form true to the list once its steps moved: `moved` says where the
    /// step at a place is now, or that it is gone, which closes the form editing it.
    fn follow(&self, moved: impl Fn(usize) -> Option<usize>) {
        let Some(dialog) = self.0.dialog.borrow().clone() else {
            return;
        };
        let target = match dialog.target.get() {
            None => return,
            Some(Target::Edit(index)) => match moved(index) {
                Some(index) => Target::Edit(index),
                None => return self.dismiss(),
            },
            Some(adding) => adding,
        };
        dialog.head(target, self.0.steps.borrow().len());
    }

    /// Open the popover for `target` beside `anchor`; without a context (no store yet) there is
    /// nothing to open.
    fn open(&self, target: Target, anchor: &Button) {
        let (layers, plugins) = match self.0.context.borrow().as_ref() {
            Some(context) => (context.layers.clone(), context.plugins.clone()),
            None => return,
        };
        let dialog = {
            let existing = self.0.dialog.borrow().clone();
            match existing {
                Some(dialog) => dialog,
                None => {
                    let dialog =
                        StepDialog::new(&plugins, Rc::downgrade(&self.0), self.0.root.upcast_ref());
                    *self.0.dialog.borrow_mut() = Some(dialog.clone());
                    dialog
                }
            }
        };
        // The popover already holds this form, open or waiting for its window: it keeps what
        // was typed and takes the focus.
        if dialog.target.get() == Some(target)
            && (dialog.popover.widget.is_visible() || dialog.popover.is_set_aside())
        {
            dialog.popover.open();
            return;
        }
        let step = match target {
            Target::Edit(index) => match self.0.steps.borrow().get(index) {
                Some(step) => Some(step.clone()),
                None => return,
            },
            Target::AddAction | Target::AddWait => None,
        };
        // A popover left open for another step moves to this one.
        dialog.popover.close();
        let names = layers.borrow().names();
        let count = self.0.steps.borrow().len();
        dialog.show(target, step.as_ref(), count, (&names, &self.page_names()));
        dialog.popover.set_anchor(anchor);
        dialog.popover.open();
    }

    /// Store what the popover built: a new last step, or a replacement.
    fn apply(&self, target: Target, step: MultiStep) {
        let index = {
            let mut steps = self.0.steps.borrow_mut();
            match target {
                Target::Edit(index) if index < steps.len() => {
                    steps[index] = step;
                    index
                }
                _ => {
                    steps.push(step);
                    steps.len() - 1
                }
            }
        };
        self.rebuild(Some((index, Focus::Step)));
        self.emit();
    }

    /// What the steps and their destination picker call the pages.
    fn page_names(&self) -> Arc<PageNames> {
        self.layers()
            .and_then(|layers| Some(layers.try_borrow().ok()?.page_names()))
            .unwrap_or_default()
    }

    /// The layers the popover builds its step against.
    fn layers(&self) -> Option<Rc<RefCell<LayerStore>>> {
        self.0
            .context
            .borrow()
            .as_ref()
            .map(|context| context.layers.clone())
    }
}

/// Where the step at `place` is once the steps at `first` and `second` traded places.
fn swapped(place: usize, first: usize, second: usize) -> usize {
    match place {
        _ if place == first => second,
        _ if place == second => first,
        _ => place,
    }
}

#[derive(Clone, Copy)]
enum Command {
    Up,
    Down,
    Edit,
    Remove,
}

/// Which button of a rebuilt row takes the focus.
#[derive(Clone, Copy)]
enum Focus {
    Menu,
    Step,
}

/// The Add/Edit step popover: an action form or a wait field, then Cancel and Add/Save. It does
/// not autohide while it shows an action form, whose file choosers would dismiss it; a Wayland
/// compositor dismisses it for them anyway, and it comes back with its window.
#[derive(Clone)]
pub(crate) struct StepDialog(Rc<DialogState>);

pub(crate) struct DialogState {
    pub(crate) popover: Popover,
    #[allow(dead_code)] // read by tests and captures
    pub(crate) title: Label,
    #[allow(dead_code)] // read by tests and captures
    pub(crate) subtitle: Label,
    pub(crate) form: ActionForm,
    wait: Field,
    pub(crate) wait_box: GtkBox,
    pub(crate) wait_value: Entry,
    pub(crate) wait_unit: gtk::DropDown,
    /// What is wrong with an action step, under its form.
    form_error: ErrorLine,
    pub(crate) primary: Button,
    #[allow(dead_code)] // read by tests and captures
    pub(crate) cancel: Button,
    target: Cell<Option<Target>>,
    /// Whether the popover edits a wait (else an action step).
    waiting: Cell<bool>,
    /// The step's 1-based position, named in its errors.
    position: Cell<usize>,
    list: std::rc::Weak<ListState>,
}

impl Deref for StepDialog {
    type Target = DialogState;

    fn deref(&self) -> &DialogState {
        &self.0
    }
}

impl StepDialog {
    fn new(
        plugins: &plugin_ui::PluginHub,
        list: std::rc::Weak<ListState>,
        parent: &gtk::Widget,
    ) -> Self {
        let popover = Popover::new(parent, Width::Medium, "Add step");
        popover.widget.add_css_class("step-popover");
        popover.set_side(gtk::PositionType::Left);
        let form = ActionForm::new(plugins);
        let wait_value = Entry::builder()
            .width_chars(8)
            .input_purpose(gtk::InputPurpose::Number)
            .placeholder_text("500")
            .build();
        let wait_unit = gtk::DropDown::from_strings(&["ms", "s"]);
        wait_unit.set_tooltip_text(Some("Milliseconds or seconds"));
        wait_unit.update_property(&[gtk::accessible::Property::Label("Unit")]);
        let wait = Field::with_suffix("How long to wait (10 ms to 60 s)", &wait_value, &wait_unit);
        wait.set_help(Some(
            "The next step starts once this pause ends. Nothing else waits for it.",
        ));
        let form_error = ErrorLine::new();
        let body = GtkBox::new(Orientation::Vertical, 12);
        body.append(&form.root);
        body.append(&wait.root);
        body.append(&form_error.root);
        popover
            .frame
            .body
            .append(&StableWidth::fixed(&body, FORM_WIDTH));
        let cancel = popover.frame.footer.cancel("Cancel");
        let primary = Button::with_label("Add");
        primary.add_css_class("suggested-action");
        popover.frame.footer.primary(&primary);
        let dialog = Self(Rc::new(DialogState {
            title: popover.frame.header.title.clone(),
            subtitle: popover.frame.header.subtitle.clone(),
            popover,
            form,
            wait_box: wait.root.clone(),
            wait,
            wait_value,
            wait_unit,
            form_error,
            primary,
            cancel,
            target: Cell::new(None),
            waiting: Cell::new(false),
            position: Cell::new(1),
            list,
        }));
        let close = dialog.popover.closer();
        dialog.cancel.connect_clicked(move |_| close());
        let weak = Rc::downgrade(&dialog.0);
        dialog.primary.connect_clicked(move |_| {
            if let Some(state) = weak.upgrade() {
                Self(state).commit();
            }
        });
        let weak = Rc::downgrade(&dialog.0);
        dialog.wait_value.connect_activate(move |_| {
            if let Some(state) = weak.upgrade() {
                Self(state).commit();
            }
        });
        let weak = Rc::downgrade(&dialog.0);
        // Set aside by the compositor, it comes back with its form: only a final close ends it.
        dialog.popover.connect_dismissed(move || {
            if let Some(state) = weak.upgrade() {
                state.target.set(None);
                Self(state).set_error(None);
            }
        });
        dialog
    }

    /// Fill the popover for `target`: `step` is the edited step, `count` the list's length.
    fn show(
        &self,
        target: Target,
        step: Option<&MultiStep>,
        count: usize,
        (keys, pages): (&[String], &PageNames),
    ) {
        self.set_error(None);
        self.form.set_destinations(keys, pages);
        let waiting = matches!(
            (target, step),
            (Target::AddWait, _) | (Target::Edit(_), Some(MultiStep::Wait { .. }))
        );
        self.waiting.set(waiting);
        self.head(target, count);
        self.primary.set_label(match target {
            Target::Edit(_) => "Save",
            Target::AddAction | Target::AddWait => "Add",
        });
        match step {
            Some(MultiStep::Action(action)) => self.form.populate(action),
            Some(MultiStep::Wait { milliseconds }) => {
                let seconds = milliseconds % 1000 == 0;
                self.wait_value.set_text(&if seconds {
                    (milliseconds / 1000).to_string()
                } else {
                    milliseconds.to_string()
                });
                self.wait_unit.set_selected(u32::from(seconds));
            }
            None if waiting => {
                self.wait_value.set_text("1");
                self.wait_unit.set_selected(1);
            }
            None => self.form.reset(),
        }
        self.form.root.set_visible(!waiting);
        self.wait_box.set_visible(waiting);
        // Only an action form can open a file chooser, which an autohiding popover would lose to.
        self.popover.widget.set_autohide(waiting);
        if waiting {
            self.popover.set_initial_focus(&self.wait_value);
        } else {
            self.popover.set_initial_focus(&self.form.picker);
        }
    }

    /// Names what the form does, and the step it does it to, in a list of `count` steps.
    fn head(&self, target: Target, count: usize) {
        let position = match target {
            Target::Edit(index) => index + 1,
            Target::AddAction | Target::AddWait => count + 1,
        };
        self.target.set(Some(target));
        self.position.set(position);
        let (title, subtitle) = match (target, self.waiting.get()) {
            (Target::AddWait, _) => (
                "Add wait",
                format!("Step {position} pauses before the next step, from 10 ms to 60 seconds."),
            ),
            (Target::Edit(_), true) => (
                "Edit wait",
                format!("Changes how long step {position} pauses, from 10 ms to 60 seconds."),
            ),
            (Target::Edit(_), false) => (
                "Edit step",
                format!("Changes step {position}. Saving it here does not run it."),
            ),
            (Target::AddAction, _) => (
                "Add step",
                format!("Step {position} starts after the step before it finishes. Adding it does not run it."),
            ),
        };
        self.popover.set_title(title);
        self.popover.set_subtitle(&subtitle);
    }

    /// Shows `message` under the field or form it is about; `None` clears it.
    fn set_error(&self, message: Option<&str>) {
        let waiting = self.waiting.get();
        self.wait.set_error(message.filter(|_| waiting));
        self.form_error.set(message.filter(|_| !waiting));
        if message.is_some() {
            // Once laid out, the end of the body, where the message is, comes into view.
            let scroller = self.popover.frame.scroller.clone();
            let frames = Cell::new(0u8);
            self.popover.frame.scroller.add_tick_callback(move |_, _| {
                frames.set(frames.get() + 1);
                if frames.get() < 2 {
                    return glib::ControlFlow::Continue;
                }
                let adjustment = scroller.vadjustment();
                adjustment.set_value(adjustment.upper() - adjustment.page_size());
                glib::ControlFlow::Break
            });
        }
    }

    /// Build the step; on success it joins the list and the popover closes.
    fn commit(&self) {
        let (Some(target), Some(list)) = (self.target.get(), self.list.upgrade()) else {
            return;
        };
        let list = StepList(list);
        let built = if self.waiting.get() {
            wait_milliseconds(&self.wait_value.text(), self.wait_unit.selected() == 1)
                .map(|milliseconds| MultiStep::Wait { milliseconds })
        } else {
            match list.layers() {
                Some(layers) => {
                    let store = layers.borrow();
                    self.form
                        .action(&store)
                        .and_then(|action| check_step(&action).map(|()| action))
                        .map(MultiStep::Action)
                }
                None => Err("the configuration is not available".into()),
            }
        };
        match built {
            Ok(step) => {
                self.popover.close();
                list.apply(target, step);
            }
            Err(message) => {
                self.set_error(Some(&format!("Step {}: {message}", self.position.get())))
            }
        }
    }
}

/// A wait in milliseconds from the popover's number and unit (seconds may have decimals).
fn wait_milliseconds(value: &str, seconds: bool) -> Result<u32, String> {
    let number: f64 = value
        .trim()
        .parse()
        .ok()
        .filter(|number: &f64| number.is_finite() && *number >= 0.0)
        .ok_or("enter how long to wait, as a number")?;
    let milliseconds = (if seconds { number * 1000.0 } else { number }).round();
    let (shortest, longest) = (*MULTI_WAIT_RANGE.start(), *MULTI_WAIT_RANGE.end());
    if milliseconds < f64::from(shortest) || milliseconds > f64::from(longest) {
        return Err("a wait must last 10 ms to 60 seconds".into());
    }
    Ok(milliseconds as u32)
}

/// Check one step with the multi action's own rules (as if it were the only, last step), so the
/// popover refuses exactly what Save would; the caller names the step's real position.
fn check_step(action: &Action) -> Result<(), String> {
    FeatureAction::Multi {
        steps: vec![MultiStep::Action(action.clone())],
    }
    .validate()
    .map_err(|error| {
        let message = error.to_string();
        message
            .strip_prefix("Step 1: ")
            .map_or_else(|| message.clone(), str::to_owned)
    })
}
