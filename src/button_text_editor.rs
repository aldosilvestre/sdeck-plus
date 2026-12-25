//! Step 2's key part: the button text with every option (`studio::text_options`) and the key's
//! picture, both saved as they are made (see `autosave`), and the key's right-click menu.
//!
//! The form follows the key the deck and the editor have selected. What is typed for one key is
//! saved to it before the form shows another. While it is typed, the deck key, and with it the
//! large preview, show the draft.

use super::{autosave, ui, ArtworkUi};
use crate::studio::text_options::TextOptions;
use gtk::{glib, prelude::*, Box as GtkBox, Label, Orientation};
use sdeck_plus::{
    button_text::{ButtonText, TextOrientation},
    local_artwork::ArtworkTarget,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub(super) struct ButtonTextEditor {
    /// The key's part of step 2: the text options, then the picture.
    pub(super) root: GtkBox,
    pub(super) options: TextOptions,
    /// Names the key's current background image; the buttons act on it.
    image_status: Label,
    image_choose: gtk::Button,
    image_clear: gtk::Button,
    /// "Add text" or "Edit text", the verb of the key's context menu entry.
    caption: RefCell<String>,
    /// The key widgets of the shown model the menu opens on.
    anchors: RefCell<Vec<glib::WeakRef<gtk::Widget>>>,
    context: RefCell<Option<(String, ArtworkTarget)>>,
    /// Set while the form is being loaded, which saving can ask for again.
    loading: Cell<bool>,
    /// Opens step 2 with the text field focused, for the menu entry.
    open: RefCell<Option<Rc<dyn Fn()>>>,
    artwork: ArtworkUi,
    autosave: autosave::Autosave,
}

impl ButtonTextEditor {
    pub(super) fn new(artwork: &ArtworkUi, autosave: &autosave::Autosave) -> Rc<Self> {
        let model = artwork.layers.borrow().model();
        let options = TextOptions::new(model);
        let root = GtkBox::new(Orientation::Vertical, 12);
        root.add_css_class("button-text-editor");
        root.append(options.widget());

        let picture = GtkBox::new(Orientation::Vertical, 4);
        picture.add_css_class("key-picture");
        let heading = Label::new(Some("Picture"));
        heading.add_css_class("text-options-label");
        heading.set_xalign(0.0);
        picture.append(&heading);
        let image_status = Label::new(None);
        image_status.add_css_class("muted");
        image_status.set_xalign(0.0);
        image_status.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        image_status.set_max_width_chars(24);
        picture.append(&image_status);
        let buttons = GtkBox::new(Orientation::Horizontal, 8);
        let image_choose = ui::button("image-x-generic-symbolic", "Image…");
        image_choose.set_tooltip_text(Some("Choose a background image for this key"));
        let image_clear = ui::button("edit-clear-symbolic", "Clear image");
        image_clear.set_tooltip_text(Some("Remove this key's background image"));
        image_clear.add_css_class("flat");
        buttons.append(&image_choose);
        buttons.append(&image_clear);
        picture.append(&buttons);
        root.append(&picture);

        let editor = Rc::new(Self {
            root,
            options,
            image_status,
            image_choose,
            image_clear,
            caption: RefCell::new("Add text".into()),
            anchors: RefCell::new(Vec::new()),
            context: RefCell::new(None),
            loading: Cell::new(false),
            open: RefCell::new(None),
            artwork: artwork.clone(),
            autosave: autosave.clone(),
        });
        let weak = Rc::downgrade(&editor);
        editor.options.connect_edited(move |value, kind| {
            if let Some(editor) = weak.upgrade() {
                editor.edited(value, kind);
            }
        });
        let weak = Rc::downgrade(&editor);
        editor.options.connect_typing_finished(move || {
            if let Some(editor) = weak.upgrade() {
                editor.autosave.flush();
            }
        });
        editor.load_context(false);
        editor
    }

    /// The autosave that records what this editor and the picture buttons change.
    pub(super) fn autosave(&self) -> &autosave::Autosave {
        &self.autosave
    }

    /// The form made a new value: show it on the deck, then save it.
    fn edited(&self, value: &ButtonText, kind: crate::studio::text_options::EditKind) {
        if self.loading.get() {
            return;
        }
        let Some((layer, target @ ArtworkTarget::Keypad(_))) = self.context.borrow().clone() else {
            return;
        };
        self.render(value);
        let kind = match kind {
            crate::studio::text_options::EditKind::Choice => autosave::EditKind::Choice,
            crate::studio::text_options::EditKind::Typing => autosave::EditKind::Text,
        };
        self.autosave
            .text_edited(&layer, target, value.clone(), kind);
    }

    /// Show the selected key's saved text and picture: at once when another key is selected, or
    /// again with `force` (the stores changed). What was typed is saved first.
    pub(super) fn load_context(&self, force: bool) {
        if self.loading.get() {
            return;
        }
        let layer = self.artwork.layers.borrow().active().to_owned();
        let target = self.artwork.selected_target.get();
        if !matches!(target, ArtworkTarget::Keypad(_)) {
            return;
        }
        let context = (layer.clone(), target);
        if !force && self.context.borrow().as_ref() == Some(&context) {
            return;
        }
        self.loading.set(true);
        self.autosave.flush();
        // A draft that could not be saved is not left on the key it was for.
        let previous = self.context.borrow().clone();
        if let Some((previous_layer, previous_target)) = previous {
            if previous_layer == layer && previous_target != target {
                self.artwork.restore_button_preview(&previous_target);
            }
        }
        *self.context.borrow_mut() = Some(context);
        let saved = self
            .artwork
            .store
            .borrow()
            .as_ref()
            .and_then(|store| store.button_text_in_layer(&layer, target).cloned())
            .filter(|value| !value.text.is_empty());
        *self.caption.borrow_mut() = if saved.is_some() {
            "Edit text"
        } else {
            "Add text"
        }
        .to_owned();
        self.options.show(saved.as_ref());
        let available = self.artwork.store.borrow().is_some();
        self.root.set_sensitive(available);
        self.image_choose.set_sensitive(available);
        self.refresh_image_state();
        self.loading.set(false);
        if force {
            self.refresh_preview();
        }
    }

    /// "Add text" or "Edit text", following whether the selected key has text.
    pub(super) fn caption(&self) -> String {
        self.caption.borrow().clone()
    }

    /// Remember the key widgets the menu opens on.
    pub(super) fn set_anchors(&self, keys: &[gtk::Widget]) {
        *self.anchors.borrow_mut() = keys.iter().map(|key| key.downgrade()).collect();
    }

    /// What the menu entry does: show step 2 with the text field focused.
    pub(super) fn connect_open(&self, open: impl Fn() + 'static) {
        *self.open.borrow_mut() = Some(Rc::new(open));
    }

    /// Wire the picture buttons to the shared chooser and clearing logic.
    pub(super) fn attach_image_controls(&self, window: &gtk::ApplicationWindow) {
        // Weak: the window holds these buttons, so a strong one would keep both for good.
        let artwork = self.artwork.clone();
        self.image_choose.connect_clicked(glib::clone!(
            #[weak]
            window,
            move |_| super::choose_artwork_image(&window, &artwork)
        ));
        let artwork = self.artwork.clone();
        self.image_clear.connect_clicked(glib::clone!(
            #[weak]
            window,
            move |_| super::clear_artwork_image(&window, &artwork)
        ));
    }

    /// Show the key's image name and enable Clear only when there is one.
    fn refresh_image_state(&self) {
        let target = self.artwork.selected_target.get();
        if !matches!(target, ArtworkTarget::Keypad(_)) {
            return;
        }
        let owner = {
            let layers = self.artwork.layers.borrow();
            layers.artwork_owner(layers.active(), target).to_owned()
        };
        let name = self
            .artwork
            .store
            .borrow()
            .as_ref()
            .and_then(|store| store.assigned_path_in_layer(&owner, target))
            .and_then(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            });
        self.image_clear.set_sensitive(name.is_some());
        let text = name.map_or_else(|| "No image".to_owned(), |name| format!("Image: {name}"));
        self.image_status.set_tooltip_text(Some(&text));
        self.image_status.set_text(&text);
    }

    /// Right-clicking a key selects it and offers its text and image.
    pub(super) fn connect_context_menu(
        self: &Rc<Self>,
        keys: &[gtk::Widget],
        select: Rc<dyn Fn(usize) -> bool>,
    ) {
        self.set_anchors(keys);
        for (index, key) in keys.iter().enumerate() {
            let gesture = gtk::GestureClick::builder().button(3).build();
            let editor = Rc::downgrade(self);
            let weak_key = key.downgrade();
            let select = select.clone();
            gesture.connect_pressed(move |_, _, x, y| {
                let (Some(editor), Some(key)) = (editor.upgrade(), weak_key.upgrade()) else {
                    return;
                };
                if select(index) {
                    editor.show_menu(&key, x, y);
                }
            });
            key.add_controller(gesture);
        }
    }

    fn show_menu(self: &Rc<Self>, key: &gtk::Widget, x: f64, y: f64) {
        // The same menu rows as every command menu: 38px, hover fill, left-aligned.
        let entry = ui::command_row(
            "document-edit-symbolic",
            &format!("{} and image…", self.caption()),
        );
        let menu = ui::command_menu(std::slice::from_ref(&entry));
        menu.set_parent(key);
        // Like a plain popover: anchored at the click, not right-aligned like the header Menu.
        menu.set_halign(gtk::Align::Start);
        menu.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        menu.add_css_class("key-context-menu");
        menu.update_property(&[gtk::accessible::Property::Label("Key menu")]);
        let weak = Rc::downgrade(self);
        let menu_ref = menu.downgrade();
        entry.connect_clicked(move |_| {
            if let Some(menu) = menu_ref.upgrade() {
                menu.popdown();
            }
            // Open after the menu has released its grab.
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(editor) = weak.upgrade() {
                    let open = editor.open.borrow().clone();
                    if let Some(open) = open {
                        open();
                    }
                }
            });
        });
        menu.connect_closed(|menu| menu.unparent());
        menu.popup();
    }

    /// Repaint the key after the stores changed: its picture's name and the form's text on the
    /// deck.
    pub(super) fn refresh_preview(&self) {
        self.refresh_image_state();
        if let Some(value) = self.options.value() {
            self.render(&value);
        }
    }

    /// Draw `value` on the selected key of the deck, as the device would.
    fn render(&self, value: &ButtonText) {
        let Some((layer, target @ ArtworkTarget::Keypad(_))) = self.context.borrow().clone() else {
            return;
        };
        if self.artwork.layers.borrow().active() != layer
            || self.artwork.selected_target.get() != target
        {
            return;
        }
        // A key that shows live information keeps its picture in the window.
        if self.artwork.shows_info(&layer, target) {
            return;
        }
        let drawn = self.artwork.key_text_image(&layer, target, value);
        match drawn {
            Ok((image, shown)) => {
                let texture = gtk::gdk::Texture::for_pixbuf(&image);
                for (picture_target, picture) in self.artwork.pictures.borrow().iter() {
                    if *picture_target == target {
                        picture.set_paintable(Some(&texture));
                        picture.set_visible(shown);
                    }
                }
            }
            Err(error) => eprintln!("Could not draw the key's text: {error}"),
        }
    }
}

/// Text placement inside the key, as the renderer applies it: 2px margins and
/// the ink extents of the Pango layout, swapped for vertical text.
const KEY_TEXT_MARGIN: i32 = 4;

/// Whether `value` fits inside the key at its size and orientation, measured
/// with Pango exactly as `compose_button_image` lays it out.
#[cfg(test)]
pub(super) fn text_fits(value: &ButtonText) -> bool {
    text_fits_for(&sdeck_plus::device_model::PLUS, value)
}

/// [`text_fits`] for the key size of `model`.
pub(super) fn text_fits_for(
    model: &sdeck_plus::device_model::DeviceModel,
    value: &ButtonText,
) -> bool {
    let area = i32::try_from(model.key_px).unwrap_or(120) - KEY_TEXT_MARGIN;
    if value.text.is_empty() {
        return true;
    }
    let context = pangocairo::FontMap::default().create_context();
    let layout = gtk::pango::Layout::new(&context);
    let mut font = gtk::pango::FontDescription::new();
    font.set_family(&value.font_family);
    font.set_absolute_size(f64::from(value.font_size) * f64::from(gtk::pango::SCALE));
    layout.set_font_description(Some(&font));
    layout.set_text(&value.text);
    let (ink, _) = layout.pixel_extents();
    let (width, height) = match value.orientation {
        TextOrientation::Horizontal => (ink.width(), ink.height()),
        TextOrientation::Vertical => (ink.height(), ink.width()),
    };
    width <= area && height <= area
}
