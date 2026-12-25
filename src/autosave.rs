//! Autosave: an edit of the selected control saves as it is made, and can be taken back. It
//! replaces the Save binding button.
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
//! An edit whose write failed stays pending while the form shows it: Enter, leaving the field or
//! the control, Test action and everything else that flushes save it again, never the pause on
//! its own, and only onto what the control held when the failure was taken back. Undo gives it
//! up instead. A button text that could not be written stays in its field in the same way, and is
//! given up, with a message, when another control is shown. A form that shows anything else than
//! what is stored after a failure (a removal or an Undo that was refused) is loaded again.
//!
//! # History
//!
//! Each saved edit is one step of one session history of [`HISTORY_LIMIT`] steps, whether it
//! changed a binding, a text or a picture, kept in the order the edits were made. Typing a word
//! is one step: the saves a pause makes in the middle of typing into one control join the step
//! they continue, until Enter, leaving the field or any other edit ends it. A step is taken back
//! by compare-and-swap ([`LayerStore::restore_control`], [`ArtworkStore::restore_control`]):
//! only while the control still holds what the edit left, and no page it names has been removed.
//! The weather location is stored once for the model, not in the control, so a step that changed
//! it carries it and follows the same rule: it is put back only while it is still the one the
//! step left. The Inspector's button and Ctrl+Z
//! outside a text field take back the latest step; the toast's button takes back the step it
//! announced. A refused Undo (an import or a key swap is running) stays on offer, as does one
//! that could not write the weather location back. Saving and undoing never run an action.
//!
//! A removed page's name can be used again: removing pages or profiles drops their steps, and an
//! import drops the whole history.
//!
//! A write that fails is reported, never shown as saved. When it is taken back its step goes
//! back to what the writes that stayed left, and goes away with its last one (see
//! `feature_runtime::binding_save` for what keeps the app, the disk and the message agreeing).
//! When the app ends up showing what the file holds, the history follows: a write that another
//! one carried to the file after it was taken back can be undone again.
use crate::{
    control_heading, dropdown_value,
    feature_runtime::{CommitError, FeatureRuntime, SaveId, SaveOutcome, SaveRefusal, SaveReport},
    ui, BindingUi,
};
use gtk::{glib, prelude::*, Button, Label};
use sdeck_plus::{
    binding_editor::ControlKind,
    button_text::ButtonText,
    features::FeatureAction,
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
    collections::VecDeque,
    io,
    rc::{Rc, Weak},
    time::Duration,
};

/// How long typing must pause before the text is saved.
pub(crate) const PAUSE: Duration = Duration::from_millis(600);

/// How many edits Undo can take back.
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
    /// The edit could not be saved: the previous binding or text stays. An edit whose write
    /// failed stays pending in its form.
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
    /// "Key 1", "Dial 2", "Touch section 3".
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
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Form {
    subject: Subject,
    action: Action,
    page_return: Option<PageReturn>,
    info: Option<DisplayBinding>,
    /// The weather location, when the form shows the weather.
    location: Option<String>,
    /// "None" was chosen from the picker: it is stored even where nothing is, since a stored
    /// None differs from nothing (a swipe then no longer changes page).
    explicit_none: bool,
}

impl Form {
    /// Whether saving the form would leave the control as it is stored: then nothing is written,
    /// so a control that was only looked at is never rewritten, not even to canonicalise it.
    fn is_noop(&self, store: &LayerStore) -> bool {
        let Subject { layer, trigger, .. } = &self.subject;
        if self.explicit_none && store.binding(layer, trigger).is_none() {
            return false;
        }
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

    /// Whether both forms fill the same control the same way, however "None" was chosen.
    fn says_the_same(&self, other: &Self) -> bool {
        Self {
            explicit_none: other.explicit_none,
            ..self.clone()
        } == *other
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
                explicit_none: false,
            };
            // A form the store would refuse is one that is not finished yet.
            let store = layers.borrow();
            self.refuse_kept(&store, &form)?;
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

    /// Refuses a form that would give its control a plugin binding that became unusable while
    /// the form was not on screen (the information switched off, another kind chosen), unless
    /// the control holds it or has it on its way to the disk: showing that form again is not
    /// choosing that plugin.
    fn refuse_kept(&self, store: &LayerStore, form: &Form) -> Result<(), String> {
        let Subject { layer, trigger, .. } = &form.subject;
        let waiting = self.autosave.waiting(&form.subject);
        let waiting = waiting.as_ref();
        if let Some(why) = self.plugin_editor.unusable_unseen() {
            let plugin = matches!(form.action, Action::Feature(FeatureAction::Plugin(_)));
            if plugin
                && store.binding(layer, trigger).as_ref() != Some(&form.action)
                && waiting.is_none_or(|waiting| waiting.action != form.action)
            {
                return Err(why);
            }
        }
        if let Some(why) = self.info_plugin_editor.unusable_unseen() {
            let plugin = matches!(
                form.info,
                Some(DisplayBinding::Plugin(_) | DisplayBinding::PluginValue(_))
            );
            if plugin
                && store.display_binding(layer, trigger) != form.info
                && waiting.is_none_or(|waiting| waiting.info != form.info)
            {
                return Err(why);
            }
        }
        Ok(())
    }
}

/// The edit that is not saved yet.
enum Draft {
    /// Complete: it saves when its pause is over, on Enter or on leaving the field.
    Ready(Form),
    /// Cannot be saved yet: what is missing.
    Incomplete { subject: Subject, missing: String },
    /// Complete, but its write failed. It saves again on Enter, on leaving the field or the
    /// control and before whatever reads the stores, never on its own; and only onto what the
    /// control held when the failure was taken back (`base`).
    Retry {
        form: Form,
        base: ControlSnapshot,
        error: String,
    },
}

impl Draft {
    fn subject(&self) -> &Subject {
        match self {
            Self::Ready(form) | Self::Retry { form, .. } => &form.subject,
            Self::Incomplete { subject, .. } => subject,
        }
    }
}

/// What a refusal holds back, made while an import or a key swap ran. It saves when that ends
/// if its control still holds what it held when the edit was refused, and is reported otherwise.
enum Held {
    Binding(Box<HeldForm>),
    Text(Box<HeldText>),
}

impl Held {
    fn label(&self) -> String {
        match self {
            Self::Binding(held) => held.form.subject.label(),
            Self::Text(held) => held.draft.label(),
        }
    }

    fn refusal(&self) -> SaveRefusal {
        match self {
            Self::Binding(held) => held.refusal,
            Self::Text(held) => held.refusal,
        }
    }
}

/// A complete form held back.
struct HeldForm {
    form: Form,
    base: ControlSnapshot,
    refusal: SaveRefusal,
    /// When the edit changes the weather location: the location it changes.
    location: Option<Option<String>>,
}

/// A text held back, with what the key held then.
struct HeldText {
    draft: TextDraft,
    base: ArtworkSnapshot,
    refusal: SaveRefusal,
}

/// One write of an edit, and what it left: the step goes back to the latest write that stayed.
struct Write {
    id: SaveId,
    after: ControlSnapshot,
    /// The weather location once this write was made.
    location: Option<String>,
}

/// A write taken back from its step because it failed. A later write may carry it to the disk
/// all the same, so it is kept until the disk is known to agree with the app again.
struct Withdrawn {
    step: u64,
    before: ControlSnapshot,
    removal: bool,
    write: Write,
}

/// What a step did to a control's bindings.
struct BindingChange {
    edit: ControlEdit,
    /// The weather location before the step. It is stored for the model, not in the control.
    location: Option<String>,
    /// The writes that carry this step to the disk, oldest first.
    writes: Vec<Write>,
}

impl BindingChange {
    /// The weather location the step left.
    fn location_left(&self) -> Option<&String> {
        match self.writes.last() {
            Some(write) => write.location.as_ref(),
            None => self.location.as_ref(),
        }
    }

    /// The location before and after, when the step changed it.
    fn location_change(&self) -> Option<(Option<String>, Option<String>)> {
        let left = self.location_left();
        (self.location.as_ref() != left).then(|| (self.location.clone(), left.cloned()))
    }
}

/// What a step of the history changed.
enum Change {
    /// A control's bindings, carried to the disk by the layer worker.
    Binding(Box<BindingChange>),
    /// A control's text or picture, written as it was made.
    Artwork(Box<ArtworkEdit>),
}

/// One step of the history: what an edit (or the saves of a burst of typing) did to one control.
struct Step {
    /// Names the step, for the toast that offers to take it back. Later steps have higher ones,
    /// which keeps a step put back in its place.
    id: u64,
    change: Change,
    /// A Remove: its messages say "removed", not "changed".
    removal: bool,
}

impl Step {
    fn binding(&self) -> Option<&BindingChange> {
        match &self.change {
            Change::Binding(change) => Some(change),
            Change::Artwork(_) => None,
        }
    }

    fn binding_mut(&mut self) -> Option<&mut BindingChange> {
        match &mut self.change {
            Change::Binding(change) => Some(change),
            Change::Artwork(_) => None,
        }
    }

    fn carries(&self, id: SaveId) -> bool {
        self.binding()
            .is_some_and(|change| change.writes.iter().any(|write| write.id == id))
    }
}

impl UndoStep for Step {
    fn retained_bytes(&self) -> usize {
        match &self.change {
            Change::Binding(change) => change.edit.retained_bytes(),
            Change::Artwork(edit) => edit.retained_bytes(),
        }
    }

    fn concerns(&self, layer: &str) -> bool {
        match &self.change {
            Change::Binding(change) => change.edit.concerns(layer),
            Change::Artwork(edit) => edit.concerns(layer),
        }
    }
}

/// Where a step named `id` belongs in the history, which is in the order the edits were made.
fn place_of(steps: &UndoHistory<Step>, id: u64) -> usize {
    steps.iter().take_while(|step| step.id < id).count()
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

/// The button text that is not saved yet.
struct Typed {
    draft: TextDraft,
    /// Set when its write failed: what the key held then, and why. It is saved again like a
    /// failed binding: never by the pause, and only while the key still holds that.
    failed: Option<(ArtworkSnapshot, String)>,
}

/// "Key 3".
fn text_label(target: ArtworkTarget) -> String {
    match target {
        ArtworkTarget::Keypad(key) => format!("Key {key}"),
        ArtworkTarget::EncoderZone(section) => format!("Touch section {section}"),
        ArtworkTarget::TouchStripBackground => "The background".to_owned(),
    }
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
    /// The button text typed and waiting for its pause, or whose write failed.
    text: RefCell<Option<Typed>>,
    /// What a refusal holds back, one edit for each place it is stored in, in the order made.
    held: RefCell<Vec<Held>>,
    /// The selection the form was last filled for.
    filled: RefCell<Option<Selection>>,
    timer: RefCell<Option<glib::SourceId>>,
    pause: Cell<Duration>,
    steps: RefCell<UndoHistory<Step>>,
    next_step: Cell<u64>,
    /// The toast message that last offered to take a step back.
    offered: Cell<u64>,
    /// The control a burst of typing is in, and the step its saves join until the burst ends.
    burst: RefCell<Option<(Subject, u64)>>,
    /// The key a burst of typing its button text is in.
    text_burst: RefCell<Option<(String, ArtworkTarget)>>,
    /// The writes whose step is new: their "Saved" toast waits for the disk to confirm.
    announce: RefCell<Vec<SaveId>>,
    /// The writes of undos in flight, with the step each took back.
    undoing: RefCell<Vec<(SaveId, Step)>>,
    /// The forms the latest writes saved, to keep one pending when its write fails.
    sent: RefCell<VecDeque<(SaveId, Form)>>,
    /// The writes taken back since the disk last agreed with the app, oldest first.
    withdrawn: RefCell<Vec<Withdrawn>>,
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
            sent: RefCell::default(),
            withdrawn: RefCell::default(),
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
            let kept = match held {
                Held::Binding(_) => "binding",
                Held::Text(_) => "text",
            };
            eprintln!(
                "Not saved: {} keeps its previous {kept}; the window closed before the running \
                 operation ended.",
                held.label()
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

    /// The complete edit of `subject` that waits to be saved, or whose write failed.
    fn waiting(&self, subject: &Subject) -> Option<Form> {
        match self.0.draft.borrow().as_ref()? {
            Draft::Ready(form) | Draft::Retry { form, .. } if form.subject == *subject => {
                Some(form.clone())
            }
            _ => None,
        }
    }

    /// Whether no edit waits to be saved (its pause, Enter, an import) and none failed.
    fn nothing_waits(&self) -> bool {
        self.0.draft.borrow().is_none()
            && self.0.text.borrow().is_none()
            && self.0.held.borrow().is_empty()
    }

    /// What closing now would lose, in words: an edit or a text whose write failed, and the
    /// edits an import or a key swap still holds back. An unfinished form is not among them:
    /// it says itself that it is not saved.
    pub(crate) fn unsaved_work(&self) -> Vec<String> {
        let mut lost = Vec::new();
        if let Some(Draft::Retry { form, .. }) = self.0.draft.borrow().as_ref() {
            lost.push(format!("your change of {}", form.subject.label()));
        }
        if let Some(typed) = self.0.text.borrow().as_ref() {
            if typed.failed.is_some() {
                lost.push(format!("the button text of {}", typed.draft.label()));
            }
        }
        for held in self.0.held.borrow().iter() {
            lost.push(format!("your change of {}", held.label()));
        }
        lost
    }

    /// Whether an edit waits to be saved (its pause, Enter, an import) or cannot be saved.
    #[cfg(test)]
    pub(crate) fn has_unsaved(&self) -> bool {
        !self.nothing_waits()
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

    /// The page and control of a button text whose write failed and is still pending.
    #[cfg(test)]
    pub(crate) fn failed_text(&self) -> Option<(String, ArtworkTarget)> {
        self.0
            .text
            .borrow()
            .as_ref()
            .filter(|typed| typed.failed.is_some())
            .map(|typed| (typed.draft.layer.clone(), typed.draft.target))
    }

    /// The names of the steps, oldest first.
    #[cfg(test)]
    pub(crate) fn history_ids(&self) -> Vec<u64> {
        self.0.steps.borrow().iter().map(|step| step.id).collect()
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
        self.commit_ready_text(true);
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
                    self.say_saved();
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
        self.0.held.borrow_mut().retain(
            |held| !matches!(held, Held::Binding(held) if held.form.subject.same_target(subject)),
        );
    }

    fn pause_is_over(&self) {
        // The bursts go on: more typing into the same field joins the same step. What failed
        // is not tried again by a pause.
        self.commit_ready_draft(true);
        self.commit_ready_text(true);
    }

    /// Save the binding draft, if it is complete and has not failed.
    fn commit_ready_draft(&self, typing: bool) {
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
        if let Some(form) = form {
            self.commit(form, typing);
        }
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
            .is_some_and(|typed| !typed.draft.same_target(&draft));
        if other {
            self.flush_text();
        }
        self.0
            .held
            .borrow_mut()
            .retain(|held| !matches!(held, Held::Text(held) if held.draft.same_target(&draft)));
        match kind {
            EditKind::Choice => {
                self.0.text.borrow_mut().take();
                self.end_burst();
                self.commit_text(draft, false);
            }
            EditKind::Text => {
                self.say(Tone::Neutral, SAVING);
                *self.0.text.borrow_mut() = Some(Typed {
                    draft,
                    failed: None,
                });
                self.arm_pause();
            }
        }
    }

    /// Save the typed button text, if any. One whose write failed is saved only while its key
    /// still holds what it held then.
    fn flush_text(&self) -> Flush {
        let typed = self.0.text.borrow_mut().take();
        let Some(Typed { draft, failed }) = typed else {
            return Flush::Nothing;
        };
        let stale = failed.is_some_and(|(base, _)| {
            self.artwork_state(&draft.layer, draft.target)
                .is_some_and(|now| now != base && now.text() != Some(&draft.text))
        });
        if stale {
            self.show_stored_text(&draft);
            self.fail(&format!(
                "Not saved: {} changed after that edit, so it was not applied.",
                draft.label()
            ));
            return Flush::Dropped;
        }
        self.commit_text(draft, true)
    }

    /// Save the typed button text, unless its write failed.
    fn commit_ready_text(&self, typing: bool) {
        let ready = {
            let mut text = self.0.text.borrow_mut();
            match text.take() {
                Some(typed) if typed.failed.is_none() => Some(typed.draft),
                other => {
                    *text = other;
                    None
                }
            }
        };
        if let Some(draft) = ready {
            self.commit_text(draft, typing);
        }
    }

    /// Save one button text: one artwork edit, all or nothing.
    fn commit_text(&self, draft: TextDraft, typing: bool) -> Flush {
        let Some(runtime) = self.host() else {
            return Flush::Nothing;
        };
        let artwork = runtime.artwork().clone();
        if let Some(refusal) = runtime.binding_save_refusal() {
            let base = self.artwork_state(&draft.layer, draft.target);
            let (Some(base), false) = (base, refusal == SaveRefusal::WorkerUnavailable) else {
                self.fail(refusal.message());
                return Flush::Dropped;
            };
            self.say(Tone::Warning, &held_notice(refusal));
            self.0.held.borrow_mut().push(Held::Text(Box::new(HeldText {
                draft,
                base,
                refusal,
            })));
            return Flush::Held;
        }
        let edited = write_artwork(&artwork.store, &draft.layer, draft.target, |store| {
            store.set_button_text_in_layer(&draft.layer, draft.target, draft.text.clone())
        });
        match edited {
            Ok(edit) if !edit.changed() => {
                self.say_saved();
                Flush::Nothing
            }
            Ok(edit) => {
                let key = (draft.layer.clone(), draft.target);
                let step = self.record_artwork(edit, typing.then_some(key));
                self.say_saved();
                self.show_artwork();
                if let Some(step) = step {
                    self.offer("Saved", step, false);
                }
                Flush::Saved
            }
            Err(error) => {
                self.fail(&format!("Could not save text: {error}"));
                self.keep_text(draft, error);
                Flush::Dropped
            }
        }
    }

    /// The form keeps the text that was typed, and it stays pending: see [`Typed::failed`].
    fn keep_text(&self, draft: TextDraft, error: String) {
        // Without storage there is nothing to save it to later either.
        let Some(base) = self.artwork_state(&draft.layer, draft.target) else {
            return;
        };
        let mut text = self.0.text.borrow_mut();
        if text.is_none() {
            *text = Some(Typed {
                draft,
                failed: Some((base, error)),
            });
        }
    }

    /// What the artwork store holds for control `target` of `layer`.
    fn artwork_state(&self, layer: &str, target: ArtworkTarget) -> Option<ArtworkSnapshot> {
        let runtime = self.host()?;
        let store = runtime.artwork().store.borrow();
        store.as_ref()?.snapshot_control(layer, target).ok()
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
        self.say_saved();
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
        let (binding, text) = self.flush_each();
        binding.and(text)
    }

    /// [`Self::flush`], with what became of the bindings apart from the button text.
    fn flush_each(&self) -> (Flush, Flush) {
        self.cancel_pause();
        // What was held back is older than the pending edit: it goes first.
        let held = self.save_held();
        // A text whose write failed is older than a binding still waiting for its pause.
        let failed_text = self
            .0
            .text
            .borrow()
            .as_ref()
            .is_some_and(|typed| typed.failed.is_some());
        let (binding, text) = if failed_text {
            let text = self.flush_text();
            (self.flush_binding(), text)
        } else {
            (self.flush_binding(), self.flush_text())
        };
        let binding = held.and(binding);
        // Enter, leaving the field and every other change end a burst of typing.
        if binding.and(text) != Flush::Held {
            self.end_burst();
        }
        (binding, text)
    }

    /// Save the binding draft: a complete one, or one whose write failed.
    fn flush_binding(&self) -> Flush {
        let pending = {
            let mut draft = self.0.draft.borrow_mut();
            match draft.take() {
                Some(unfinished @ Draft::Incomplete { .. }) => {
                    *draft = Some(unfinished);
                    None
                }
                other => other,
            }
        };
        match pending {
            Some(Draft::Ready(form)) => self.commit(form, true),
            Some(Draft::Retry { form, base, .. }) => self.commit_again(form, &base),
            _ => Flush::Nothing,
        }
    }

    /// Save an edit whose write failed once more, unless its control has changed since.
    fn commit_again(&self, form: Form, base: &ControlSnapshot) -> Flush {
        let Some(runtime) = self.host() else {
            return Flush::Nothing;
        };
        let stale = {
            let layers = runtime.layers().borrow();
            let subject = &form.subject;
            let now = layers.snapshot_control(&subject.layer, subject.control, subject.number);
            !form.is_noop(&layers) && !now.is_ok_and(|now| base.still_holds(&now))
        };
        if stale {
            let message = format!(
                "Not saved: {} changed after that edit, so it was not applied.",
                form.subject.label()
            );
            self.say(Tone::Error, &message);
            runtime.ui().error(&message);
            return Flush::Dropped;
        }
        self.commit(form, true)
    }

    /// The form is about to show something else: save what is valid, and drop an unfinished
    /// draft, saying the previous binding stays.
    pub(crate) fn leave(&self) -> Flush {
        let outcome = self.flush();
        let draft = self.0.draft.borrow_mut().take();
        let outcome = match draft {
            Some(Draft::Incomplete { subject, missing }) => {
                self.drop_draft(&subject, &missing);
                Flush::Dropped
            }
            // Saving it again was refused at once: it cannot stay with a form that goes.
            Some(Draft::Retry { form, error, .. }) => {
                self.drop_draft(&form.subject, &error);
                Flush::Dropped
            }
            _ => outcome,
        };
        // A text that could not be written stays only while its key is the one shown.
        if self.give_up_failed_text(self.shown_key().as_ref()) {
            return Flush::Dropped;
        }
        outcome
    }

    /// The keypad page and key the editor shows, when it shows a key.
    fn shown_key(&self) -> Option<(String, ArtworkTarget)> {
        let runtime = self.host()?;
        if runtime.ui().control_kind() != ControlKind::Button {
            return None;
        }
        let number = runtime.ui().control_number()?;
        let page = runtime.layers().borrow().active().to_owned();
        Some((page, ArtworkTarget::Keypad(number)))
    }

    /// A button text whose write failed is given up, with a message, unless `shown` is its
    /// key. Whether one was.
    pub(crate) fn give_up_failed_text(&self, shown: Option<&(String, ArtworkTarget)>) -> bool {
        let typed = {
            let mut text = self.0.text.borrow_mut();
            match text.take() {
                Some(typed)
                    if typed.failed.is_some()
                        && shown.is_none_or(|(layer, target)| {
                            (&typed.draft.layer, typed.draft.target) != (layer, *target)
                        }) =>
                {
                    typed
                }
                other => {
                    *text = other;
                    return false;
                }
            }
        };
        let error = typed.failed.map(|(_, error)| error).unwrap_or_default();
        let message = format!(
            "Not saved: {}. {} keeps its previous text.",
            error.trim_end_matches('.'),
            typed.draft.label()
        );
        self.show_stored_text(&typed.draft);
        self.say(Tone::Warning, &message);
        if let Some(runtime) = self.host() {
            runtime.ui().status.set_text(&message);
        }
        true
    }

    /// The text form and the deck show what is stored for the key of `draft` again, while the
    /// form still holds what was typed for it.
    fn show_stored_text(&self, draft: &TextDraft) {
        let Some(runtime) = self.host() else { return };
        let artwork = runtime.artwork().clone();
        let stored = self
            .artwork_state(&draft.layer, draft.target)
            .and_then(|now| now.text().cloned());
        let editor = artwork.text_editor.borrow().upgrade();
        if let Some(editor) = editor {
            if editor.options.value().as_ref() == Some(&draft.text) {
                editor.options.show(stored.as_ref());
            }
        }
        if runtime.layers().borrow().active() == draft.layer {
            artwork.restore_button_preview(&draft.target);
        }
    }

    /// The text form was loaded again from the store: a text that could not be written stays
    /// in the field of its key.
    fn keep_failed_text_shown(&self) {
        let failed = self
            .0
            .text
            .borrow()
            .as_ref()
            .filter(|typed| typed.failed.is_some())
            .map(|typed| typed.draft.clone());
        let (Some(draft), Some(runtime)) = (failed, self.host()) else {
            return;
        };
        if self.shown_key() != Some((draft.layer.clone(), draft.target)) {
            return;
        }
        let editor = runtime.artwork().text_editor.borrow().upgrade();
        if let Some(editor) = editor {
            editor.options.show(Some(&draft.text));
            editor.refresh_preview();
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

    /// Save every held edit that still applies, in the order made. Stays held while the refusal
    /// lasts.
    fn save_held(&self) -> Flush {
        let Some(runtime) = self.host() else {
            return Flush::Nothing;
        };
        if self.0.held.borrow().is_empty() {
            return Flush::Nothing;
        }
        if runtime.binding_save_refusal().is_some() {
            return Flush::Held;
        }
        let held = std::mem::take(&mut *self.0.held.borrow_mut());
        // Every control is compared before anything is saved: the edits held for one control
        // (its press and its hold) do not make each other stale.
        let location = self.location();
        let held: Vec<_> = held
            .into_iter()
            .map(|held| {
                let (unchanged, moved) = match &held {
                    Held::Binding(held) => {
                        let subject = &held.form.subject;
                        let now = runtime.layers().borrow().snapshot_control(
                            &subject.layer,
                            subject.control,
                            subject.number,
                        );
                        let moved = held
                            .location
                            .as_ref()
                            .is_some_and(|before| *before != location);
                        (now.is_ok_and(|now| held.base.still_holds(&now)), moved)
                    }
                    Held::Text(held) => {
                        let now = self.artwork_state(&held.draft.layer, held.draft.target);
                        (now.is_some_and(|now| held.base.still_holds(&now)), false)
                    }
                };
                (held, unchanged, moved)
            })
            .collect();
        let mut outcome = Flush::Nothing;
        let mut refused = Vec::new();
        for (held, unchanged, moved) in held {
            if unchanged && !moved {
                outcome = outcome.and(match held {
                    Held::Binding(held) => self.commit(held.form, false),
                    Held::Text(held) => self.commit_text(held.draft, false),
                });
                continue;
            }
            let what = match held.refusal() {
                SaveRefusal::Importing => "import",
                SaveRefusal::SwappingKeys => "key swap",
                SaveRefusal::RestartNeeded | SaveRefusal::WorkerUnavailable => "problem",
            };
            let label = held.label();
            refused.push(if unchanged {
                format!(
                    "Not saved: the weather location changed while the {what} ran, so your last \
                     edit of {label} was not applied."
                )
            } else {
                format!(
                    "Not saved: {label} changed while the {what} ran, so your last edit was not \
                     applied."
                )
            });
            outcome = outcome.and(Flush::Dropped);
        }
        // Said last, so that what was saved after does not cover it.
        for message in refused {
            self.fail(&message);
        }
        outcome
    }

    /// Keep `form` until the refusal ends. A later edit of the same place replaces the form
    /// and keeps what the control held when the first one was refused.
    fn hold(&self, mut form: Form, base: ControlSnapshot, refusal: SaveRefusal) {
        // A weather location the edit leaves as it is is not written when the edit is: what
        // ran meanwhile may have brought another one.
        let stored = self.location();
        let location = match &form.location {
            Some(typed) if stored.as_deref() == Some(typed.trim()) => {
                form.location = None;
                None
            }
            Some(_) => Some(stored),
            None => None,
        };
        let mut held = self.0.held.borrow_mut();
        let earlier = held.iter().position(|held| {
            matches!(held, Held::Binding(held) if held.form.subject.same_target(&form.subject))
        });
        let base = match earlier.map(|at| held.remove(at)) {
            Some(Held::Binding(earlier)) => earlier.base,
            _ => base,
        };
        held.push(Held::Binding(Box::new(HeldForm {
            form,
            base,
            refusal,
            location,
        })));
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
            self.say_saved();
            return Flush::Nothing;
        }
        let subject = form.subject.clone();
        let page = subject.page_in(&layers.borrow()).to_owned();
        let root = layers.borrow().root().to_path_buf();
        let location = sdeck_plus::info::load_location(&root);
        let committed =
            runtime.commit_recorded_edit(&page, subject.control, subject.number, |store| {
                form.apply(store)
            });
        match committed {
            Ok(((), id, edit)) => {
                self.record(edit, location, id, typing.then_some(subject));
                self.remember(id, form);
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
                        self.keep_unsaved(form, refusal.message().to_owned());
                        Flush::Dropped
                    }
                    (refusal, Ok(base)) => {
                        self.say(Tone::Warning, &held_notice(refusal));
                        ui.status.set_text(refusal.message());
                        self.hold(form, base, refusal);
                        Flush::Held
                    }
                }
            }
            Err(CommitError::Invalid(error)) => {
                self.fail(&format!("Could not save binding: {error}"));
                self.keep_unsaved(form, error.to_string());
                Flush::Dropped
            }
        }
    }

    /// The form keeps what was typed, and it stays pending: see [`Draft::Retry`]. A pending
    /// edit of something else stays as it is.
    fn keep_unsaved(&self, form: Form, error: String) {
        let Some(runtime) = self.host() else { return };
        let subject = &form.subject;
        let base = runtime.layers().borrow().snapshot_control(
            &subject.layer,
            subject.control,
            subject.number,
        );
        let mut draft = self.0.draft.borrow_mut();
        if draft.is_some() {
            return;
        }
        *draft = Some(match base {
            Ok(base) => Draft::Retry { form, base, error },
            // There is no such control any more: nothing to save it to.
            Err(_) => Draft::Incomplete {
                subject: form.subject,
                missing: error,
            },
        });
    }

    fn remember(&self, id: SaveId, form: Form) {
        let mut sent = self.0.sent.borrow_mut();
        sent.push_back((id, form));
        if sent.len() > HISTORY_LIMIT {
            sent.pop_front();
        }
    }

    /// What became of the latest save: an edit that still waits is named, else "Autosaved"
    /// once no write is on its way.
    fn say_saved(&self) {
        let draft = match self.0.draft.borrow().as_ref() {
            Some(Draft::Ready(_)) => Some((Tone::Neutral, SAVING.to_owned())),
            Some(Draft::Incomplete { missing, .. }) => {
                Some((Tone::Warning, not_saved_yet(missing)))
            }
            Some(Draft::Retry { error, .. }) => Some((Tone::Error, not_saved_yet(error))),
            None => None,
        };
        let waiting = draft.or_else(|| {
            self.0
                .text
                .borrow()
                .as_ref()
                .map(|typed| match &typed.failed {
                    Some((_, error)) => (Tone::Error, format!("Text not saved: {error}")),
                    None => (Tone::Neutral, SAVING.to_owned()),
                })
        });
        if let Some((tone, line)) = waiting {
            self.say(tone, &line);
            return;
        }
        // What is held back has the line: it saves when the operation ends.
        if self.0.held.borrow().is_empty() {
            let pending = self.host().is_some_and(|runtime| {
                // "Autosaved" is not said over a change the file may still lack.
                runtime.catch_up_disk();
                runtime.writes_pending()
            });
            self.say(Tone::Neutral, if pending { SAVING } else { AUTOSAVED });
        }
    }

    /// The writes `failed` were taken back, or a control was put back as the file holds it:
    /// the form must not read as something else than what is stored unless that is pending.
    pub(crate) fn recovered(&self, failed: &[SaveId], error: &str) {
        let Some(runtime) = self.host() else { return };
        let ui = runtime.ui().clone();
        // A form that is being replaced is loaded from the store anyway.
        if !self.shows_filled(&ui) {
            return;
        }
        let layers = runtime.layers().clone();
        let retried = match self.0.draft.borrow().as_ref() {
            Some(Draft::Retry { form, .. }) => Some(form.clone()),
            // Pending or unfinished: the user's own, over whatever is stored.
            Some(_) => return,
            None => None,
        };
        if let Some(form) = retried {
            // The store changed under it by putting back what failed, not by the user.
            self.0.draft.borrow_mut().take();
            if !form.is_noop(&layers.borrow()) {
                self.keep_unsaved(form, error.to_owned());
            }
            return;
        }
        match ui.read_form(&layers) {
            Reading::Complete(form) => {
                // The failed edit as it was sent: a "None" chosen over nothing reads here as
                // no edit at all.
                let failed_edit = self
                    .0
                    .sent
                    .borrow()
                    .iter()
                    .find(|(id, sent)| failed.contains(id) && sent.says_the_same(&form))
                    .map(|(_, sent)| sent.clone());
                if failed_edit
                    .as_ref()
                    .unwrap_or(&form)
                    .is_noop(&layers.borrow())
                {
                    return;
                }
                match failed_edit {
                    Some(edit) => self.keep_unsaved(edit, error.to_owned()),
                    None => ui.load_selected_binding(&layers),
                }
            }
            Reading::Unaddressed => {}
            Reading::Incomplete(..) => ui.load_selected_binding(&layers),
        }
    }

    fn fail(&self, message: &str) {
        self.say(Tone::Error, message);
        if let Some(runtime) = self.host() {
            runtime.ui().error(message);
        }
    }

    /// Add one write to the history: a new step, or the continuation of the step of the burst of
    /// typing it belongs to. `location` is the weather location before the write.
    fn record(
        &self,
        edit: ControlEdit,
        location: Option<String>,
        id: SaveId,
        typing: Option<Subject>,
    ) {
        self.0.text_burst.borrow_mut().take();
        // A burst joins only the step it wrote to last, never an earlier one that is the
        // latest again because a failed write took that away.
        let burst = self
            .0
            .burst
            .borrow_mut()
            .take()
            .filter(|(subject, _)| Some(subject) == typing.as_ref())
            .map(|(_, step)| step);
        let mut written = burst;
        let left = self.location();
        // A write that only moved the weather location is a step as well.
        if edit.changed() || location != left {
            let write = Write {
                id,
                after: edit.after.clone(),
                location: left,
            };
            let mut steps = self.0.steps.borrow_mut();
            let last = steps.len().checked_sub(1);
            let unjoined = match last.and_then(|last| steps.get_mut(last)) {
                Some(Step {
                    id: step,
                    change: Change::Binding(change),
                    removal: false,
                }) if Some(*step) == burst && change.location_left() == location.as_ref() => {
                    match change.edit.then(&edit) {
                        Some(joined) => {
                            change.edit = joined;
                            change.writes.push(write);
                            None
                        }
                        None => Some(write),
                    }
                }
                _ => Some(write),
            };
            if let Some(write) = unjoined {
                let step = self.step_id();
                steps.push(Step {
                    id: step,
                    change: Change::Binding(Box::new(BindingChange {
                        edit,
                        location,
                        writes: vec![write],
                    })),
                    removal: false,
                });
                written = Some(step);
                self.0.announce.borrow_mut().push(id);
            }
        }
        *self.0.burst.borrow_mut() = typing.zip(written);
        self.update_undo();
    }

    /// The weather location of the session's model now.
    fn location(&self) -> Option<String> {
        self.host()
            .and_then(|runtime| sdeck_plus::info::load_location(runtime.layers().borrow().root()))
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
            // Such an edit leaves the weather location as it is.
            let location = self.location();
            self.0.steps.borrow_mut().push(Step {
                id: step,
                change: Change::Binding(Box::new(BindingChange {
                    writes: vec![Write {
                        id,
                        after: edit.after.clone(),
                        location: location.clone(),
                    }],
                    location,
                    edit,
                })),
                removal,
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
        self.commit_ready_text(true);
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
                self.commit(
                    Form {
                        explicit_none,
                        ..form
                    },
                    false,
                );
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
        // A button text that cannot be written does not stop the action from running.
        match self.flush_each().0 {
            Flush::Held => Err(self
                .host()
                .map(|runtime| runtime.ui().status.text().to_string())
                .unwrap_or_default()),
            Flush::Dropped => Err(self.0.status.text().to_string()),
            Flush::Nothing | Flush::Saved => Ok(()),
        }
    }

    /// An edit whose write failed is given up, and the form shows what is stored again.
    fn forget_failed(&self) {
        let text = {
            let mut text = self.0.text.borrow_mut();
            match text.take() {
                Some(typed) if typed.failed.is_some() => Some(typed.draft),
                other => {
                    *text = other;
                    None
                }
            }
        };
        if let Some(draft) = text {
            self.show_stored_text(&draft);
        }
        let failed = matches!(&*self.0.draft.borrow(), Some(Draft::Retry { .. }));
        if !failed {
            return;
        }
        self.0.draft.borrow_mut().take();
        if let Some(runtime) = self.host() {
            let layers = runtime.layers().clone();
            runtime.ui().load_selected_binding(&layers);
        }
    }

    /// Take back the last saved edit, if its control still holds what the edit left.
    pub(crate) fn undo(&self) {
        // An edit whose write failed was never saved: it is given up, not saved and undone.
        self.forget_failed();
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
            Change::Binding(_) => self.undo_binding(&runtime, step, index, latest),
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
        let Change::Binding(change) = &step.change else {
            return;
        };
        let edit = &change.edit;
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
        let location = change.location_change();
        let moved = Cell::new(false);
        let unwritten = Cell::new(false);
        let committed = runtime.commit_recorded_edit(&page, control, number, |store| {
            let root = store.root().to_path_buf();
            if let Some((_, left)) = &location {
                if sdeck_plus::info::load_location(&root) != *left {
                    moved.set(true);
                    return Err(io::ErrorKind::AlreadyExists.into());
                }
            }
            store
                .restore_control(&edit.before, &edit.after)
                .map_err(|error| match error {
                    RestoreError::Conflict => {
                        io::Error::new(io::ErrorKind::AlreadyExists, error.to_string())
                    }
                    RestoreError::Invalid(error) => error,
                })?;
            let Some((before, _)) = &location else {
                return Ok(());
            };
            match before {
                Some(before) => sdeck_plus::info::save_location(&root, before),
                None => sdeck_plus::info::clear_location(&root),
            }
            .map_err(|error| {
                unwritten.set(true);
                io::Error::new(
                    error.kind(),
                    format!("the weather location was not put back: {error}"),
                )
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
            // Writing failed; the step stays on offer.
            Err(CommitError::Invalid(error)) if unwritten.get() => {
                self.0.steps.borrow_mut().insert(index, step);
                self.update_undo();
                self.fail(&format!("Could not undo: {error}"));
            }
            Err(CommitError::Invalid(error)) => {
                let conflict = error.kind() == io::ErrorKind::AlreadyExists;
                let message = match (conflict, step.removal) {
                    (true, _) if moved.get() => {
                        "Cannot undo: the weather location was changed after that edit.".to_owned()
                    }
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
                self.keep_failed_text_shown();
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
        self.0.sent.borrow_mut().clear();
        self.0.withdrawn.borrow_mut().clear();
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
            .is_some_and(|typed| gone(&typed.draft.layer));
        if text_gone {
            self.0.text.borrow_mut().take();
        }
        self.0
            .held
            .borrow_mut()
            .retain(|held| !matches!(held, Held::Text(held) if gone(&held.draft.layer)));
        self.end_burst();
        self.0.steps.borrow_mut().retain(|step| !concerns(step));
        self.0
            .undoing
            .borrow_mut()
            .retain(|(_, step)| !concerns(step));
        self.0.withdrawn.borrow_mut().retain(|taken| {
            removed
                .iter()
                .all(|layer| taken.before.owner() != layer && taken.write.after.owner() != layer)
        });
        self.0
            .sent
            .borrow_mut()
            .retain(|(_, form)| !gone(&form.subject.layer));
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
        // The closing write settled, or the app took what the file holds: what was taken back
        // is history now.
        if matches!(
            report.outcome,
            SaveOutcome::Settled | SaveOutcome::DiskRefuses | SaveOutcome::DiskBehind
        ) {
            self.0.withdrawn.borrow_mut().clear();
        }
        if failed {
            let failures: Vec<SaveId> = report
                .id
                .iter()
                .chain(&report.rolled_back)
                .copied()
                .collect();
            if let Some(id) = report.id {
                self.0
                    .announce
                    .borrow_mut()
                    .retain(|announced| *announced != id);
            }
            self.rolled_back(&report.rolled_back);
            let error = report.result.as_ref().err().cloned().unwrap_or_default();
            self.recovered(&failures, &error);
        }
        // The editor's own copy of the result; the window shows the toast and the line below.
        ui.status.set_text(&message);
        ui::feedback(&ui.status, failed);
        if failed {
            self.say(Tone::Error, &message);
            ui.toast.show(&message, true);
            return;
        }
        // The disk holds everything up to this write: what was undone before it stays so.
        if let Some(id) = report.id {
            self.0.undoing.borrow_mut().retain(|(undo, _)| *undo > id);
        }
        if report.outcome == SaveOutcome::Settled {
            // Everything failed writes left out is on the disk now.
            if self.nothing_waits() {
                self.say_saved();
            }
            ui.toast.show_background(&message, false);
            return;
        }
        // Another edit was typed meanwhile: the line keeps saying so.
        if self.nothing_waits() {
            self.say_saved();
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

    /// Failed writes were taken back, newest first: each step goes back to what the writes that
    /// stayed left, and goes with its last one. An undo taken back can be undone again.
    pub(crate) fn rolled_back(&self, writes: &[SaveId]) {
        for &id in writes {
            let undone = {
                let mut undoing = self.0.undoing.borrow_mut();
                undoing
                    .iter()
                    .position(|(undo, _)| *undo == id)
                    .map(|at| undoing.remove(at).1)
            };
            let mut steps = self.0.steps.borrow_mut();
            if let Some(step) = undone {
                // Back where it was: edits made since it was taken back stay the latest.
                let at = place_of(&steps, step.id);
                steps.insert(at, step);
                continue;
            }
            let found = steps.iter().position(|step| step.carries(id));
            let Some(index) = found else { continue };
            let Some(step) = steps.get_mut(index) else {
                continue;
            };
            let (name, removal) = (step.id, step.removal);
            let Some(change) = step.binding_mut() else {
                continue;
            };
            if let Some(at) = change.writes.iter().position(|write| write.id == id) {
                let mut withdrawn = self.0.withdrawn.borrow_mut();
                withdrawn.push(Withdrawn {
                    step: name,
                    before: change.edit.before.clone(),
                    removal,
                    write: change.writes.remove(at),
                });
                if withdrawn.len() > HISTORY_LIMIT {
                    withdrawn.remove(0);
                }
            }
            match change.writes.last() {
                Some(last) => change.edit.after = last.after.clone(),
                None => {
                    steps.remove(index);
                }
            }
        }
        self.update_undo();
    }

    /// The disk refuses, and the app now shows the controls `disk` as the file holds them: the
    /// history follows. A step the file does not hold goes; a write taken back that the file
    /// holds all the same, carried there by another write, can be undone again.
    pub(crate) fn taken_from_disk(&self, disk: &[ControlSnapshot]) {
        let location = self.location();
        {
            let mut steps = self.0.steps.borrow_mut();
            let mut withdrawn = self.0.withdrawn.borrow_mut();
            for disk in disk {
                let same = |other: &ControlSnapshot| {
                    other.owner() == disk.owner()
                        && other.control() == disk.control()
                        && other.number() == disk.number()
                };
                loop {
                    // The latest step of the control, and whether the file holds what it left.
                    let newest = steps
                        .iter()
                        .enumerate()
                        .filter_map(|(at, step)| {
                            let after = &step.binding()?.edit.after;
                            same(after).then(|| (at, after.holds_the_same(disk)))
                        })
                        .last();
                    if newest.is_some_and(|(_, held)| held) {
                        break;
                    }
                    let carried = withdrawn
                        .iter()
                        .filter(|taken| taken.write.after.holds_the_same(disk))
                        .map(|taken| taken.write.id)
                        .max();
                    if let Some(last) = carried {
                        // It and the writes of the control before it happened after all.
                        let (mut back, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut *withdrawn)
                            .into_iter()
                            .partition(|taken| same(&taken.write.after) && taken.write.id <= last);
                        *withdrawn = rest;
                        back.sort_by_key(|taken| taken.write.id);
                        for taken in back {
                            restore_withdrawn(&mut steps, taken, &location);
                        }
                        break;
                    }
                    let Some((at, _)) = newest else { break };
                    steps.remove(at);
                }
            }
        }
        self.update_undo();
    }
}

/// Put a write that was taken back into the history again. The weather location was put back
/// with it, so it claims no change of it.
fn restore_withdrawn(steps: &mut UndoHistory<Step>, taken: Withdrawn, location: &Option<String>) {
    let mut write = taken.write;
    let found = steps.iter().position(|step| step.id == taken.step);
    if let Some(change) = found
        .and_then(|at| steps.get_mut(at))
        .and_then(Step::binding_mut)
    {
        write.location = change.location_left().cloned();
        change.edit.after = write.after.clone();
        change.writes.push(write);
        return;
    }
    write.location.clone_from(location);
    let at = place_of(steps, taken.step);
    steps.insert(
        at,
        Step {
            id: taken.step,
            change: Change::Binding(Box::new(BindingChange {
                edit: ControlEdit {
                    before: taken.before,
                    after: write.after.clone(),
                },
                location: location.clone(),
                writes: vec![write],
            })),
            removal: taken.removal,
        },
    );
}

/// What the line under the form says of an edit held back by `refusal`. After an import that
/// cannot be read back it is never saved.
fn held_notice(refusal: SaveRefusal) -> String {
    let wait = match refusal {
        SaveRefusal::RestartNeeded => return refusal.message().to_owned(),
        SaveRefusal::Importing => "an import is running",
        SaveRefusal::SwappingKeys | SaveRefusal::WorkerUnavailable => "a key swap is running",
    };
    format!("Not saved yet: {wait}. Your edit saves when it ends.")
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
