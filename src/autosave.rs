//! Autosave: an edit of the selected control saves as it is made, and can be taken back
//! (odd/tasks/guided-workspace.md S4, S5, S8). It replaces the Save binding button.
//!
//! # What saves when
//!
//! Choices, toggles, modifiers and dropdowns save at once ([`EditKind::Choice`]). Free text
//! (the command, the shortcut, the application and its arguments, the delay, the weather
//! location, the More actions fields and numbers, a plugin's text fields) saves after a short
//! pause, on Enter and on leaving the field ([`EditKind::Text`]), never on each keystroke.
//!
//! An edit is captured when it is made: the page, control and event it was typed for, and the
//! values the form held, parsed then. Nothing is read back from widgets that may show something
//! else by the time it is saved, so an edit is always saved to the control it was typed for. The
//! fields belong to the selection they were filled for: what one reports after the pickers moved
//! and before the form was reloaded is ignored. Any change of what the form shows (another
//! control, event, page, profile, device) flushes the pending edit first; so do Test action,
//! import, export, a key swap, an assignment from the library, a dial preset, a folder link, a
//! change of pages or profiles, removing a plugin, hiding the window and closing the app.
//!
//! While an import or a key swap runs the stores cannot be written: each edit made then is held
//! and saved when the operation ends, unless the control changed meanwhile, which is reported.
//!
//! Loading or refreshing a form never saves: every programmatic fill of the form holds a
//! [`Quiet`] guard, and an edit that leaves the control as it is stored changes nothing, not
//! even to canonicalise it.
//!
//! A form that cannot be saved (a command with no text, a delay out of range) keeps the previous
//! binding active and says what is missing inline: "Not saved yet: ...". Leaving such a control
//! drops the unfinished draft without a prompt, and says the previous binding stays. Leaving one
//! of its fields, or the form, keeps it: it is the same control.
//!
//! A key's button text is typed the same way ([`Autosave::text_edited`]), and pictures are chosen
//! or cleared through [`Autosave::edit_artwork`]; both are written to the artwork store as they
//! are made ([`ArtworkStore::edit_control`]).
//!
//! # History
//!
//! Each saved edit is one step of one session history of 50 steps (`UNDO_STEPS`), whether it
//! changed a binding, a text or a picture. Typing a word is one step: the saves a pause makes in
//! the middle of typing into one control join the step they continue, until Enter, leaving the
//! field or any other edit ends it. A step is taken back by compare-and-swap
//! ([`LayerStore::restore_control`], [`ArtworkStore::restore_control`]): only while the control
//! still holds what the edit left, and no page it names has been removed. The Inspector's button and Ctrl+Z
//! outside a text field take back the latest step; the toast's button takes back the step it
//! announced. A refused Undo (an import or a key swap is running) stays on offer. Saving and
//! undoing never run an action.
//!
//! A removed page's name can be used again: removing pages or profiles drops their steps, and an
//! import drops the whole history.
//!
//! A write that fails is reported, never shown as saved, and its step goes away (see
//! `feature_runtime::binding_save` for what keeps the app, the disk and the message agreeing).
use crate::{
    control_heading, dropdown_value,
    feature_runtime::{CommitError, FeatureRuntime, SaveId, SaveOutcome, SaveRefusal, SaveReport},
    ui, BindingUi,
};
use gtk::{glib, prelude::*, Button, Label};
use sdeck_plus::{
    binding_editor::ControlKind,
    button_text::ButtonText,
    info::InfoSource,
    layers::{
        Action, ControlEdit, ControlSnapshot, DisplayBinding, LayerStore, PageReturn, RestoreError,
        Trigger,
    },
    local_artwork::{
        control_exists, ArtworkEdit, ArtworkRestoreError, ArtworkSnapshot, ArtworkStore,
        ArtworkTarget, UndoHistory, UndoStep,
    },
};
use std::{
    cell::{Cell, RefCell},
    io,
    rc::{Rc, Weak},
    time::Duration,
};

/// How long typing must pause before the text is saved.
pub(crate) const PAUSE: Duration = Duration::from_millis(600);

/// How many edits Undo can take back.
#[cfg(test)]
pub(crate) const HISTORY_LIMIT: usize = sdeck_plus::local_artwork::UNDO_STEPS;

/// The status line before anything was saved.
pub(crate) const READY: &str = "Autosave on";
/// The status line once the disk holds the latest edit.
pub(crate) const AUTOSAVED: &str = "Autosaved";
const SAVING: &str = "Saving…";

/// How an edit reached the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditKind {
    /// A choice, toggle, modifier or dropdown: saved at once.
    Choice,
    /// Free text: saved after a pause, on Enter or on leaving the field.
    Text,
}

/// What [`Autosave::flush`] did with the pending edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flush {
    /// There was nothing to save.
    Nothing,
    /// The edit was saved (the write may still be on its way to the disk).
    Saved,
    /// The edit could not be saved and was dropped: the previous binding stays.
    Dropped,
    /// An import or a key swap is running: the edit waits for it.
    Held,
}

impl Flush {
    /// The outcome of two saves: what still waits, then what was dropped, then what was saved.
    fn and(self, other: Self) -> Self {
        [Self::Held, Self::Dropped, Self::Saved]
            .into_iter()
            .find(|outcome| self == *outcome || other == *outcome)
            .unwrap_or(Self::Nothing)
    }
}

/// Run one artwork edit of control `target` of `layer` on the session's store.
fn write_artwork(
    store: &RefCell<Option<ArtworkStore>>,
    layer: &str,
    target: ArtworkTarget,
    apply: impl FnOnce(&mut ArtworkStore) -> io::Result<()>,
) -> Result<ArtworkEdit, String> {
    let mut store = store.borrow_mut();
    let store = store
        .as_mut()
        .ok_or("Artwork storage is unavailable; repair it and restart.")?;
    store
        .edit_control(layer, target, apply)
        .map(|((), edit)| edit)
        .map_err(|error| error.to_string())
}

/// What an edit belongs to: the page it was made on, which control and event it is, and where
/// that is stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Subject {
    page: String,
    /// The configuration that stores the trigger: the page, or the touch page of a dial.
    layer: String,
    control: ControlKind,
    number: u8,
    trigger: Trigger,
}

impl Subject {
    /// "Key 1", "Dial 2", "Touchpad section 3".
    fn label(&self) -> String {
        control_heading(self.control, Some(self.number))
            .trim_start_matches("Configuring: ")
            .to_owned()
    }

    /// Whether `other` is stored in the same place.
    fn same_target(&self, other: &Self) -> bool {
        self.layer == other.layer && self.trigger == other.trigger
    }

    /// The page to read the control on: the one it was edited on, or the configuration that
    /// stores it when that page shows another touch page by now.
    fn page_in(&self, store: &LayerStore) -> &str {
        match store.binding_layer(&self.page, &self.trigger) {
            Some(data) if data.name == self.layer => &self.page,
            _ => &self.layer,
        }
    }
}

/// A complete form, read when it was edited.
#[derive(Clone, Debug)]
pub(crate) struct Form {
    subject: Subject,
    action: Action,
    page_return: Option<PageReturn>,
    info: Option<DisplayBinding>,
    /// The weather location, when the form shows the weather.
    location: Option<String>,
}

impl Form {
    /// Whether saving the form would leave the control as it is stored: then nothing is written,
    /// so a control that was only looked at is never rewritten, not even to canonicalise it.
    fn is_noop(&self, store: &LayerStore) -> bool {
        let Subject { layer, trigger, .. } = &self.subject;
        let stored = store
            .binding(layer, trigger)
            .map(|action| sdeck_plus::asset_links::unlink_action(store.root(), &action))
            .unwrap_or(Action::None);
        stored == self.action
            && store.page_return(layer, trigger) == self.page_return
            && store.display_binding(layer, trigger) == self.info
            && self.location.as_deref().is_none_or(|location| {
                sdeck_plus::info::load_location(store.root()).as_deref() == Some(location.trim())
            })
    }

    /// Whether the store would take the form, found out on a copy: what the store refuses
    /// (a command with no text, a delay out of range) is what the form is missing.
    fn check(&self, store: &LayerStore) -> io::Result<()> {
        store.clone().set_binding(
            &self.subject.layer,
            &self.subject.trigger,
            self.action.clone(),
            self.page_return.clone(),
            self.info.clone(),
        )
    }

    /// The edit, as one step of [`LayerStore::edit_control`].
    fn apply(&self, store: &mut LayerStore) -> io::Result<()> {
        // Sounds and files are kept as app-owned links, never as the real path.
        let root = store.root().to_path_buf();
        let action = sdeck_plus::asset_links::link_action(&root, self.action.clone())?;
        store.set_binding(
            &self.subject.layer,
            &self.subject.trigger,
            action,
            self.page_return.clone(),
            self.info.clone(),
        )?;
        if let Some(location) = &self.location {
            sdeck_plus::info::save_location(&root, location).map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("the weather location was not saved: {error}"),
                )
            })?;
        }
        Ok(())
    }
}

/// What the form holds right now.
pub(crate) enum Reading {
    Complete(Form),
    /// The control is known, the form cannot be saved: what is missing.
    Incomplete(Subject, String),
    /// No control of this model is selected, or the selection takes no binding.
    Unaddressed,
}

/// What the pickers show: the page, the control, its number and event, and the hold switch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    page: Option<String>,
    control: u32,
    number: Option<u8>,
    event: Option<String>,
    hold: bool,
}

impl BindingUi {
    pub(crate) fn selection(&self) -> Selection {
        Selection {
            page: dropdown_value(&self.layer_model, self.layer_picker.selected()),
            control: self.control_picker.selected(),
            number: self.control_number(),
            event: dropdown_value(&self.event_model, self.event_picker.selected()),
            hold: self.control_kind() == ControlKind::Button && self.hold_toggle.is_active(),
        }
    }

    /// Read the form: which control it is for, and what it says, parsed now.
    pub(crate) fn read_form(&self, layers: &RefCell<LayerStore>) -> Reading {
        // The keypad background takes no binding: its picture is set under Appearance.
        if self.control_kind() == ControlKind::Background {
            return Reading::Unaddressed;
        }
        let (Ok((page, control, number)), Ok((layer, trigger))) = (
            self.selected_layer_and_control(layers),
            self.selected_layer_and_trigger(layers),
        ) else {
            return Reading::Unaddressed;
        };
        let subject = Subject {
            page,
            layer,
            control,
            number,
            trigger,
        };
        let read = || -> Result<Form, String> {
            let (_, _, action) = self.binding_from_widgets(layers)?;
            let page_return = self.page_return_from_widgets()?;
            let info = self.info_from_widgets()?;
            let location = match &info {
                Some(DisplayBinding::Source(InfoSource::Weather)) => {
                    let text = self.info_location.text().to_string();
                    if text.trim().is_empty() {
                        return Err(
                            "Enter the weather location (a city or latitude,longitude)".into()
                        );
                    }
                    sdeck_plus::info::check_location(&text).map_err(|error| error.to_string())?;
                    Some(text)
                }
                _ => None,
            };
            if matches!(&action, Action::Command(text) if text.trim().is_empty()) {
                return Err("enter the command to run".into());
            }
            let form = Form {
                subject: subject.clone(),
                action,
                page_return,
                info,
                location,
            };
            // A form the store would refuse is one that is not finished yet.
            let store = layers.borrow();
            if !form.is_noop(&store) {
                form.check(&store).map_err(|error| error.to_string())?;
            }
            Ok(form)
        };
        match read() {
            Ok(form) => Reading::Complete(form),
            Err(missing) => Reading::Incomplete(subject, missing),
        }
    }
}

/// The edit that is not saved yet.
enum Draft {
    /// Complete: it saves when its pause is over, on Enter or on leaving the field.
    Ready(Form),
    /// Cannot be saved yet: what is missing.
    Incomplete { subject: Subject, missing: String },
}

impl Draft {
    fn subject(&self) -> &Subject {
        match self {
            Self::Ready(form) => &form.subject,
            Self::Incomplete { subject, .. } => subject,
        }
    }
}

/// A complete edit made while an import or a key swap ran. It saves when that ends if the
/// control still holds what it held when the edit was refused, and is reported otherwise.
struct Held {
    form: Form,
    base: ControlSnapshot,
    refusal: SaveRefusal,
}

/// One write of an edit.
struct Write {
    id: SaveId,
    /// What the control held before this write, to go back to when the write fails.
    before: ControlSnapshot,
}

/// What a step of the history changed.
enum Change {
    /// A control's bindings, with the writes that carry them to the disk, oldest first.
    Binding {
        edit: Box<ControlEdit>,
        writes: Vec<Write>,
    },
    /// A control's text or picture, written as it was made.
    Artwork(Box<ArtworkEdit>),
}

/// One step of the history: what an edit (or the saves of a burst of typing) did to one control.
struct Step {
    /// Names the step, for the toast that offers to take it back.
    id: u64,
    change: Change,
    /// A Remove: its messages say "removed", not "changed".
    removal: bool,
}

impl Step {
    fn writes(&self) -> &[Write] {
        match &self.change {
            Change::Binding { writes, .. } => writes,
            Change::Artwork(_) => &[],
        }
    }

    fn carries(&self, id: SaveId) -> bool {
        self.writes().iter().any(|write| write.id == id)
    }
}

impl UndoStep for Step {
    fn retained_bytes(&self) -> usize {
        match &self.change {
            Change::Binding { edit, .. } => edit.retained_bytes(),
            Change::Artwork(edit) => edit.retained_bytes(),
        }
    }

    fn concerns(&self, layer: &str) -> bool {
        match &self.change {
            Change::Binding { edit, .. } => edit.concerns(layer),
            Change::Artwork(edit) => edit.concerns(layer),
        }
    }
}

/// A button text typed and not saved yet, and the key it was typed for.
#[derive(Clone, Debug)]
struct TextDraft {
    layer: String,
    target: ArtworkTarget,
    text: ButtonText,
}

impl TextDraft {
    fn label(&self) -> String {
        text_label(self.target)
    }

    fn same_target(&self, other: &Self) -> bool {
        (&self.layer, self.target) == (&other.layer, other.target)
    }
}

/// "Key 3".
fn text_label(target: ArtworkTarget) -> String {
    match target {
        ArtworkTarget::Keypad(key) => format!("Key {key}"),
        ArtworkTarget::EncoderZone(section) => format!("Touch section {section}"),
        ArtworkTarget::TouchStripBackground => "The background".to_owned(),
    }
}

/// A text typed while an import or a key swap ran, with what the key held then.
struct HeldText {
    draft: TextDraft,
    base: ArtworkSnapshot,
    refusal: SaveRefusal,
}

#[derive(Clone, Copy)]
enum Tone {
    Neutral,
    Warning,
    Error,
}

struct State {
    runtime: RefCell<Option<FeatureRuntime>>,
    /// While above zero the form is being filled by code, not edited.
    quiet: Cell<u32>,
    draft: RefCell<Option<Draft>>,
    /// The button text typed and waiting for its pause.
    text: RefCell<Option<TextDraft>>,
    /// What a refusal holds back, one edit for each place it is stored in.
    held: RefCell<Vec<Held>>,
    held_text: RefCell<Vec<HeldText>>,
    /// The selection the form was last filled for.
    filled: RefCell<Option<Selection>>,
    timer: RefCell<Option<glib::SourceId>>,
    pause: Cell<Duration>,
    steps: RefCell<UndoHistory<Step>>,
    next_step: Cell<u64>,
    /// The toast message that last offered to take a step back.
    offered: Cell<u64>,
    /// The control a burst of typing is in: its saves join one step until the burst ends.
    burst: RefCell<Option<Subject>>,
    /// The key a burst of typing its button text is in.
    text_burst: RefCell<Option<(String, ArtworkTarget)>>,
    /// The writes whose step is new: their "Saved" toast waits for the disk to confirm.
    announce: RefCell<Vec<SaveId>>,
    /// The writes of undos in flight, with the step each took back.
    undoing: RefCell<Vec<(SaveId, Step)>>,
    status: Label,
    undo: Button,
}

/// The editor's autosave. Clones share one state.
#[derive(Clone)]
pub(crate) struct Autosave(Rc<State>);

/// Marks the form as being filled by code while it lives: edits it reports are not the user's.
pub(crate) struct Quiet(Autosave);

impl Drop for Quiet {
    fn drop(&mut self) {
        self.0 .0.quiet.set(self.0 .0.quiet.get().saturating_sub(1));
    }
}

impl Autosave {
    pub(crate) fn new() -> Self {
        let status = Label::builder()
            .label(READY)
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(32)
            .accessible_role(gtk::AccessibleRole::Status)
            .build();
        status.add_css_class("autosave-status");
        status.add_css_class("muted");
        let undo = crate::binding_tool(
            "edit-undo-symbolic",
            "Undo",
            "Takes back the last saved change (Ctrl+Z outside a text field). The last 50 changes are kept while the app is open.",
        );
        undo.set_sensitive(false);
        undo.update_property(&[gtk::accessible::Property::KeyShortcuts("Control+Z")]);
        let autosave = Self(Rc::new(State {
            runtime: RefCell::new(None),
            quiet: Cell::new(0),
            draft: RefCell::new(None),
            text: RefCell::new(None),
            held: RefCell::new(Vec::new()),
            held_text: RefCell::new(Vec::new()),
            filled: RefCell::new(None),
            timer: RefCell::new(None),
            pause: Cell::new(PAUSE),
            steps: RefCell::new(UndoHistory::default()),
            next_step: Cell::new(0),
            offered: Cell::new(0),
            burst: RefCell::new(None),
            text_burst: RefCell::new(None),
            announce: RefCell::new(Vec::new()),
            undoing: RefCell::new(Vec::new()),
            status,
            undo,
        }));
        let weak = autosave.downgrade();
        autosave.0.undo.connect_clicked(move |_| {
            if let Some(autosave) = Self::upgrade(&weak) {
                autosave.undo();
            }
        });
        // The window going away ends the pause and lets go of the session.
        let weak = autosave.downgrade();
        autosave.0.status.connect_destroy(move |_| {
            if let Some(autosave) = Self::upgrade(&weak) {
                autosave.detach();
            }
        });
        autosave
    }

    fn downgrade(&self) -> Weak<State> {
        Rc::downgrade(&self.0)
    }

    fn upgrade(weak: &Weak<State>) -> Option<Self> {
        weak.upgrade().map(Self)
    }

    /// The inline line under the form: "Autosaved", "Not saved yet: ...".
    pub(crate) fn status(&self) -> &Label {
        &self.0.status
    }

    /// The Undo button that stands where Save binding stood.
    pub(crate) fn undo_button(&self) -> &Button {
        &self.0.undo
    }

    /// Connect to the session whose stores are edited. Edits are ignored until then.
    pub(crate) fn attach(&self, runtime: &FeatureRuntime) {
        *self.0.runtime.borrow_mut() = Some(runtime.clone());
    }

    /// Let go of the session: no pause is left running and nothing is saved any more.
    pub(crate) fn detach(&self) {
        self.cancel_pause();
        // What an import or a key swap still holds back cannot be saved any more: say so.
        for held in self.0.held.borrow_mut().drain(..) {
            eprintln!(
                "Not saved: {} keeps its previous binding; the window closed before the running \
                 operation ended.",
                held.form.subject.label()
            );
        }
        for held in self.0.held_text.borrow_mut().drain(..) {
            eprintln!(
                "Not saved: {} keeps its previous text; the window closed before the running \
                 operation ended.",
                held.draft.label()
            );
        }
        self.0.draft.borrow_mut().take();
        self.0.text.borrow_mut().take();
        self.0.runtime.borrow_mut().take();
    }

    fn host(&self) -> Option<FeatureRuntime> {
        self.0.runtime.borrow().clone()
    }

    /// How long typing pauses before it is saved; tests shorten it.
    #[cfg(test)]
    pub(crate) fn set_pause(&self, pause: Duration) {
        self.0.pause.set(pause);
    }

    /// While the returned guard lives, edits that widgets report are the form being filled.
    pub(crate) fn quiet(&self) -> Quiet {
        self.0.quiet.set(self.0.quiet.get() + 1);
        Quiet(self.clone())
    }

    pub(crate) fn is_quiet(&self) -> bool {
        self.0.quiet.get() > 0
    }

    /// The form was filled for `selection`: what its fields report belongs to it.
    pub(crate) fn filled(&self, selection: Selection) {
        *self.0.filled.borrow_mut() = Some(selection);
    }

    /// Whether the pickers still show what the form was filled for.
    fn shows_filled(&self, ui: &BindingUi) -> bool {
        self.0
            .filled
            .borrow()
            .as_ref()
            .is_none_or(|filled| *filled == ui.selection())
    }

    /// Whether an edit waits to be saved (its pause, Enter, an import) or cannot be saved.
    #[cfg(test)]
    pub(crate) fn has_unsaved(&self) -> bool {
        self.0.draft.borrow().is_some()
            || self.0.text.borrow().is_some()
            || !self.0.held.borrow().is_empty()
            || !self.0.held_text.borrow().is_empty()
    }

    /// The edit waits for its pause, Enter or leaving the field.
    #[cfg(test)]
    pub(crate) fn is_waiting(&self) -> bool {
        self.0.timer.borrow().is_some()
    }

    /// How many edits Undo can take back.
    #[cfg(test)]
    pub(crate) fn history_len(&self) -> usize {
        self.0.steps.borrow().len()
    }

    fn say(&self, tone: Tone, text: &str) {
        let status = &self.0.status;
        status.remove_css_class("feedback-warning");
        status.remove_css_class("feedback-error");
        match tone {
            Tone::Neutral => {}
            Tone::Warning => status.add_css_class("feedback-warning"),
            Tone::Error => status.add_css_class("feedback-error"),
        }
        status.set_text(text);
        status.set_tooltip_text(Some(text));
    }

    fn update_undo(&self) {
        self.0.undo.set_sensitive(!self.0.steps.borrow().is_empty());
    }

    fn cancel_pause(&self) {
        if let Some(source) = self.0.timer.borrow_mut().take() {
            source.remove();
        }
    }

    fn arm_pause(&self) {
        self.cancel_pause();
        let weak = self.downgrade();
        *self.0.timer.borrow_mut() = Some(glib::timeout_add_local_once(
            self.0.pause.get(),
            move || {
                if let Some(autosave) = Self::upgrade(&weak) {
                    // The source ran: it is not removed again.
                    autosave.0.timer.borrow_mut().take();
                    autosave.pause_is_over();
                }
            },
        ));
    }

    /// A widget of the form reports an edit. Does nothing while the form is being filled.
    pub(crate) fn edited(&self, kind: EditKind) {
        if self.is_quiet() {
            return;
        }
        let Some(runtime) = self.host() else { return };
        // A field of a form that is being replaced says nothing about what the pickers show.
        if !self.shows_filled(runtime.ui()) {
            return;
        }
        // Text typed before this edit is an earlier step.
        self.commit_text_draft(true);
        let layers = runtime.layers().clone();
        match runtime.ui().read_form(&layers) {
            Reading::Unaddressed => {}
            Reading::Incomplete(subject, missing) => {
                self.leave_other_control(&subject);
                self.supersede(&subject);
                self.cancel_pause();
                self.say(Tone::Warning, &not_saved_yet(&missing));
                *self.0.draft.borrow_mut() = Some(Draft::Incomplete { subject, missing });
            }
            Reading::Complete(form) => {
                self.leave_other_control(&form.subject);
                self.supersede(&form.subject);
                if form.is_noop(&layers.borrow()) {
                    // Typed back to what is stored, or never changed it.
                    self.cancel_pause();
                    self.0.draft.borrow_mut().take();
                    runtime.ui().mark_clean();
                    self.say(Tone::Neutral, AUTOSAVED);
                    return;
                }
                match kind {
                    EditKind::Choice => {
                        self.cancel_pause();
                        self.0.draft.borrow_mut().take();
                        self.end_burst();
                        self.commit(form, false);
                    }
                    EditKind::Text => {
                        self.say(Tone::Neutral, SAVING);
                        *self.0.draft.borrow_mut() = Some(Draft::Ready(form));
                        self.arm_pause();
                    }
                }
            }
        }
    }

    /// A pending edit for another control is saved before this one starts.
    fn leave_other_control(&self, subject: &Subject) {
        let other = self
            .0
            .draft
            .borrow()
            .as_ref()
            .is_some_and(|draft| draft.subject() != subject);
        if other {
            self.leave();
        }
    }

    /// A newer edit of the same place replaces the one held back for it.
    fn supersede(&self, subject: &Subject) {
        self.0
            .held
            .borrow_mut()
            .retain(|held| !held.form.subject.same_target(subject));
    }

    fn pause_is_over(&self) {
        // The bursts go on: more typing into the same field joins the same step.
        self.commit_ready_draft(true);
        self.commit_text_draft(true);
    }

    /// Save the binding draft, if it is complete.
    fn commit_ready_draft(&self, typing: bool) -> Flush {
        let form = {
            let mut draft = self.0.draft.borrow_mut();
            match draft.take() {
                Some(Draft::Ready(form)) => Some(form),
                other => {
                    *draft = other;
                    None
                }
            }
        };
        form.map_or(Flush::Nothing, |form| self.commit(form, typing))
    }

    fn end_burst(&self) {
        self.0.burst.borrow_mut().take();
        self.0.text_burst.borrow_mut().take();
    }

    /// The form of button text reports a value for key `target` of page `layer`: free text is
    /// saved after a pause, on Ctrl+Enter or on leaving the field; choices at once.
    pub(crate) fn text_edited(
        &self,
        layer: &str,
        target: ArtworkTarget,
        text: ButtonText,
        kind: EditKind,
    ) {
        if self.is_quiet() || self.host().is_none() {
            return;
        }
        // A command still waiting for its pause was typed first: it is an earlier step.
        self.commit_ready_draft(false);
        let draft = TextDraft {
            layer: layer.to_owned(),
            target,
            text,
        };
        let other = self
            .0
            .text
            .borrow()
            .as_ref()
            .is_some_and(|pending| !pending.same_target(&draft));
        if other {
            self.commit_text_draft(false);
        }
        self.0
            .held_text
            .borrow_mut()
            .retain(|held| !held.draft.same_target(&draft));
        match kind {
            EditKind::Choice => {
                self.0.text.borrow_mut().take();
                self.end_burst();
                self.commit_text(draft, false);
            }
            EditKind::Text => {
                self.say(Tone::Neutral, SAVING);
                *self.0.text.borrow_mut() = Some(draft);
                self.arm_pause();
            }
        }
    }

    /// Save the typed button text, if any.
    fn commit_text_draft(&self, typing: bool) -> Flush {
        let draft = self.0.text.borrow_mut().take();
        draft.map_or(Flush::Nothing, |draft| self.commit_text(draft, typing))
    }

    /// Save one button text: one artwork edit, all or nothing.
    fn commit_text(&self, draft: TextDraft, typing: bool) -> Flush {
        let Some(runtime) = self.host() else {
            return Flush::Nothing;
        };
        let artwork = runtime.artwork().clone();
        if let Some(refusal) = runtime.binding_save_refusal() {
            let base = artwork
                .store
                .borrow()
                .as_ref()
                .and_then(|store| store.snapshot_control(&draft.layer, draft.target).ok());
            let (Some(base), false) = (base, refusal == SaveRefusal::WorkerUnavailable) else {
                self.fail(refusal.message());
                return Flush::Dropped;
            };
            let wait = match refusal {
                SaveRefusal::Importing => "an import is running",
                _ => "a key swap is running",
            };
            self.say(
                Tone::Warning,
                &format!("Not saved yet: {wait}. Your edit saves when it ends."),
            );
            self.0.held_text.borrow_mut().push(HeldText {
                draft,
                base,
                refusal,
            });
            return Flush::Held;
        }
        let edited = write_artwork(&artwork.store, &draft.layer, draft.target, |store| {
            store.set_button_text_in_layer(&draft.layer, draft.target, draft.text.clone())
        });
        match edited {
            Ok(edit) if !edit.changed() => {
                self.say(Tone::Neutral, AUTOSAVED);
                Flush::Nothing
            }
            Ok(edit) => {
                let key = (draft.layer.clone(), draft.target);
                let step = self.record_artwork(edit, typing.then_some(key));
                self.say(Tone::Neutral, AUTOSAVED);
                self.show_artwork();
                if let Some(step) = step {
                    self.offer("Saved", step, false);
                }
                Flush::Saved
            }
            Err(error) => {
                self.fail(&format!("Could not save text: {error}"));
                Flush::Dropped
            }
        }
    }

    /// Change the picture or text of control `target` of `layer` with `apply`, as one step of
    /// the history, offered in the toast as `message`. A `removal` says so if it cannot be
    /// undone later. Returns whether it changed anything: then the window and the device show
    /// it already.
    ///
    /// # Errors
    /// An import or a key swap is running, the storage is unavailable, or `apply` failed;
    /// nothing changed then.
    pub(crate) fn edit_artwork(
        &self,
        layer: &str,
        target: ArtworkTarget,
        message: &str,
        removal: bool,
        apply: impl FnOnce(&mut ArtworkStore) -> io::Result<()>,
    ) -> Result<bool, String> {
        let Some(runtime) = self.host() else {
            return Err("Artwork storage is unavailable.".into());
        };
        self.flush();
        if let Some(refusal) = runtime.binding_save_refusal() {
            return Err(refusal.message().to_owned());
        }
        let edit = write_artwork(&runtime.artwork().store, layer, target, apply)?;
        if !edit.changed() {
            return Ok(false);
        }
        let step = self.step_id();
        self.0.steps.borrow_mut().push(Step {
            id: step,
            change: Change::Artwork(Box::new(edit)),
            removal,
        });
        self.update_undo();
        self.say(Tone::Neutral, AUTOSAVED);
        self.show_artwork();
        self.offer(message, step, false);
        Ok(true)
    }

    /// The window shows what the artwork store holds now.
    fn show_artwork(&self) {
        let Some(runtime) = self.host() else { return };
        runtime.artwork().refresh(true);
        runtime.ui().refresh_summaries(runtime.layers());
    }

    /// Add an artwork write to the history: a new step (returned), or the continuation of the
    /// burst of typing it belongs to.
    fn record_artwork(
        &self,
        edit: ArtworkEdit,
        typing: Option<(String, ArtworkTarget)>,
    ) -> Option<u64> {
        let continues = typing.is_some() && *self.0.text_burst.borrow() == typing;
        self.0.burst.borrow_mut().take();
        let step = {
            let mut steps = self.0.steps.borrow_mut();
            let last = steps.len().checked_sub(1);
            let joined = continues
                .then(|| last.and_then(|last| steps.get_mut(last)))
                .flatten()
                .is_some_and(|step| match &mut step.change {
                    Change::Artwork(earlier) if !step.removal => {
                        earlier.then(&edit).is_some_and(|joined| {
                            **earlier = joined;
                            true
                        })
                    }
                    _ => false,
                });
            (!joined).then(|| {
                let id = self.step_id();
                steps.push(Step {
                    id,
                    change: Change::Artwork(Box::new(edit)),
                    removal: false,
                });
                id
            })
        };
        *self.0.text_burst.borrow_mut() = typing;
        self.update_undo();
        step
    }

    /// Save what is valid and pending now, to the control it was typed for: Enter, leaving a
    /// field and everything that reads or replaces the stores call this. An unfinished form
    /// stays as it is.
    pub(crate) fn flush(&self) -> Flush {
        self.cancel_pause();
        // What was held back is older than the pending edit: it goes first.
        let held = self.save_held();
        let outcome = [self.commit_ready_draft(true), self.commit_text_draft(true)]
            .into_iter()
            .fold(held, |outcome, next| outcome.and(next));
        // Enter, leaving the field and every other change end a burst of typing.
        if outcome != Flush::Held {
            self.end_burst();
        }
        outcome
    }

    /// The form is about to show something else: save what is valid, and drop an unfinished
    /// draft, saying the previous binding stays.
    pub(crate) fn leave(&self) -> Flush {
        let outcome = self.flush();
        let draft = self.0.draft.borrow_mut().take();
        match draft {
            Some(Draft::Incomplete { subject, missing }) => {
                self.drop_draft(&subject, &missing);
                Flush::Dropped
            }
            _ => outcome,
        }
    }

    /// Forget the pending edit without a word: what it was typed for was just replaced.
    pub(crate) fn discard_draft(&self) {
        self.cancel_pause();
        self.0.draft.borrow_mut().take();
        self.end_burst();
    }

    /// An import or a key swap ended: what it held back saves now, or is reported.
    pub(crate) fn retry(&self) {
        self.save_held();
    }

    /// Save every held edit that still applies. Stays held while the refusal lasts.
    fn save_held(&self) -> Flush {
        let Some(runtime) = self.host() else {
            return Flush::Nothing;
        };
        if self.0.held.borrow().is_empty() && self.0.held_text.borrow().is_empty() {
            return Flush::Nothing;
        }
        if runtime.binding_save_refusal().is_some() {
            return Flush::Held;
        }
        let texts = self.save_held_text(&runtime);
        let held = std::mem::take(&mut *self.0.held.borrow_mut());
        // Every control is compared before anything is saved: the edits held for one control
        // (its press and its hold) do not make each other stale.
        let held: Vec<_> = {
            let layers = runtime.layers().borrow();
            held.into_iter()
                .map(|held| {
                    let subject = &held.form.subject;
                    let now =
                        layers.snapshot_control(&subject.layer, subject.control, subject.number);
                    let unchanged = now.is_ok_and(|now| held.base.still_holds(&now));
                    (held, unchanged)
                })
                .collect()
        };
        let mut outcome = texts;
        for (held, unchanged) in held {
            if unchanged {
                outcome = outcome.and(self.commit(held.form, false));
                continue;
            }
            self.not_applied(&runtime, &held.form.subject.label(), held.refusal);
            outcome = outcome.and(Flush::Dropped);
        }
        outcome
    }

    /// The held button texts that still apply are saved; the others are reported.
    fn save_held_text(&self, runtime: &FeatureRuntime) -> Flush {
        let held = std::mem::take(&mut *self.0.held_text.borrow_mut());
        let mut outcome = Flush::Nothing;
        for held in held {
            let unchanged = runtime
                .artwork()
                .store
                .borrow()
                .as_ref()
                .and_then(|store| {
                    store
                        .snapshot_control(&held.draft.layer, held.draft.target)
                        .ok()
                })
                .is_some_and(|now| now == held.base);
            if unchanged {
                outcome = outcome.and(self.commit_text(held.draft, false));
            } else {
                self.not_applied(runtime, &held.draft.label(), held.refusal);
                outcome = outcome.and(Flush::Dropped);
            }
        }
        outcome
    }

    /// An edit held back that no longer applies.
    fn not_applied(&self, runtime: &FeatureRuntime, label: &str, refusal: SaveRefusal) {
        let what = match refusal {
            SaveRefusal::Importing => "import",
            SaveRefusal::SwappingKeys => "key swap",
            SaveRefusal::WorkerUnavailable => "problem",
        };
        let message = format!(
            "Not saved: {label} changed while the {what} ran, so your last edit was not applied."
        );
        self.say(Tone::Error, &message);
        runtime.ui().error(&message);
    }

    /// Keep `form` until the refusal ends. A later edit of the same place replaces the form
    /// and keeps what the control held when the first one was refused.
    fn hold(&self, form: Form, base: ControlSnapshot, refusal: SaveRefusal) {
        let mut held = self.0.held.borrow_mut();
        match held
            .iter_mut()
            .find(|held| held.form.subject.same_target(&form.subject))
        {
            Some(earlier) => {
                earlier.form = form;
                earlier.refusal = refusal;
            }
            None => held.push(Held {
                form,
                base,
                refusal,
            }),
        }
    }

    /// An unfinished edit is dropped: the control keeps its previous binding.
    fn drop_draft(&self, subject: &Subject, missing: &str) {
        let message = format!(
            "Not saved: {}. {} keeps its previous binding.",
            missing.trim_end_matches('.'),
            subject.label()
        );
        self.say(Tone::Warning, &message);
        if let Some(runtime) = self.host() {
            runtime.ui().status.set_text(&message);
        }
    }

    /// Save `form`: all or nothing, as one tracked write. `typing` marks free text, whose saves
    /// join the step of the burst they continue.
    fn commit(&self, form: Form, typing: bool) -> Flush {
        let Some(runtime) = self.host() else {
            return Flush::Nothing;
        };
        let _quiet = self.quiet();
        let ui = runtime.ui().clone();
        let layers = runtime.layers().clone();
        if form.is_noop(&layers.borrow()) {
            ui.mark_clean();
            self.say(Tone::Neutral, AUTOSAVED);
            return Flush::Nothing;
        }
        self.write(form, typing)
    }

    /// [`Self::commit`] of a form known to change the store.
    fn write(&self, form: Form, typing: bool) -> Flush {
        let Some(runtime) = self.host() else {
            return Flush::Nothing;
        };
        let _quiet = self.quiet();
        let ui = runtime.ui().clone();
        let layers = runtime.layers().clone();
        let subject = form.subject.clone();
        let page = subject.page_in(&layers.borrow()).to_owned();
        let committed =
            runtime.commit_recorded_edit(&page, subject.control, subject.number, |store| {
                form.apply(store)
            });
        match committed {
            Ok(((), id, edit)) => {
                self.record(edit, id, typing.then_some(subject));
                ui.mark_clean();
                ui.status.set_text("Binding updated; saving to disk…");
                self.say(Tone::Neutral, SAVING);
                ui.refresh_summaries(&layers);
                runtime.artwork().refresh(true);
                Flush::Saved
            }
            Err(CommitError::Refused(refusal)) => {
                // What is stored where the edit goes, whatever page is in view later.
                let base = layers.borrow().snapshot_control(
                    &subject.layer,
                    subject.control,
                    subject.number,
                );
                match (refusal, base) {
                    (SaveRefusal::WorkerUnavailable, _) | (_, Err(_)) => {
                        self.fail(refusal.message());
                        self.keep_unsaved(subject, refusal.message().to_owned());
                        Flush::Dropped
                    }
                    (refusal, Ok(base)) => {
                        let wait = match refusal {
                            SaveRefusal::Importing => "an import is running",
                            _ => "a key swap is running",
                        };
                        self.say(
                            Tone::Warning,
                            &format!("Not saved yet: {wait}. Your edit saves when it ends."),
                        );
                        ui.status.set_text(refusal.message());
                        self.hold(form, base, refusal);
                        Flush::Held
                    }
                }
            }
            Err(CommitError::Invalid(error)) => {
                self.fail(&format!("Could not save binding: {error}"));
                self.keep_unsaved(subject, error.to_string());
                Flush::Dropped
            }
        }
    }

    /// The form keeps what was typed; another edit tries again. A pending edit of something
    /// else stays as it is.
    fn keep_unsaved(&self, subject: Subject, missing: String) {
        let mut draft = self.0.draft.borrow_mut();
        if draft.is_none() {
            *draft = Some(Draft::Incomplete { subject, missing });
        }
    }

    fn fail(&self, message: &str) {
        self.say(Tone::Error, message);
        if let Some(runtime) = self.host() {
            runtime.ui().error(message);
        }
    }

    /// Add one write to the history: a new step, or the continuation of the step of the burst of
    /// typing it belongs to.
    fn record(&self, edit: ControlEdit, id: SaveId, typing: Option<Subject>) {
        let continues = typing.is_some() && *self.0.burst.borrow() == typing;
        self.0.text_burst.borrow_mut().take();
        if edit.changed() {
            let write = Write {
                id,
                before: edit.before.clone(),
            };
            let mut steps = self.0.steps.borrow_mut();
            let last = steps.len().checked_sub(1);
            let unjoined = match continues
                .then(|| last.and_then(|last| steps.get_mut(last)))
                .flatten()
            {
                Some(Step {
                    change:
                        Change::Binding {
                            edit: earlier,
                            writes,
                        },
                    removal: false,
                    ..
                }) => match earlier.then(&edit) {
                    Some(joined) => {
                        **earlier = joined;
                        writes.push(write);
                        None
                    }
                    None => Some(write),
                },
                _ => Some(write),
            };
            if let Some(write) = unjoined {
                steps.push(Step {
                    id: self.step_id(),
                    change: Change::Binding {
                        edit: Box::new(edit),
                        writes: vec![write],
                    },
                    removal: false,
                });
                self.0.announce.borrow_mut().push(id);
            }
        }
        *self.0.burst.borrow_mut() = typing;
        self.update_undo();
    }

    fn step_id(&self) -> u64 {
        let id = self.0.next_step.get();
        self.0.next_step.set(id + 1);
        id
    }

    /// Show `message` in the toast with an Undo of step `step`; `refused` when that Undo was
    /// just turned down, and the message says why.
    pub(crate) fn offer(&self, message: &str, step: u64, refused: bool) {
        let Some(runtime) = self.host() else { return };
        let toast = &runtime.ui().toast;
        let weak = self.downgrade();
        let undo: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(autosave) = Self::upgrade(&weak) {
                autosave.undo_step(step);
            }
        });
        if refused {
            toast.show_refused(message, "Undo", undo);
        } else {
            toast.show_with_action(message, "Undo", undo);
        }
        self.0.offered.set(toast.serial());
    }

    /// Record an edit the caller committed as `edit` (a dial preset, or a Remove when `removal`
    /// is set), so Undo can take it back like any other. Returns the step's name, for
    /// [`Self::undo_step`].
    pub(crate) fn recorded(&self, edit: ControlEdit, id: SaveId, removal: bool) -> u64 {
        self.end_burst();
        let step = self.step_id();
        if edit.changed() {
            self.0.steps.borrow_mut().push(Step {
                id: step,
                removal,
                change: Change::Binding {
                    writes: vec![Write {
                        id,
                        before: edit.before.clone(),
                    }],
                    edit: Box::new(edit),
                },
            });
            if !removal {
                self.0.announce.borrow_mut().push(id);
            }
        }
        self.update_undo();
        step
    }

    /// Commit the form as it is now, as an assignment from the library does: valid, it saves at
    /// once; invalid, it stays a draft that says what is missing and saves once it is valid.
    pub(crate) fn commit_form(&self) {
        self.commit_assigned(false);
    }

    /// [`Self::commit_form`] for "None" chosen from the picker: it is stored even on an event
    /// that holds nothing, since a stored None differs from nothing (a swipe then no longer
    /// changes page).
    pub(crate) fn commit_none(&self) {
        self.commit_assigned(true);
    }

    fn commit_assigned(&self, explicit_none: bool) {
        let Some(runtime) = self.host() else { return };
        if !self.shows_filled(runtime.ui()) {
            return;
        }
        let layers = runtime.layers().clone();
        self.discard_draft();
        self.commit_text_draft(true);
        match runtime.ui().read_form(&layers) {
            Reading::Unaddressed => {}
            Reading::Incomplete(subject, missing) => {
                self.supersede(&subject);
                self.say(Tone::Warning, &not_saved_yet(&missing));
                runtime.ui().status.set_text(&not_saved_yet(&missing));
                *self.0.draft.borrow_mut() = Some(Draft::Incomplete { subject, missing });
            }
            Reading::Complete(form) => {
                self.supersede(&form.subject);
                let unbound = explicit_none
                    && layers
                        .borrow()
                        .binding(&form.subject.layer, &form.subject.trigger)
                        .is_none();
                if unbound {
                    self.write(form, false);
                } else {
                    self.commit(form, false);
                }
            }
        }
    }

    /// Whether Test action may run what is saved: the pending edit is saved first, and a form
    /// that cannot be saved refuses with what is missing.
    ///
    /// # Errors
    /// The inline message to show: "Not saved yet: ...", or why the edit could not be saved.
    pub(crate) fn ready_to_test(&self) -> Result<(), String> {
        let incomplete = match self.0.draft.borrow().as_ref() {
            Some(Draft::Incomplete { missing, .. }) => Some(missing.clone()),
            _ => None,
        };
        if let Some(missing) = incomplete {
            let message = not_saved_yet(&missing);
            self.say(Tone::Warning, &message);
            return Err(message);
        }
        match self.flush() {
            Flush::Held => Err(self
                .host()
                .map(|runtime| runtime.ui().status.text().to_string())
                .unwrap_or_default()),
            Flush::Dropped => Err(self.0.status.text().to_string()),
            Flush::Nothing | Flush::Saved => Ok(()),
        }
    }

    /// Take back the last saved edit, if its control still holds what the edit left.
    pub(crate) fn undo(&self) {
        // What is typed and pending belongs to the history before it is taken back.
        self.flush();
        let last = self.0.steps.borrow().iter().next_back().map(|step| step.id);
        match last {
            Some(step) => self.undo_step(step),
            None => self.say(Tone::Neutral, "Nothing to undo."),
        }
    }

    /// Take back the step `id`, as the toast that announced it offers, whatever was edited
    /// since: only while its control still holds what it left.
    pub(crate) fn undo_step(&self, id: u64) {
        let Some(runtime) = self.host() else { return };
        self.flush();
        self.end_burst();
        let found = self.0.steps.borrow().iter().position(|step| step.id == id);
        let Some(index) = found else {
            self.say(Tone::Neutral, "Nothing to undo.");
            return;
        };
        let Some(step) = self.0.steps.borrow_mut().remove(index) else {
            return;
        };
        let latest = index == self.0.steps.borrow().len();
        self.update_undo();
        // A write still on its way must not offer to undo this step once it is taken back.
        self.0.announce.borrow_mut().retain(|id| !step.carries(*id));
        match &step.change {
            Change::Binding { .. } => self.undo_binding(&runtime, step, index, latest),
            Change::Artwork(_) => self.undo_artwork(&runtime, step, index, latest),
        }
    }

    /// An import or a key swap is running: the step stays where it was, and Undo on offer.
    fn undo_refused(&self, ui: &BindingUi, refusal: SaveRefusal, step: Step, index: usize) {
        let id = step.id;
        self.0.steps.borrow_mut().insert(index, step);
        self.update_undo();
        self.say(Tone::Error, refusal.message());
        ui.status.set_text(refusal.message());
        self.offer(refusal.message(), id, true);
    }

    /// The step can never be taken back: the latest goes, so the ones before it can; an earlier
    /// one may still apply once the later ones are undone.
    fn undo_impossible(
        &self,
        ui: &BindingUi,
        message: &str,
        step: Step,
        index: usize,
        latest: bool,
    ) {
        self.say(Tone::Error, message);
        ui.error(message);
        if !latest {
            self.0.steps.borrow_mut().insert(index, step);
            self.update_undo();
        }
    }

    /// A toast still offering an edit that is taken back now closes; another offer is left
    /// alone.
    fn dismiss_offer(&self, ui: &BindingUi) {
        if ui.toast.serial() == self.0.offered.get() {
            ui.toast.dismiss_action();
        }
    }

    fn undo_binding(&self, runtime: &FeatureRuntime, step: Step, index: usize, latest: bool) {
        let Change::Binding { edit, .. } = &step.change else {
            return;
        };
        let ui = runtime.ui().clone();
        let layers = runtime.layers().clone();
        let before = &edit.before;
        let (control, number) = (before.control(), before.number());
        // Read the control where the step stored it, which may not be the touch page in view.
        let page = {
            let store = layers.borrow();
            let in_view = store
                .snapshot_control(before.layer(), control, number)
                .is_ok_and(|now| now.owner() == before.owner());
            if in_view {
                before.layer()
            } else {
                before.owner()
            }
            .to_owned()
        };
        let _quiet = self.quiet();
        let committed = runtime.commit_recorded_edit(&page, control, number, |store| {
            store
                .restore_control(&edit.before, &edit.after)
                .map_err(|error| match error {
                    RestoreError::Conflict => {
                        io::Error::new(io::ErrorKind::AlreadyExists, error.to_string())
                    }
                    RestoreError::Invalid(error) => error,
                })
        });
        match committed {
            Ok(((), id, _)) => {
                self.dismiss_offer(&ui);
                let removal = step.removal;
                self.0.undoing.borrow_mut().push((id, step));
                ui.load_selected_binding(&layers);
                ui.refresh_summaries(&layers);
                runtime.artwork().refresh(true);
                ui.status.set_text(if removal {
                    "Binding restored; saving to disk…"
                } else {
                    "Change undone; saving to disk…"
                });
                // The line under the form says so; no toast is left offering it.
                self.say(
                    Tone::Neutral,
                    if removal {
                        "Binding restored. Saving…"
                    } else {
                        "Undone. Saving…"
                    },
                );
            }
            Err(CommitError::Refused(refusal)) => self.undo_refused(&ui, refusal, step, index),
            Err(CommitError::Invalid(error)) => {
                let conflict = error.kind() == io::ErrorKind::AlreadyExists;
                let message = match (conflict, step.removal) {
                    (true, true) => {
                        "Cannot undo: this control was changed after it was removed.".to_owned()
                    }
                    (true, false) => {
                        "Cannot undo: this control was changed after that edit.".to_owned()
                    }
                    (false, true) => format!("Could not restore binding: {error}"),
                    (false, false) => format!("Could not undo: {error}"),
                };
                self.undo_impossible(&ui, &message, step, index, latest);
            }
        }
    }

    fn undo_artwork(&self, runtime: &FeatureRuntime, step: Step, index: usize, latest: bool) {
        let Change::Artwork(edit) = &step.change else {
            return;
        };
        let ui = runtime.ui().clone();
        if let Some(refusal) = runtime.binding_save_refusal() {
            self.undo_refused(&ui, refusal, step, index);
            return;
        }
        let layers = runtime.layers().clone();
        let restored = match runtime.artwork().store.borrow_mut().as_mut() {
            None => Err(ArtworkRestoreError::Storage(io::Error::other(
                "artwork storage is unavailable",
            ))),
            Some(store) => store.restore_control(&edit.before, &edit.after, |layer, target| {
                control_exists(&layers.borrow(), layer, target)
            }),
        };
        match restored {
            Ok(()) => {
                self.dismiss_offer(&ui);
                self.show_artwork();
                runtime.artwork().reload_editor();
                if step.removal {
                    // The background is restored on the page, not under the form: a toast
                    // says so.
                    self.say(Tone::Neutral, "Background restored.");
                    ui.report("Background restored.", false);
                } else {
                    self.say(Tone::Neutral, "Undone.");
                    ui.status.set_text("Change undone.");
                }
            }
            Err(ArtworkRestoreError::Storage(error)) => {
                // Writing failed; the step stays on offer.
                self.0.steps.borrow_mut().insert(index, step);
                self.update_undo();
                self.fail(&format!("Could not undo: {error}"));
            }
            Err(ArtworkRestoreError::Conflict) => {
                let message = if step.removal {
                    "Cannot undo: the background was changed after it was removed."
                } else {
                    "Cannot undo: this control was changed after that edit."
                };
                self.undo_impossible(&ui, message, step, index, latest);
            }
            Err(error @ ArtworkRestoreError::PictureUnavailable) => {
                self.undo_impossible(&ui, &format!("Cannot undo: {error}."), step, index, latest);
            }
        }
    }

    /// An import replaced the configuration: nothing recorded before applies to it, and an
    /// Undo still offered in the toast is withdrawn. An edit held back while it ran is compared
    /// afterwards, found stale and reported (see [`Self::retry`]).
    pub(crate) fn forget_history(&self) {
        self.end_burst();
        self.0.text.borrow_mut().take();
        self.0.steps.borrow_mut().clear();
        self.0.announce.borrow_mut().clear();
        self.0.undoing.borrow_mut().clear();
        self.update_undo();
        if let Some(runtime) = self.host() {
            runtime.ui().toast.dismiss_action();
        }
    }

    /// The pages `removed` are gone, and their names can be used again: their steps and drafts
    /// go, and an Undo still offered in the toast is withdrawn.
    pub(crate) fn drop_layers(&self, removed: &[String]) {
        let gone = |layer: &str| removed.iter().any(|name| name == layer);
        let concerns = |step: &Step| removed.iter().any(|layer| step.concerns(layer));
        let text_gone = self
            .0
            .text
            .borrow()
            .as_ref()
            .is_some_and(|draft| gone(&draft.layer));
        if text_gone {
            self.0.text.borrow_mut().take();
        }
        self.0
            .held_text
            .borrow_mut()
            .retain(|held| !gone(&held.draft.layer));
        self.end_burst();
        self.0.steps.borrow_mut().retain(|step| !concerns(step));
        self.0
            .undoing
            .borrow_mut()
            .retain(|(_, step)| !concerns(step));
        let drafted = self
            .0
            .draft
            .borrow()
            .as_ref()
            .is_some_and(|draft| gone(&draft.subject().layer));
        if drafted {
            self.discard_draft();
        }
        self.update_undo();
        if let Some(runtime) = self.host() {
            runtime.ui().toast.dismiss_action();
        }
    }

    /// The layer worker answered a write: the edit is on the disk, or it is not. A write that
    /// failed takes its step out of the history, and nothing says "saved" for it.
    pub(crate) fn write_answered(&self, report: &SaveReport) {
        let Some(runtime) = self.host() else { return };
        let ui = runtime.ui().clone();
        let (message, failed) = report.message();
        // The editor's own copy of the result; the window shows the toast and the line below.
        ui.status.set_text(&message);
        ui::feedback(&ui.status, failed);
        if failed {
            if let Some(id) = report.id {
                self.write_failed(id, report.outcome);
            }
            self.say(Tone::Error, &message);
            ui.toast.show(&message, true);
            return;
        }
        if report.outcome == SaveOutcome::Settled {
            // Everything failed writes left out is on the disk now.
            if self.0.draft.borrow().is_none() {
                self.say(Tone::Neutral, AUTOSAVED);
            }
            ui.toast.show_background(&message, false);
            return;
        }
        if let Some(id) = report.id {
            self.0.undoing.borrow_mut().retain(|(undo, _)| *undo != id);
        }
        // Another edit was typed meanwhile: the line keeps saying so.
        if self.0.draft.borrow().is_none() {
            self.say(Tone::Neutral, AUTOSAVED);
        }
        let announced = report.id.and_then(|id| {
            let mut announce = self.0.announce.borrow_mut();
            let before = announce.len();
            announce.retain(|announced| *announced != id);
            if announce.len() == before {
                return None;
            }
            self.0
                .steps
                .borrow()
                .iter()
                .find(|step| step.carries(id))
                .map(|step| step.id)
        });
        if let Some(step) = announced {
            self.offer("Saved", step, false);
        } else if report.control.is_none() {
            // A write that did not come from an edit of the form.
            ui.toast.show_background(&message, false);
        }
    }

    fn write_failed(&self, id: SaveId, outcome: SaveOutcome) {
        self.0
            .announce
            .borrow_mut()
            .retain(|announced| *announced != id);
        {
            let mut steps = self.0.steps.borrow_mut();
            let found = steps.iter().position(|step| step.carries(id));
            let emptied = found
                .and_then(|index| steps.get_mut(index))
                .is_some_and(|step| match &mut step.change {
                    Change::Binding { edit, writes } => {
                        if let Some(at) = writes.iter().position(|write| write.id == id) {
                            let write = writes.remove(at);
                            if at == writes.len() && outcome == SaveOutcome::RolledBack {
                                edit.after = write.before;
                            }
                        }
                        writes.is_empty()
                    }
                    Change::Artwork(_) => false,
                });
            if let (true, Some(index)) = (emptied, found) {
                steps.remove(index);
            }
        }
        let undone = {
            let mut undoing = self.0.undoing.borrow_mut();
            undoing
                .iter()
                .position(|(undo, _)| *undo == id)
                .map(|at| undoing.remove(at).1)
        };
        // An undo that did not reach the disk was taken back: its step can be undone again.
        if let Some(step) = undone.filter(|_| outcome == SaveOutcome::RolledBack) {
            let mut steps = self.0.steps.borrow_mut();
            let end = steps.len();
            steps.insert(end, step);
        }
        self.update_undo();
    }
}

/// "Not saved yet: <what is missing>".
fn not_saved_yet(missing: &str) -> String {
    format!("Not saved yet: {}", missing.trim_end_matches('.'))
}

/// Whether keyboard focus is in a field that edits text, which keeps its own Undo.
pub(crate) fn focus_is_in_text(window: &impl IsA<gtk::Window>) -> bool {
    window
        .focus()
        .is_some_and(|focus| focus.is::<gtk::Editable>() || focus.is::<gtk::TextView>())
}

/// Ctrl+Z undoes the last saved edit, except in a text field, which keeps its own undo. Only the
/// session whose Undo button is on screen answers.
pub(crate) fn install_shortcut(autosave: &Autosave, window: &gtk::ApplicationWindow) {
    let weak = autosave.downgrade();
    let target = window.downgrade();
    let action = gtk::CallbackAction::new(move |_, _| {
        let (Some(autosave), Some(window)) = (Autosave::upgrade(&weak), target.upgrade()) else {
            return glib::Propagation::Proceed;
        };
        if !autosave.0.undo.is_mapped() || focus_is_in_text(&window) {
            return glib::Propagation::Proceed;
        }
        autosave.undo();
        glib::Propagation::Stop
    });
    let shortcut = gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("<Control>z"),
        Some(action),
    );
    let controller = gtk::ShortcutController::new();
    controller.set_scope(gtk::ShortcutScope::Global);
    controller.add_shortcut(shortcut);
    window.add_controller(controller);
}

/// Enter in a text field and leaving one save the pending edit. `areas` are the parts of the
/// window that hold the binding's fields, the ones a plugin adds included. Enter in a multi-line
/// field belongs to the text there and saves nothing.
pub(crate) fn install_flush_controllers(
    autosave: &Autosave,
    window: &impl IsA<gtk::Window>,
    areas: &[gtk::Widget],
) {
    for area in areas {
        let weak = autosave.downgrade();
        let keys = gtk::EventControllerKey::new();
        keys.set_name(Some("autosave-enter"));
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(move |controller, key, _, _| {
            let in_field = controller
                .widget()
                .and_then(|widget| widget.root())
                .and_then(|root| root.focus())
                .is_some_and(|focus| focus.is::<gtk::Editable>());
            if in_field && matches!(key, gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter) {
                if let Some(autosave) = Autosave::upgrade(&weak) {
                    autosave.flush();
                }
            }
            glib::Propagation::Proceed
        });
        area.add_controller(keys);
    }
    // The window reports every move of the focus, from one field to the next included.
    let weak = autosave.downgrade();
    let areas: Vec<_> = areas.iter().map(ObjectExt::downgrade).collect();
    let focused = RefCell::new(None::<glib::WeakRef<gtk::Widget>>);
    window.connect_focus_widget_notify(move |window| {
        let now = GtkWindowExt::focus(window).map(|widget| widget.downgrade());
        let left = focused.replace(now).and_then(|widget| widget.upgrade());
        let left_a_field = left.is_some_and(|left| {
            (left.is::<gtk::Editable>() || left.is::<gtk::TextView>())
                && areas
                    .iter()
                    .filter_map(glib::WeakRef::upgrade)
                    .any(|area| left.is_ancestor(&area))
        });
        if left_a_field {
            if let Some(autosave) = Autosave::upgrade(&weak) {
                autosave.flush();
            }
        }
    });
}
