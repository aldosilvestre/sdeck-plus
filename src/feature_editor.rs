//! Native, typed fields for the extended action family.
use gtk::{prelude::*, Box as GtkBox, CheckButton, Entry, Label, Orientation, TextView};
use sdeck_plus::{
    binding_icons::BindingIcon,
    desktop_actions::{
        text_segments, DesktopAction, MediaCommand, ScrollDirection, TextKey, TextSegment,
        VolumeDirection, DEFAULT_VOLUME_STEP,
    },
    device_control::DeviceAction,
    features::{FeatureAction, TouchscreenAction},
    obs::{ObsAction, ObsMediaCommand, DEFAULT_INPUT_VOLUME_STEP_DB},
    organization::NavigationAction,
};
use std::{
    cell::{Cell, RefCell},
    ops::Deref,
    rc::Rc,
};

mod audio_output;
pub(crate) mod choice;
use crate::{autosave::EditKind, feature_runtime::obs_sources::ObsSourcePicker};
use choice::Choice;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::examples;

#[derive(Clone)]
pub(crate) struct FeatureEditor(Rc<EditorWidgets>);

pub(crate) struct EditorWidgets {
    pub(crate) root: GtkBox,
    selectors: GtkBox,
    category: gtk::DropDown,
    action: gtk::DropDown,
    first: Entry,
    second: Entry,
    text: TextView,
    /// Type text: one button per key, inserting its token at the cursor (`TextKey::ALL` order).
    text_keys: Vec<gtk::Button>,
    /// Type text: what the text types, keys as symbols ("Types: aldo ⇥ mi-clave ⏎").
    text_preview: Label,
    number: Entry,
    /// Whether `number` currently holds a volume step rather than another numeric field.
    volume_mode: Cell<Option<u8>>,
    direction: gtk::DropDown,
    /// OBS media command, in `ObsMediaCommand::ALL` order.
    media: gtk::DropDown,
    /// The OBS audio source of the mute and volume actions, chosen from what OBS lists. A
    /// multi action step has no OBS settings to ask, so its form keeps the typed name.
    obs_source: ObsSourcePicker,
    flag: CheckButton,
    first_row: GtkBox,
    second_row: GtkBox,
    text_row: GtkBox,
    number_row: GtkBox,
    direction_row: GtkBox,
    media_row: GtkBox,
    flag_row: GtkBox,
    first_label: Label,
    second_label: Label,
    number_label: Label,
    description: Label,
    action_icon: gtk::DrawingArea,
    browse_file: gtk::Button,
    browse_folder: gtk::Button,
    generation: Cell<u64>,
    touchscreen: Cell<bool>,
    /// A key takes its action from the catalog, so the pickers stay hidden.
    pickers_hidden: Cell<bool>,
    /// Play audio edits its sound directly and has no pickers either.
    direct_sound: Cell<bool>,
    picker: RefCell<Option<gtk::FileChooserNative>>,
    audio_output: audio_output::OutputPicker,
    audio_input: audio_output::OutputPicker,
    /// Multi action runs only from a key press or a key hold.
    key_trigger: Cell<bool>,
    /// The step form of a multi action offers no Multi, timers or touchscreen pages.
    step_form: bool,
    /// The steps of a multi action; the step form itself has none.
    steps: Option<crate::multi_editor::StepList>,
}

impl Deref for FeatureEditor {
    type Target = EditorWidgets;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for EditorWidgets {
    fn drop(&mut self) {
        if let Some(picker) = self.picker.get_mut().take() {
            picker.destroy();
        }
    }
}

/// A widget of the editor that holds part of the action.
enum FieldWidget<'a> {
    Typed(&'a Entry),
    Block(&'a TextView),
    Picked(&'a gtk::DropDown),
    Checked(&'a CheckButton),
    Steps(&'a crate::multi_editor::StepList),
    Source(&'a ObsSourcePicker),
    Device(&'a audio_output::OutputPicker),
}

impl EditorWidgets {
    /// Every widget that holds part of the action, listed once: [`FeatureEditor::connect_edited`]
    /// reports each one's edits and [`FeatureEditor::snapshot`] reads each one, so none can be
    /// reached by one and missed by the other. Every field of the editor is named here: a new
    /// one does not compile until it is listed or set aside on purpose.
    fn inputs(&self) -> Vec<FieldWidget<'_>> {
        use FieldWidget::{Block, Checked, Device, Picked, Source, Steps, Typed};
        let Self {
            category,
            action,
            first,
            second,
            text,
            number,
            direction,
            media,
            obs_source,
            flag,
            audio_output,
            audio_input,
            steps,
            // Captions, rows and containers; the Insert key and Browse buttons, which change a
            // field listed above; and what the editor keeps for itself.
            root: _,
            selectors: _,
            text_keys: _,
            text_preview: _,
            volume_mode: _,
            first_row: _,
            second_row: _,
            text_row: _,
            number_row: _,
            direction_row: _,
            media_row: _,
            flag_row: _,
            first_label: _,
            second_label: _,
            number_label: _,
            description: _,
            action_icon: _,
            browse_file: _,
            browse_folder: _,
            generation: _,
            touchscreen: _,
            pickers_hidden: _,
            direct_sound: _,
            picker: _,
            key_trigger: _,
            step_form: _,
        } = self;
        let mut inputs = vec![
            Picked(category),
            Picked(action),
            Typed(first),
            Typed(second),
            Block(text),
            Typed(number),
            Picked(direction),
            Picked(media),
            Checked(flag),
            Source(obs_source),
            Device(audio_output),
            Device(audio_input),
        ];
        inputs.extend(steps.iter().map(Steps));
        inputs
    }
}

/// The caption of a key's Insert key button and the key's spoken name.
fn text_key_caption(key: TextKey) -> (&'static str, &'static str) {
    match key {
        TextKey::Enter => ("Enter", "Enter"),
        TextKey::Tab => ("Tab", "Tab"),
        TextKey::Escape => ("Esc", "Escape"),
        TextKey::Up => ("↑", "Up arrow"),
        TextKey::Down => ("↓", "Down arrow"),
        TextKey::Left => ("←", "Left arrow"),
        TextKey::Right => ("→", "Right arrow"),
    }
}

/// The "Insert key:" row under the Type text field: one compact button per key, in two linked
/// groups (Enter, Tab and Esc, then the arrows under them) so the row fits the narrow step panel.
fn text_key_row() -> (gtk::Grid, Vec<gtk::Button>) {
    let row = gtk::Grid::builder()
        .column_spacing(8)
        .row_spacing(4)
        .accessible_role(gtk::AccessibleRole::Group)
        .build();
    let label = Label::new(Some("Insert key:"));
    label.add_css_class("muted");
    label.set_xalign(0.0);
    row.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
    row.attach(&label, 0, 0, 1, 1);
    let groups = [0, 1].map(|line| {
        let group = GtkBox::new(Orientation::Horizontal, 0);
        group.add_css_class("linked");
        group.add_css_class("text-keys");
        group.set_halign(gtk::Align::Start);
        row.attach(&group, 1, line, 1, 1);
        group
    });
    let buttons = TextKey::ALL
        .into_iter()
        .map(|key| {
            let (caption, name) = text_key_caption(key);
            let button = gtk::Button::with_label(caption);
            button.set_tooltip_text(Some(&format!(
                "Insert {}\nPresses {name} at this point of the text.",
                key.token()
            )));
            button.update_property(&[gtk::accessible::Property::Label(&format!(
                "Insert {name} key"
            ))]);
            let line = match key {
                TextKey::Up | TextKey::Down | TextKey::Left | TextKey::Right => 1,
                _ => 0,
            };
            groups[line].append(&button);
            button
        })
        .collect();
    (row, buttons)
}

/// What a Type text value types, for the line under its field: text as written, keys as
/// symbols, a final ⏎ for Press Enter after text ("Types: aldo ⇥ mi-clave ⏎"). Empty when it
/// types nothing.
pub(crate) fn typed_preview(value: &str, enter: bool) -> String {
    let mut parts: Vec<String> = text_segments(value)
        .into_iter()
        .map(|segment| match segment {
            TextSegment::Text(text) => text,
            TextSegment::Key(key) => key.symbol().to_owned(),
        })
        .collect();
    if enter {
        parts.push(TextKey::Enter.symbol().to_owned());
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("Types: {}", parts.join(" "))
    }
}

fn field(label: &str, widget: &impl IsA<gtk::Widget>) -> (GtkBox, Label) {
    let row = GtkBox::new(Orientation::Vertical, 4);
    let label = Label::new(Some(label));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_mnemonic_widget(Some(widget));
    widget
        .as_ref()
        .update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
    row.append(&label);
    row.append(widget);
    (row, label)
}

impl FeatureEditor {
    pub(crate) fn new() -> Self {
        Self::build(false)
    }

    /// The More actions form of a multi action step: without Multi action, Start timer,
    /// Cancel timer and the touchscreen page actions.
    pub(crate) fn for_steps() -> Self {
        Self::build(true)
    }

    fn build(step_form: bool) -> Self {
        let root = GtkBox::new(Orientation::Vertical, 12);
        let category =
            gtk::DropDown::from_strings(&["System", "Multimedia", "Organization", "Device", "OBS"]);
        let action = gtk::DropDown::new(None::<gtk::StringList>, gtk::Expression::NONE);
        let pickers = GtkBox::new(Orientation::Vertical, 12);
        pickers.append(&field("Category", &category).0);
        pickers.append(&field("Action", &action).0);
        root.append(&pickers);
        let guidance = GtkBox::new(Orientation::Horizontal, 8);
        crate::binding_icon::icon_dropdown(&category, Choice::category_icon);
        let action_icon = crate::binding_icon::binding_icon(BindingIcon::Generic);
        action_icon.set_content_width(20);
        action_icon.set_content_height(20);
        action_icon.set_valign(gtk::Align::Start);
        let description = crate::ui::helper("");
        guidance.append(&action_icon);
        guidance.append(&description);
        root.append(&guidance);
        let steps = (!step_form).then(crate::multi_editor::StepList::new);
        if let Some(steps) = &steps {
            steps.root().set_visible(false);
            root.append(steps.root());
        }
        let first = Entry::builder().hexpand(true).width_chars(12).build();
        let second = Entry::builder().hexpand(true).width_chars(12).build();
        let text = TextView::new();
        text.set_wrap_mode(gtk::WrapMode::WordChar);
        let scroller = gtk::ScrolledWindow::builder()
            .min_content_height(60)
            .child(&text)
            .build();
        let number = Entry::builder().width_chars(8).build();
        let direction = gtk::DropDown::from_strings(&["Up", "Down", "Left", "Right"]);
        let media =
            gtk::DropDown::from_strings(&["Play / pause", "Restart", "Stop", "Next", "Previous"]);
        let flag = CheckButton::new();
        let (first_row, first_label) = field("", &first);
        let browse_file = crate::ui::button("document-open-symbolic", "Choose file...");
        let browse_folder = crate::ui::button("folder-open-symbolic", "Choose folder...");
        let browse = GtkBox::new(Orientation::Vertical, 8);
        browse_file.set_halign(gtk::Align::Start);
        browse_folder.set_halign(gtk::Align::Start);
        browse.append(&browse_file);
        browse.append(&browse_folder);
        first_row.append(&browse);
        let (second_row, second_label) = field("", &second);
        let (text_row, text_label) = field("Text", &scroller);
        text_label.set_mnemonic_widget(Some(&text));
        text.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
            text_label.upcast_ref()
        ])]);
        let (text_key_row, text_keys) = text_key_row();
        text_row.append(&text_key_row);
        let text_preview = Label::new(None);
        text_preview.add_css_class("muted");
        text_preview.set_xalign(0.0);
        text_preview.set_wrap(true);
        text_preview.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        text_preview.set_max_width_chars(38);
        text_preview.set_lines(3);
        text_preview.set_ellipsize(gtk::pango::EllipsizeMode::End);
        text_preview.set_visible(false);
        text_row.append(&text_preview);
        text_row.append(&crate::ui::helper(
            "Enter the text to type, including any line breaks. Keys in braces, such as {Tab} or {Enter}, are pressed there; {{ types {.",
        ));
        let (number_row, number_label) = field("", &number);
        let (direction_row, _) = field("Direction", &direction);
        let (media_row, _) = field("Playback", &media);
        let (flag_row, _) = field("Options", &flag);
        let obs_source = ObsSourcePicker::new();
        let audio_output = audio_output::OutputPicker::new(audio_output::Kind::Output);
        let audio_input = audio_output::OutputPicker::new(audio_output::Kind::Input);
        for row in [
            &first_row,
            &second_row,
            &text_row,
            &number_row,
            &direction_row,
            &media_row,
            &flag_row,
        ] {
            root.append(row);
        }
        root.append(obs_source.row());
        root.append(audio_output.root());
        root.append(audio_input.root());
        let editor = Self(Rc::new(EditorWidgets {
            root,
            selectors: pickers,
            category,
            action,
            first,
            second,
            text,
            text_keys,
            text_preview,
            number,
            volume_mode: Cell::new(None),
            direction,
            media,
            obs_source,
            flag,
            first_row,
            second_row,
            text_row,
            number_row,
            direction_row,
            media_row,
            flag_row,
            first_label,
            second_label,
            number_label,
            description,
            action_icon,
            browse_file,
            browse_folder,
            generation: Cell::new(0),
            touchscreen: Cell::new(false),
            pickers_hidden: Cell::new(false),
            direct_sound: Cell::new(false),
            picker: RefCell::new(None),
            audio_output,
            audio_input,
            key_trigger: Cell::new(true),
            step_form,
            steps,
        }));
        editor.show_action_icons();
        editor.refresh_choices();
        let weak = Rc::downgrade(&editor.0);
        editor.category.connect_selected_notify(move |_| {
            if let Some(editor) = weak.upgrade() {
                Self(editor).refresh_choices();
            }
        });
        let weak = Rc::downgrade(&editor.0);
        editor.action.connect_selected_notify(move |_| {
            if let Some(editor) = weak.upgrade() {
                Self(editor).update_fields();
            }
        });
        for (key, button) in TextKey::ALL.into_iter().zip(&editor.text_keys) {
            let weak = Rc::downgrade(&editor.0);
            button.connect_clicked(move |_| {
                if let Some(editor) = weak.upgrade() {
                    Self(editor).insert_text_key(key);
                }
            });
        }
        let weak = Rc::downgrade(&editor.0);
        editor.text.buffer().connect_changed(move |_| {
            if let Some(editor) = weak.upgrade() {
                Self(editor).update_text_preview();
            }
        });
        let weak = Rc::downgrade(&editor.0);
        editor.flag.connect_toggled(move |_| {
            if let Some(editor) = weak.upgrade() {
                Self(editor).update_text_preview();
            }
        });
        for (button, action) in [
            (&editor.browse_file, gtk::FileChooserAction::Open),
            (&editor.browse_folder, gtk::FileChooserAction::SelectFolder),
        ] {
            let weak = Rc::downgrade(&editor.0);
            button.connect_clicked(move |_| {
                if let Some(editor) = weak.upgrade() {
                    Self(editor).open_picker(action);
                }
            });
        }
        editor.reset();
        editor
    }

    /// Insert `key`'s token at the Type text cursor, replacing any selection, as typing would.
    fn insert_text_key(&self, key: TextKey) {
        let buffer = self.text.buffer();
        buffer.begin_user_action();
        buffer.delete_selection(true, true);
        buffer.insert_at_cursor(key.token());
        buffer.end_user_action();
        self.text.grab_focus();
        self.text.scroll_mark_onscreen(&buffer.get_insert());
    }

    fn update_text_preview(&self) {
        let buffer = self.text.buffer();
        let preview = typed_preview(
            &buffer.text(&buffer.start_iter(), &buffer.end_iter(), false),
            self.flag.is_active(),
        );
        // Three lines at most: the full preview stays available as the tooltip.
        self.text_preview
            .set_tooltip_text((!preview.is_empty()).then_some(preview.as_str()));
        self.text_preview.set_text(&preview);
        self.text_preview.set_visible(!preview.is_empty());
    }

    /// The OBS audio source dropdown of the mute and volume actions; the editor of a multi
    /// action step never shows it.
    pub(crate) fn obs_source(&self) -> &ObsSourcePicker {
        &self.obs_source
    }

    /// Whether `choice` takes its OBS source from the dropdown rather than a typed name.
    fn picks_obs_source(&self, choice: Choice) -> bool {
        !self.step_form
            && matches!(
                choice,
                Choice::ObsMute | Choice::ObsInputVolumeUp | Choice::ObsInputVolumeDown
            )
    }

    /// The OBS input a mute or volume action names: the dropdown's source, or the typed name
    /// where the form has no dropdown.
    fn obs_input(&self, typed: String) -> Result<String, String> {
        if self.step_form {
            return Ok(typed);
        }
        match self.obs_source.chosen() {
            input if input.is_empty() => Err("Choose an OBS audio source.".into()),
            input => Ok(input),
        }
    }

    fn choices(&self) -> impl Iterator<Item = Choice> {
        self.choices_in(self.category.selected())
    }

    /// The actions offered in `category` for the edited control.
    fn choices_in(&self, category: u32) -> impl Iterator<Item = Choice> {
        let touchscreen = self.touchscreen.get() && !self.step_form;
        let step_form = self.step_form;
        // The step form has no step list, so it never offers a nested multi action.
        let multi = self.key_trigger.get() && self.steps.is_some();
        Choice::ALL.into_iter().filter(move |choice| {
            choice.category() == category
                && (touchscreen
                    || !matches!(
                        choice,
                        Choice::NextTouchscreenPage | Choice::PreviousTouchscreenPage
                    ))
                && (multi || *choice != Choice::Multi)
                && !(step_form && matches!(choice, Choice::Timer | Choice::CancelTimer))
        })
    }

    /// The step list of a multi action; the step form has none.
    #[allow(dead_code)] // tests and captures reach the list through it
    pub(crate) fn steps(&self) -> Option<&crate::multi_editor::StepList> {
        self.steps.as_ref()
    }

    /// Lets the step dialog offer the store's pages and the installed plugins.
    pub(crate) fn set_step_context(
        &self,
        layers: &Rc<RefCell<sdeck_plus::layers::LayerStore>>,
        plugins: &crate::plugin_ui::PluginHub,
    ) {
        if let Some(steps) = &self.steps {
            steps.set_context(layers, plugins);
        }
    }

    /// Whether the edited event is a key press or a key hold, the only ones a multi action runs
    /// from.
    pub(crate) fn set_key_trigger(&self, key: bool) {
        if self.key_trigger.replace(key) != key {
            self.refresh_choices();
        }
    }

    /// The icon of the selected feature action, if one is selected.
    pub(crate) fn selected_icon(&self) -> Option<BindingIcon> {
        self.choice().ok().map(Choice::binding_icon)
    }

    pub(crate) fn selected_label(&self) -> Option<&'static str> {
        self.choice().ok().map(Choice::label)
    }

    fn choice(&self) -> Result<Choice, String> {
        let selected =
            usize::try_from(self.action.selected()).map_err(|error| error.to_string())?;
        self.choices()
            .nth(selected)
            .ok_or_else(|| "Select a feature action.".into())
    }

    pub(crate) fn set_touchscreen(&self, touchscreen: bool) {
        if self.touchscreen.replace(touchscreen) != touchscreen {
            self.refresh_choices();
        }
    }

    fn refresh_choices(&self) {
        let labels: Vec<_> = self.choices().map(Choice::label).collect();
        crate::set_choices(&self.action, &labels);
        self.action.set_selected(0);
        self.update_fields();
    }

    fn invalidate_picker(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
        if let Some(picker) = self.picker.borrow_mut().take() {
            picker.destroy();
        }
    }

    fn apply_picker_path(&self, generation: u64, path: &std::path::Path) {
        if self.generation.get() == generation && path.is_absolute() {
            self.first.set_text(&path.to_string_lossy());
        }
    }

    fn create_picker(&self, action: gtk::FileChooserAction) -> gtk::FileChooserNative {
        self.invalidate_picker();
        let parent = self
            .root
            .root()
            .and_then(|root| root.downcast::<gtk::Window>().ok());
        let picker = gtk::FileChooserNative::new(
            Some(if action == gtk::FileChooserAction::SelectFolder {
                "Choose folder"
            } else {
                "Choose file"
            }),
            parent.as_ref(),
            action,
            Some("Choose"),
            Some("Cancel"),
        );
        picker.set_modal(true);
        if self.choice() == Ok(Choice::PlayAudio) {
            let filter = gtk::FileFilter::new();
            filter.set_name(Some("Audio files"));
            filter.add_mime_type("audio/*");
            for extension in [
                "wav", "mp3", "ogg", "flac", "m4a", "aac", "opus", "aiff", "wma",
            ] {
                filter.add_pattern(&format!("*.{extension}"));
                filter.add_pattern(&format!("*.{}", extension.to_uppercase()));
            }
            picker.add_filter(&filter);
            let all = gtk::FileFilter::new();
            all.set_name(Some("All files"));
            all.add_pattern("*");
            picker.add_filter(&all);
        }
        let generation = self.generation.get();
        let weak = Rc::downgrade(&self.0);
        picker.connect_response(move |picker, response| {
            if let Some(editor) = weak.upgrade() {
                let editor = Self(editor);
                if response == gtk::ResponseType::Accept {
                    if let Some(path) = picker.file().and_then(|file| file.path()) {
                        editor.apply_picker_path(generation, &path);
                    }
                }
                if editor.picker.borrow().as_ref() == Some(picker) {
                    editor.picker.borrow_mut().take();
                }
            }
            picker.destroy();
        });
        self.picker.replace(Some(picker.clone()));
        picker
    }

    fn open_picker(&self, action: gtk::FileChooserAction) {
        self.create_picker(action).show();
    }

    fn update_fields(&self) {
        self.invalidate_picker();
        self.browse_file.set_visible(false);
        self.browse_folder.set_visible(false);
        for row in [
            &self.first_row,
            &self.second_row,
            &self.text_row,
            &self.number_row,
            &self.direction_row,
            &self.media_row,
            &self.flag_row,
        ] {
            row.set_visible(false);
        }
        if let Some(steps) = &self.steps {
            steps.root().set_visible(false);
        }
        let Ok(choice) = self.choice() else {
            self.obs_source.row().set_visible(false);
            return;
        };
        // Shown or hidden once, so the dropdown's OBS worker is not restarted by every refresh.
        self.obs_source
            .row()
            .set_visible(self.picks_obs_source(choice));
        if let Some(steps) = &self.steps {
            // The step list replaces the fields.
            steps.root().set_visible(choice == Choice::Multi);
        }
        self.audio_output
            .root()
            .set_visible(choice == Choice::SetAudioOutput);
        self.audio_input
            .root()
            .set_visible(choice == Choice::SetAudioInput);
        self.description.set_text(choice.description());
        crate::binding_icon::set_binding_icon(&self.action_icon, choice.binding_icon());
        self.first.set_placeholder_text(Some(match choice {
            Choice::ShortcutToggle => "CTRL+A",
            Choice::Open => "/home/user/Documents/report.pdf",
            Choice::Website => "https://example.com",
            Choice::Close => "obs",
            Choice::PlayAudio => "/home/user/Music/track.ogg",
            Choice::OpenFolder => "Studio",
            Choice::Scene | Choice::Visibility => "Main scene",
            Choice::ObsMute | Choice::ObsInputVolumeUp | Choice::ObsInputVolumeDown => "Microphone",
            Choice::SceneCollection => "Gaming",
            Choice::ObsMedia => "Intro video",
            Choice::PreviewScene => "Main scene",
            Choice::ObsFilter => "Camera",
            Choice::ObsTransition => "Fade",
            _ => "",
        }));
        self.second.set_placeholder_text(Some(match choice {
            Choice::ShortcutToggle => "SUPER+D",
            Choice::ObsFilter => "Color correction",
            _ => "Camera",
        }));
        self.number.set_placeholder_text(Some(match choice {
            Choice::Scroll => "3",
            Choice::GoToPage => "2",
            Choice::Timer => "90",
            Choice::Brightness => "50",
            Choice::AdjustBrightness => "-5",
            Choice::VolumeUp
            | Choice::VolumeDown
            | Choice::InputVolumeUp
            | Choice::InputVolumeDown => "5",
            Choice::ObsInputVolumeUp | Choice::ObsInputVolumeDown => "2",
            _ => "",
        }));
        self.browse_file
            .set_visible(matches!(choice, Choice::Open | Choice::PlayAudio));
        self.browse_folder.set_visible(choice == Choice::Open);
        let first = match choice {
            Choice::ShortcutToggle => Some("First shortcut"),
            Choice::Open => Some("File or folder path"),
            Choice::Website => Some("Website URL"),
            Choice::Close => Some("Executable name"),
            Choice::PlayAudio => Some("Audio file path"),
            Choice::OpenFolder => Some("Folder name"),
            Choice::Scene | Choice::Visibility => Some("Scene name"),
            Choice::ObsMute | Choice::ObsInputVolumeUp | Choice::ObsInputVolumeDown
                if !self.picks_obs_source(choice) =>
            {
                Some("Input name")
            }
            Choice::SceneCollection => Some("Scene collection name"),
            Choice::ObsMedia => Some("Media source name"),
            Choice::PreviewScene => Some("Scene name"),
            Choice::ObsFilter => Some("Source name"),
            Choice::ObsTransition => Some("Transition name"),
            _ => None,
        };
        if let Some(label) = first {
            self.first_label.set_text(label);
            self.first_row.set_visible(true);
        }
        match choice {
            Choice::ShortcutToggle => {
                self.second_label.set_text("Second shortcut");
                self.second_row.set_visible(true);
            }
            Choice::Visibility => {
                self.second_label.set_text("Source name");
                self.second_row.set_visible(true);
                self.flag.set_label(Some("Visible"));
                self.flag_row.set_visible(true);
            }
            Choice::ObsFilter => {
                self.second_label.set_text("Filter name");
                self.second_row.set_visible(true);
            }
            Choice::Text => {
                self.text_row.set_visible(true);
                self.flag.set_label(Some("Press Enter after text"));
                self.flag_row.set_visible(true);
            }
            _ => {}
        }
        let numeric = match choice {
            Choice::Scroll => Some("Ticks (1–65535)"),
            Choice::GoToPage => Some("Page number (starts at 1)"),
            Choice::Timer => Some("Duration in seconds (1–86400)"),
            Choice::Brightness => Some("Brightness percent (0–100)"),
            Choice::AdjustBrightness => Some("Adjustment percent (signed)"),
            Choice::VolumeUp
            | Choice::VolumeDown
            | Choice::InputVolumeUp
            | Choice::InputVolumeDown => Some("Step (percent, 1–100)"),
            Choice::ObsInputVolumeUp | Choice::ObsInputVolumeDown => Some("Step (dB, 1–20)"),
            _ => None,
        };
        let step_default = match choice {
            Choice::VolumeUp
            | Choice::VolumeDown
            | Choice::InputVolumeUp
            | Choice::InputVolumeDown => Some(DEFAULT_VOLUME_STEP),
            Choice::ObsInputVolumeUp | Choice::ObsInputVolumeDown => {
                Some(DEFAULT_INPUT_VOLUME_STEP_DB)
            }
            _ => None,
        };
        if step_default != self.volume_mode.replace(step_default) {
            // The entry is shared by every numeric action; start from the new action's default.
            self.number.set_text(&step_default.unwrap_or(1).to_string());
        }
        if let Some(label) = numeric {
            self.number_label.set_text(label);
            self.number_row.set_visible(true);
        }
        self.direction_row.set_visible(choice == Choice::Scroll);
        self.media_row.set_visible(choice == Choice::ObsMedia);
    }

    /// Run `notify` with the selected action's icon whenever the selection
    /// may have changed. The editor is held weakly.
    pub(crate) fn connect_icon_changed(&self, notify: impl Fn(Option<BindingIcon>) + 'static) {
        let weak = Rc::downgrade(&self.0);
        let notify = Rc::new(notify);
        self.connect_changed(move || {
            if let Some(editor) = weak.upgrade() {
                notify(Self(editor).selected_icon());
            }
        });
    }

    /// Run `notify` whenever the user (or code) changes any editable field.
    pub(crate) fn connect_changed(&self, notify: impl Fn() + Clone + 'static) {
        self.connect_edited(move |_| notify());
    }

    /// [`Self::connect_changed`] that says how the field was edited: typing into a text field or
    /// a number, or choosing (a dropdown, the check box, a step, an OBS source).
    pub(crate) fn connect_edited(&self, notify: impl Fn(EditKind) + Clone + 'static) {
        for input in self.inputs() {
            let notify = notify.clone();
            match input {
                FieldWidget::Typed(entry) => {
                    entry.connect_changed(move |_| notify(EditKind::Text));
                }
                FieldWidget::Block(view) => {
                    view.buffer()
                        .connect_changed(move |_| notify(EditKind::Text));
                }
                FieldWidget::Picked(dropdown) => {
                    dropdown.connect_selected_notify(move |_| notify(EditKind::Choice));
                }
                FieldWidget::Checked(check) => {
                    check.connect_toggled(move |_| notify(EditKind::Choice));
                }
                FieldWidget::Steps(steps) => {
                    steps.connect_changed(move || notify(EditKind::Choice));
                }
                FieldWidget::Source(source) => {
                    source.connect_changed(move || notify(EditKind::Choice));
                }
                FieldWidget::Device(device) => {
                    device.connect_changed(move || notify(EditKind::Choice));
                }
            }
        }
    }

    /// Raw widget values, used to tell whether the editor differs from a saved state.
    pub(crate) fn snapshot(&self) -> String {
        self.inputs()
            .into_iter()
            .map(|input| match input {
                FieldWidget::Typed(entry) => entry.text().to_string(),
                FieldWidget::Block(view) => {
                    let buffer = view.buffer();
                    buffer
                        .text(&buffer.start_iter(), &buffer.end_iter(), false)
                        .to_string()
                }
                FieldWidget::Picked(dropdown) => dropdown.selected().to_string(),
                FieldWidget::Checked(check) => check.is_active().to_string(),
                FieldWidget::Steps(steps) => steps.snapshot(),
                FieldWidget::Source(source) => source.chosen(),
                FieldWidget::Device(device) => format!("{:?}", device.action()),
            })
            .collect::<Vec<_>>()
            .join("\u{1f}")
    }

    /// Start a fresh catalog draft using the same choices as the regular editor.
    pub(crate) fn select_catalog_choice(&self, choice: Choice) {
        self.reset();
        self.category.set_selected(choice.category());
        let offered = self.choices().position(|value| value == choice);
        if let Some(index) = offered {
            self.action.set_selected(index as u32);
        } else {
            // Not for this control: no action is offered, so none is selected and nothing can
            // be saved, and the guidance says why. (A list with rows always has one selected.)
            self.action.set_model(None::<&gtk::gio::ListModel>);
        }
        self.update_fields();
        if offered.is_none() {
            self.description.set_text(&format!(
                "{} runs only from a key press or a key hold. Choose another action for this control.",
                choice.label()
            ));
            crate::binding_icon::set_binding_icon(&self.action_icon, choice.binding_icon());
        }
    }

    pub(crate) fn reset(&self) {
        self.invalidate_picker();
        self.audio_output.select(None);
        self.audio_input.select(None);
        self.first.set_text("");
        self.second.set_text("");
        self.text.buffer().set_text("");
        self.number.set_text("1");
        self.volume_mode.set(None);
        self.direction.set_selected(0);
        self.media.set_selected(0);
        self.obs_source.choose("");
        self.flag.set_active(false);
        if let Some(steps) = &self.steps {
            steps.clear();
        }
        self.category.set_selected(0);
        self.action.set_selected(0);
        self.update_fields();
    }

    /// Hide Category and Action while a key is edited: the catalog chooses them.
    pub(crate) fn set_pickers_hidden(&self, hidden: bool) {
        if self.pickers_hidden.replace(hidden) != hidden {
            if hidden {
                // A list nobody sees needs no icon rows. They must go: each row ever built
                // keeps a handler on the drop-down (`icon_dropdown`), so every rewrite of the
                // list would cost more than the last.
                self.action.set_factory(None::<&gtk::ListItemFactory>);
                self.action.set_list_factory(None::<&gtk::ListItemFactory>);
            } else {
                self.show_action_icons();
            }
        }
        self.update_picker_visibility();
    }

    /// The Action list's rows, each with its action's icon.
    fn show_action_icons(&self) {
        let weak = Rc::downgrade(&self.0);
        crate::binding_icon::icon_dropdown(&self.action, move |position| {
            weak.upgrade()
                .and_then(|editor| Self(editor).choices().nth(position as usize))
                .map_or(BindingIcon::Generic, Choice::binding_icon)
        });
    }

    fn update_picker_visibility(&self) {
        self.selectors
            .set_visible(!self.direct_sound.get() && !self.pickers_hidden.get());
    }

    pub(crate) fn show_direct_sound(&self, direct: bool) {
        if direct && self.choice() != Ok(Choice::PlayAudio) {
            self.populate(&FeatureAction::Desktop(DesktopAction::PlayAudio {
                path: std::path::PathBuf::new(),
            }));
        }
        if self.selectors.is_visible() == direct {
            self.invalidate_picker();
        }
        self.direct_sound.set(direct);
        self.update_picker_visibility();
    }

    pub(crate) fn parse(&self) -> Result<FeatureAction, String> {
        let first = self.first.text().to_string();
        let second = self.second.text().to_string();
        let numeric = self.number.text();
        let invalid_number =
            |error: &dyn std::fmt::Display| format!("{}: {error}", self.number_label.text());
        let action = match self.choice()? {
            Choice::ShortcutToggle => {
                FeatureAction::Desktop(DesktopAction::ShortcutToggle { first, second })
            }
            Choice::Text => {
                let buffer = self.text.buffer();
                FeatureAction::Desktop(DesktopAction::Text {
                    value: buffer
                        .text(&buffer.start_iter(), &buffer.end_iter(), false)
                        .to_string(),
                    enter: self.flag.is_active(),
                })
            }
            Choice::Open => FeatureAction::Desktop(DesktopAction::Open { target: first }),
            Choice::Website => FeatureAction::Desktop(DesktopAction::Website { url: first }),
            Choice::Close => {
                FeatureAction::Desktop(DesktopAction::CloseApplication { executable: first })
            }
            Choice::PlayAudio => {
                FeatureAction::Desktop(DesktopAction::PlayAudio { path: first.into() })
            }
            Choice::StopAudio => FeatureAction::Desktop(DesktopAction::StopAudio),
            Choice::Scroll => FeatureAction::Desktop(DesktopAction::MouseScroll {
                direction: match self.direction.selected() {
                    0 => ScrollDirection::Up,
                    1 => ScrollDirection::Down,
                    2 => ScrollDirection::Left,
                    3 => ScrollDirection::Right,
                    _ => return Err("Select a scroll direction.".into()),
                },
                ticks: numeric.parse().map_err(|error| invalid_number(&error))?,
            }),
            Choice::PlayPause => {
                FeatureAction::Desktop(DesktopAction::Media(MediaCommand::PlayPause))
            }
            Choice::Stop => FeatureAction::Desktop(DesktopAction::Media(MediaCommand::Stop)),
            Choice::Next => FeatureAction::Desktop(DesktopAction::Media(MediaCommand::Next)),
            Choice::Previous => {
                FeatureAction::Desktop(DesktopAction::Media(MediaCommand::Previous))
            }
            Choice::VolumeUp => FeatureAction::Desktop(DesktopAction::volume(
                VolumeDirection::Up,
                numeric.parse().map_err(|error| invalid_number(&error))?,
            )),
            Choice::VolumeDown => FeatureAction::Desktop(DesktopAction::volume(
                VolumeDirection::Down,
                numeric.parse().map_err(|error| invalid_number(&error))?,
            )),
            Choice::Mute => FeatureAction::Desktop(DesktopAction::Media(MediaCommand::Mute)),
            Choice::InputVolumeUp => FeatureAction::Desktop(DesktopAction::InputVolumeStep {
                direction: VolumeDirection::Up,
                percent: numeric.parse().map_err(|error| invalid_number(&error))?,
            }),
            Choice::InputVolumeDown => FeatureAction::Desktop(DesktopAction::InputVolumeStep {
                direction: VolumeDirection::Down,
                percent: numeric.parse().map_err(|error| invalid_number(&error))?,
            }),
            Choice::InputMute => FeatureAction::Desktop(DesktopAction::ToggleInputMute),
            Choice::SetAudioInput => FeatureAction::Desktop(self.audio_input.action()),
            Choice::SetAudioOutput => FeatureAction::Desktop(self.audio_output.action()),
            Choice::NextPage => FeatureAction::Navigation(NavigationAction::NextPage),
            Choice::PreviousPage => FeatureAction::Navigation(NavigationAction::PreviousPage),
            Choice::NextTouchscreenPage => FeatureAction::Touchscreen(TouchscreenAction::NextPage),
            Choice::PreviousTouchscreenPage => {
                FeatureAction::Touchscreen(TouchscreenAction::PreviousPage)
            }
            Choice::GoToPage => FeatureAction::Navigation(NavigationAction::GoToPage(
                numeric.parse().map_err(|error| invalid_number(&error))?,
            )),
            Choice::OpenFolder => FeatureAction::Navigation(NavigationAction::OpenFolder(first)),
            Choice::ParentFolder => FeatureAction::Navigation(NavigationAction::ParentFolder),
            Choice::Timer => FeatureAction::Timer {
                seconds: numeric.parse().map_err(|error| invalid_number(&error))?,
            },
            Choice::CancelTimer => FeatureAction::CancelTimer,
            Choice::Brightness => FeatureAction::Device(DeviceAction::Brightness(
                numeric.parse().map_err(|error| invalid_number(&error))?,
            )),
            Choice::AdjustBrightness => FeatureAction::Device(DeviceAction::AdjustBrightness(
                numeric.parse().map_err(|error| invalid_number(&error))?,
            )),
            Choice::Sleep => FeatureAction::Device(DeviceAction::Sleep),
            Choice::Wake => FeatureAction::Device(DeviceAction::Wake),
            Choice::Scene => FeatureAction::Obs(ObsAction::Scene(first)),
            Choice::Recording => FeatureAction::Obs(ObsAction::ToggleRecording),
            Choice::Streaming => FeatureAction::Obs(ObsAction::ToggleStreaming),
            Choice::StartRecording => FeatureAction::Obs(ObsAction::StartRecording),
            Choice::StopRecording => FeatureAction::Obs(ObsAction::StopRecording),
            Choice::PauseRecording => FeatureAction::Obs(ObsAction::PauseRecording),
            Choice::ResumeRecording => FeatureAction::Obs(ObsAction::ResumeRecording),
            Choice::StartStreaming => FeatureAction::Obs(ObsAction::StartStreaming),
            Choice::StopStreaming => FeatureAction::Obs(ObsAction::StopStreaming),
            Choice::ObsMute => FeatureAction::Obs(ObsAction::ToggleMute(self.obs_input(first)?)),
            Choice::ObsInputVolumeUp => FeatureAction::Obs(ObsAction::InputVolume {
                input: self.obs_input(first)?,
                direction: VolumeDirection::Up,
                db: numeric.parse().map_err(|error| invalid_number(&error))?,
            }),
            Choice::ObsInputVolumeDown => FeatureAction::Obs(ObsAction::InputVolume {
                input: self.obs_input(first)?,
                direction: VolumeDirection::Down,
                db: numeric.parse().map_err(|error| invalid_number(&error))?,
            }),
            Choice::Multi => FeatureAction::Multi {
                steps: self
                    .steps
                    .as_ref()
                    .ok_or("A multi action cannot contain another multi action.")?
                    .steps(),
            },
            Choice::Visibility => FeatureAction::Obs(ObsAction::SourceVisibility {
                scene: first,
                source: second,
                visible: self.flag.is_active(),
            }),
            Choice::ObsToggleReplayBuffer => FeatureAction::Obs(ObsAction::ToggleReplayBuffer),
            Choice::ObsStartReplayBuffer => FeatureAction::Obs(ObsAction::StartReplayBuffer),
            Choice::ObsStopReplayBuffer => FeatureAction::Obs(ObsAction::StopReplayBuffer),
            Choice::ObsSaveReplay => FeatureAction::Obs(ObsAction::SaveReplayBuffer),
            Choice::SceneCollection => FeatureAction::Obs(ObsAction::SceneCollection(first)),
            Choice::ObsMedia => FeatureAction::Obs(ObsAction::Media {
                input: first,
                command: *ObsMediaCommand::ALL
                    .get(self.media.selected() as usize)
                    .ok_or("Select a playback command.")?,
            }),
            Choice::StudioMode => FeatureAction::Obs(ObsAction::ToggleStudioMode),
            Choice::PreviewScene => FeatureAction::Obs(ObsAction::PreviewScene(first)),
            Choice::TransitionToProgram => FeatureAction::Obs(ObsAction::TransitionToProgram),
            Choice::ObsFilter => FeatureAction::Obs(ObsAction::ToggleFilter {
                source: first,
                filter: second,
            }),
            Choice::ObsScreenshot => FeatureAction::Obs(ObsAction::Screenshot),
            Choice::ObsTransition => FeatureAction::Obs(ObsAction::Transition(first)),
            Choice::ChapterMarker => FeatureAction::Obs(ObsAction::ChapterMarker),
        };
        action.validate().map_err(|error| error.to_string())?;
        Ok(action)
    }

    pub(crate) fn populate(&self, action: &FeatureAction) {
        self.reset();
        let mut volume_step = None;
        let choice = match action {
            FeatureAction::Desktop(action) => match action {
                DesktopAction::ShortcutToggle { first, second } => {
                    self.first.set_text(first);
                    self.second.set_text(second);
                    Choice::ShortcutToggle
                }
                DesktopAction::Text { value, enter } => {
                    self.text.buffer().set_text(value);
                    self.flag.set_active(*enter);
                    Choice::Text
                }
                DesktopAction::Open { target } => {
                    self.first.set_text(target);
                    Choice::Open
                }
                DesktopAction::Website { url } => {
                    self.first.set_text(url);
                    Choice::Website
                }
                DesktopAction::CloseApplication { executable } => {
                    self.first.set_text(executable);
                    Choice::Close
                }
                DesktopAction::PlayAudio { path } => {
                    self.first.set_text(&path.to_string_lossy());
                    Choice::PlayAudio
                }
                DesktopAction::StopAudio => Choice::StopAudio,
                DesktopAction::SetAudioOutput { name } => {
                    self.audio_output.select(Some(name));
                    Choice::SetAudioOutput
                }
                DesktopAction::CycleAudioOutput => {
                    self.audio_output.select(None);
                    Choice::SetAudioOutput
                }
                DesktopAction::SetAudioInput { name } => {
                    self.audio_input.select(Some(name));
                    Choice::SetAudioInput
                }
                DesktopAction::CycleAudioInput => {
                    self.audio_input.select(None);
                    Choice::SetAudioInput
                }
                DesktopAction::ToggleInputMute => Choice::InputMute,
                DesktopAction::InputVolumeStep { direction, percent } => {
                    volume_step = Some(*percent);
                    match direction {
                        VolumeDirection::Up => Choice::InputVolumeUp,
                        VolumeDirection::Down => Choice::InputVolumeDown,
                    }
                }
                DesktopAction::Media(command) => match command {
                    MediaCommand::PlayPause => Choice::PlayPause,
                    MediaCommand::Stop => Choice::Stop,
                    MediaCommand::Next => Choice::Next,
                    MediaCommand::Previous => Choice::Previous,
                    MediaCommand::VolumeUp => Choice::VolumeUp,
                    MediaCommand::VolumeDown => Choice::VolumeDown,
                    MediaCommand::Mute => Choice::Mute,
                },
                DesktopAction::VolumeStep { direction, percent } => {
                    volume_step = Some(*percent);
                    match direction {
                        VolumeDirection::Up => Choice::VolumeUp,
                        VolumeDirection::Down => Choice::VolumeDown,
                    }
                }
                DesktopAction::MouseScroll { direction, ticks } => {
                    self.number.set_text(&ticks.to_string());
                    self.direction.set_selected(match direction {
                        ScrollDirection::Up => 0,
                        ScrollDirection::Down => 1,
                        ScrollDirection::Left => 2,
                        ScrollDirection::Right => 3,
                    });
                    Choice::Scroll
                }
            },
            FeatureAction::Navigation(action) => match action {
                NavigationAction::NextPage => Choice::NextPage,
                NavigationAction::PreviousPage => Choice::PreviousPage,
                NavigationAction::GoToPage(page) => {
                    self.number.set_text(&page.to_string());
                    Choice::GoToPage
                }
                NavigationAction::OpenFolder(folder) => {
                    self.first.set_text(folder);
                    Choice::OpenFolder
                }
                NavigationAction::ParentFolder => Choice::ParentFolder,
            },
            FeatureAction::Touchscreen(TouchscreenAction::NextPage) => Choice::NextTouchscreenPage,
            FeatureAction::Touchscreen(TouchscreenAction::PreviousPage) => {
                Choice::PreviousTouchscreenPage
            }
            FeatureAction::Device(action) => match action {
                DeviceAction::Brightness(value) => {
                    self.number.set_text(&value.to_string());
                    Choice::Brightness
                }
                DeviceAction::AdjustBrightness(value) => {
                    self.number.set_text(&value.to_string());
                    Choice::AdjustBrightness
                }
                DeviceAction::Sleep => Choice::Sleep,
                DeviceAction::Wake => Choice::Wake,
            },
            FeatureAction::Obs(action) => match action {
                ObsAction::Scene(scene) => {
                    self.first.set_text(scene);
                    Choice::Scene
                }
                ObsAction::ToggleRecording => Choice::Recording,
                ObsAction::ToggleStreaming => Choice::Streaming,
                ObsAction::StartRecording => Choice::StartRecording,
                ObsAction::StopRecording => Choice::StopRecording,
                ObsAction::PauseRecording => Choice::PauseRecording,
                ObsAction::ResumeRecording => Choice::ResumeRecording,
                ObsAction::StartStreaming => Choice::StartStreaming,
                ObsAction::StopStreaming => Choice::StopStreaming,
                ObsAction::ToggleMute(input) => {
                    self.first.set_text(input);
                    self.obs_source.choose(input);
                    Choice::ObsMute
                }
                ObsAction::InputVolume {
                    input,
                    direction,
                    db,
                } => {
                    self.first.set_text(input);
                    self.obs_source.choose(input);
                    volume_step = Some(*db);
                    match direction {
                        VolumeDirection::Up => Choice::ObsInputVolumeUp,
                        VolumeDirection::Down => Choice::ObsInputVolumeDown,
                    }
                }
                ObsAction::SourceVisibility {
                    scene,
                    source,
                    visible,
                } => {
                    self.first.set_text(scene);
                    self.second.set_text(source);
                    self.flag.set_active(*visible);
                    Choice::Visibility
                }
                ObsAction::ToggleReplayBuffer => Choice::ObsToggleReplayBuffer,
                ObsAction::StartReplayBuffer => Choice::ObsStartReplayBuffer,
                ObsAction::StopReplayBuffer => Choice::ObsStopReplayBuffer,
                ObsAction::SaveReplayBuffer => Choice::ObsSaveReplay,
                ObsAction::SceneCollection(name) => {
                    self.first.set_text(name);
                    Choice::SceneCollection
                }
                ObsAction::Media { input, command } => {
                    self.first.set_text(input);
                    let index = ObsMediaCommand::ALL
                        .iter()
                        .position(|value| value == command)
                        .unwrap_or(0);
                    self.media.set_selected(index as u32);
                    Choice::ObsMedia
                }
                ObsAction::ToggleStudioMode => Choice::StudioMode,
                ObsAction::PreviewScene(scene) => {
                    self.first.set_text(scene);
                    Choice::PreviewScene
                }
                ObsAction::TransitionToProgram => Choice::TransitionToProgram,
                ObsAction::ToggleFilter { source, filter } => {
                    self.first.set_text(source);
                    self.second.set_text(filter);
                    Choice::ObsFilter
                }
                ObsAction::Screenshot => Choice::ObsScreenshot,
                ObsAction::Transition(name) => {
                    self.first.set_text(name);
                    Choice::ObsTransition
                }
                ObsAction::ChapterMarker => Choice::ChapterMarker,
            },
            FeatureAction::Timer { seconds } => {
                self.number.set_text(&seconds.to_string());
                Choice::Timer
            }
            FeatureAction::CancelTimer => Choice::CancelTimer,
            FeatureAction::Multi { steps } => match &self.steps {
                Some(list) => {
                    list.populate(steps);
                    Choice::Multi
                }
                // The step form never shows a nested multi action.
                None => return,
            },
            // The plugin editor owns plugin actions; there is no built-in choice to show.
            FeatureAction::Plugin(_) => return,
        };
        self.category.set_selected(choice.category());
        if let Some(index) = self.choices().position(|value| value == choice) {
            if let Ok(index) = u32::try_from(index) {
                self.action.set_selected(index);
            }
        }
        self.update_fields();
        if let Some(percent) = volume_step {
            self.number.set_text(&percent.to_string());
        }
    }
}
