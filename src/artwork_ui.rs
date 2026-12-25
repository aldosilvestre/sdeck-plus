//! The preview's pictures of one model: the artwork state shared with the workers, the
//! latest live readings, what each control shows, and the key and section icons.

#[cfg(test)]
use crate::remove_selected_layer;
use crate::{autosave, button_text_editor, feature_runtime, preview, timer_artwork};
use gtk::{glib, prelude::*, Picture};
use sdeck_plus::{
    binding_icons::BindingIcon,
    event_api::ArtworkCommand,
    layers::{Action, LayerStore, SectionSpan, Trigger},
    local_artwork::{ArtworkStore, ArtworkTarget},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::mpsc,
};

mod commands;
mod paint;

use commands::desired_artwork_commands_for_owners;
#[cfg(test)]
pub(crate) use commands::{desired_artwork_commands, touch_strip_commands};

pub(crate) struct ChooserOwner {
    pub(crate) target: ArtworkTarget,
    pub(crate) name: String,
    /// What the page was called when the chooser opened, to say which one is gone.
    shown: String,
    pub(crate) incarnation: Rc<()>,
}

#[derive(Clone)]
pub(crate) struct ArtworkUi {
    pub(crate) store: Rc<RefCell<Option<ArtworkStore>>>,
    pub(crate) layers: Rc<RefCell<LayerStore>>,
    pub(crate) pictures: Rc<RefCell<Vec<(ArtworkTarget, Picture)>>>,
    pub(crate) output: mpsc::Sender<ArtworkCommand>,
    pub(crate) last_layer: Rc<RefCell<Option<String>>>,
    pub(crate) chooser_owners: Rc<RefCell<std::collections::BTreeMap<String, Rc<()>>>>,
    pub(crate) selected_target: Rc<Cell<ArtworkTarget>>,
    pub(crate) text_editor: Rc<RefCell<std::rc::Weak<button_text_editor::ButtonTextEditor>>>,
    /// Latest reading of every live information source.
    pub(crate) info: Rc<RefCell<InfoState>>,
}

/// Latest reading of every live information source (the map it derefs to),
/// plus the preview's scrolling Now playing titles.
#[derive(Default)]
pub(crate) struct InfoState {
    values: std::collections::BTreeMap<sdeck_plus::info::InfoSource, sdeck_plus::info::InfoValue>,
    pub(crate) obs_meters: std::collections::BTreeMap<String, sdeck_plus::info::InfoValue>,
    /// Latest fader reading of every OBS source a key, section or window shows the volume of.
    pub(crate) obs_volumes: std::collections::BTreeMap<String, sdeck_plus::info::InfoValue>,
    pub(crate) marquee: PreviewMarquee,
    pub(crate) countdown: Option<timer_artwork::CountdownArtwork>,
    pub(crate) plugin: feature_runtime::plugin_values::PluginValues,
    /// Whether the last picture snapshot sent a keypad background (the Stream
    /// Deck Classic's), which the next page without one must clear.
    keypad_background_sent: bool,
    /// Told when the pictures are repainted: the tree's miniatures follow the artwork.
    pub(crate) repainted: Option<Rc<dyn Fn()>>,
}

impl std::ops::Deref for InfoState {
    type Target =
        std::collections::BTreeMap<sdeck_plus::info::InfoSource, sdeck_plus::info::InfoValue>;

    fn deref(&self) -> &Self::Target {
        &self.values
    }
}

impl std::ops::DerefMut for InfoState {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.values
    }
}

/// Preview pictures whose title scrolls, redrawn by one ~10 fps GTK timeout
/// that exists only while at least one title scrolls.
#[derive(Default)]
pub(crate) struct PreviewMarquee {
    pub(crate) running: std::collections::HashMap<ArtworkTarget, PreviewTitle>,
    pub(crate) timer: Option<glib::SourceId>,
}

pub(crate) struct PreviewTitle {
    value: sdeck_plus::info::InfoValue,
    /// Title and column widths from `info_render::marquee_extent`.
    extent: (f64, f64),
    started: std::time::Instant,
    /// Whole-pixel offset last drawn.
    offset: f64,
}

impl ArtworkUi {
    /// Keys, touch sections and the information window that show live
    /// information on `layer`.
    pub(crate) fn info_targets(
        &self,
        layer: &str,
    ) -> Vec<(ArtworkTarget, sdeck_plus::info::InfoSource)> {
        let store = self.layers.borrow();
        let model = store.model();
        let keys = model.key_numbers().filter_map(|key| {
            let source = store.info_source(layer, &Trigger::KeyPress(key))?;
            Some((ArtworkTarget::Keypad(key), source))
        });
        let zones = model.zone_numbers().filter_map(|zone| {
            let source = store.zone_info_source(layer, zone)?;
            Some((ArtworkTarget::EncoderZone(zone), source))
        });
        // The Neo's window shows the keypad page's own choice.
        let window = model
            .has_info_window()
            .then(|| store.info_source(layer, &Trigger::Window))
            .flatten()
            .map(|source| (ArtworkTarget::TouchStripBackground, source));
        keys.chain(zones).chain(window).collect()
    }

    pub(crate) fn info_value(
        &self,
        source: sdeck_plus::info::InfoSource,
    ) -> sdeck_plus::info::InfoValue {
        self.info
            .borrow()
            .get(&source)
            .cloned()
            .unwrap_or_else(|| source.placeholder())
    }

    /// The target's own artwork, drawn under its live picture.
    pub(crate) fn info_background(
        &self,
        layer: &str,
        target: ArtworkTarget,
    ) -> Option<std::path::PathBuf> {
        let layers = self.layers.borrow();
        let owner = layers.artwork_owner(layer, target);
        self.store
            .borrow()
            .as_ref()?
            .assigned_path_in_layer(owner, target)
    }

    /// The share of the page's keypad background (the Stream Deck Classic's)
    /// that a key without artwork of its own shows, as a path the picture
    /// functions take like artwork (see `image_output::keypad_background_crop`).
    fn key_backdrop(&self, layer: &str, target: ArtworkTarget) -> Option<std::path::PathBuf> {
        let ArtworkTarget::Keypad(key) = target else {
            return None;
        };
        let model = self.layers.borrow().model();
        if !model.has_keypad_background() || self.info_background(layer, target).is_some() {
            return None;
        }
        let background = self.info_background(layer, ArtworkTarget::TouchStripBackground)?;
        sdeck_plus::image_output::keypad_background_crop(model, &background, key)
    }

    /// What `target` draws over: its own artwork, else a key's share of the
    /// page's keypad background, else the default image of the enabled
    /// plugin action it stands for (never stored).
    fn drawn_background(&self, layer: &str, target: ArtworkTarget) -> Option<std::path::PathBuf> {
        self.info_background(layer, target)
            .or_else(|| self.key_backdrop(layer, target))
            .or_else(|| self.plugin_image(layer, target))
    }

    /// Store a new reading and redraw only what shows it, on the device and in the window.
    pub(crate) fn update_info(
        &self,
        source: sdeck_plus::info::InfoSource,
        value: sdeck_plus::info::InfoValue,
    ) {
        let previous = self.info.borrow_mut().insert(source, value.clone());
        if previous.as_ref() == Some(&value) {
            return;
        }
        let layer = self.layers.borrow().active().to_owned();
        for (target, shown) in self.info_targets(&layer) {
            if shown == source && !self.countdown_shows(&layer, target) {
                self.paint_info_preview(target, &value);
                self.send_merged(&layer, self.info_command(&layer, target, source));
            }
        }
    }

    pub(crate) fn capture_owner(&self) -> ChooserOwner {
        let (name, shown) = {
            let layers = self.layers.borrow();
            let name = layers.artwork_owner(layers.active(), self.selected_target.get());
            (name.to_owned(), layers.page_names().label(name).to_owned())
        };
        let incarnation = self
            .chooser_owners
            .borrow_mut()
            .entry(name.clone())
            .or_insert_with(|| Rc::new(()))
            .clone();
        ChooserOwner {
            target: self.selected_target.get(),
            name,
            shown,
            incarnation,
        }
    }

    #[cfg(test)]
    pub(crate) fn remove_layer(&self, index: usize) -> Result<Option<LayerStore>, String> {
        let name = self.layers.borrow().names().get(index).cloned();
        let removed = remove_layer_with_artwork(&self.layers, &mut self.store.borrow_mut(), index)?;
        if removed.is_some() {
            if let Some(name) = name {
                // Open choosers retain the old token; recreation gets a new one.
                self.chooser_owners.borrow_mut().remove(&name);
            }
        }
        Ok(removed)
    }

    pub(crate) fn remove_layers(&self, names: &[String]) -> Result<(), String> {
        self.store
            .borrow_mut()
            .as_mut()
            .ok_or("Artwork storage is unavailable; repair it and restart.")?
            .remove_layers(names)
            .map_err(|error| error.to_string())?;
        self.chooser_owners
            .borrow_mut()
            .retain(|name, _| !names.contains(name));
        Ok(())
    }

    pub(crate) fn refresh(&self, force: bool) {
        self.refresh_with(force, true);
    }

    /// Tells whoever shows the artwork beside the preview that it may have changed.
    fn repainted(&self) {
        let told = self.info.borrow().repainted.clone();
        if let Some(told) = told {
            told();
        }
    }

    /// Repaint the preview; `send` also pushes the pictures to the device.
    pub(crate) fn refresh_with(&self, force: bool, send: bool) {
        self.repainted();
        let layer = self.layers.borrow().active().to_owned();
        // The touchscreen page on a touch strip; the keypad page itself for
        // an information window (the Neo's).
        let touch_owner = self
            .layers
            .borrow()
            .artwork_owner(&layer, ArtworkTarget::TouchStripBackground)
            .to_owned();
        let (previous, next) = self.layers.borrow().touchscreen_navigation(&layer);
        let cache_key = format!("{}:{layer}:{touch_owner}:{previous}:{next}", layer.len());
        if !force && self.last_layer.borrow().as_deref() == Some(&cache_key) {
            return;
        }
        let (paths, commands) = {
            let store = self.store.borrow();
            let Some(store) = store.as_ref() else {
                return;
            };
            let paths = self
                .pictures
                .borrow()
                .iter()
                .map(|(target, picture)| {
                    (
                        (*target, self.merged_span(&layer, *target)),
                        picture.clone(),
                        self.drawn_background(&layer, *target),
                        store.button_text_in_layer(&layer, *target).cloned(),
                        self.control_icon(&layer, *target),
                    )
                })
                .collect::<Vec<_>>();
            (
                paths,
                desired_artwork_commands_for_owners(store, &layer, &touch_owner, &|target| {
                    self.plugin_image(&layer, target)
                }),
            )
        };
        let mut commands = self.merged_commands(&layer, self.with_info(&layer, commands));
        let model = self.layers.borrow().model();
        if model.has_keypad_background() {
            self.keypad_background_first(&mut commands, send);
        }
        preview::show_merged_sections(
            model,
            &self.pictures.borrow(),
            self.layers.borrow().merged_sections(&layer),
        );
        for (target, picture, path, text, icon) in paths {
            set_button_picture(model, target, &picture, path, text.as_ref(), icon.as_ref());
        }
        self.paint_info_previews(&layer);
        self.paint_navigation_previews(&layer);
        if send {
            let _ = self.output.send(ArtworkCommand::Replace(commands));
        }
        *self.last_layer.borrow_mut() = Some(cache_key);
        self.request_plugin_values(&layer, None);
        if let Some(editor) = self.text_editor.borrow().upgrade() {
            editor.load_context(false);
            editor.refresh_preview();
        }
    }

    /// The binding icon a key or touch section shows on `layer` when it has
    /// no artwork of its own and no live information (an idle timer key also
    /// shows it over its artwork). Derived at render time from the binding;
    /// it is never written into the artwork stores.
    pub(crate) fn control_icon(&self, layer: &str, target: ArtworkTarget) -> Option<ControlIcon> {
        let action = self.control_action(layer, target)?;
        let icon = BindingIcon::for_saved_action(&action);
        let artwork = self.info_background(layer, target);
        let backdrop = self.key_backdrop(layer, target);
        // A plugin's default image fills a control without either, like
        // artwork of its own.
        let plugin_picture = backdrop.is_none() && self.plugin_image(layer, target).is_some();
        // A missing file is an error to show over the control's own picture,
        // and a timer key draws its icon over its artwork so it stays
        // recognizable; every other icon only fills a control that has none.
        let over_artwork = icon == BindingIcon::Timer && matches!(target, ArtworkTarget::Keypad(_));
        let own_picture = icon != BindingIcon::MissingFile
            && !over_artwork
            && (artwork.is_some() || plugin_picture);
        if !icon.shown_on_controls() || own_picture || self.shows_info(layer, target) {
            return None;
        }
        let (previous, next) = match target {
            ArtworkTarget::EncoderZone(zone) => {
                self.layers.borrow().section_indicators(layer, zone)
            }
            _ => (false, false),
        };
        Some(ControlIcon {
            model: self.layers.borrow().model(),
            target,
            span: self.merged_span(layer, target),
            icon,
            caption: if icon == BindingIcon::MissingFile {
                "Missing file".to_owned()
            } else {
                sdeck_plus::binding_editor::action_caption(
                    &action,
                    &self.layers.borrow().page_names(),
                )
            },
            previous,
            next,
            // A key without artwork draws over its share of the page's
            // keypad background (the Classic's), if any.
            background: artwork.filter(|_| over_artwork).or(backdrop),
        })
    }

    /// The action `target` stands for on `layer` (see [`target_action`]). Its binding icon
    /// and its plugin's default image follow it.
    pub(crate) fn control_action(&self, layer: &str, target: ArtworkTarget) -> Option<Action> {
        target_action(&self.layers.borrow(), layer, target)
    }

    /// The 120x120 key picture for `text` as the key shows it: over its own
    /// artwork, else over its binding icon tile (when the text leaves room for
    /// the icon; a timer key's tile keeps its artwork), else on the neutral
    /// black key. Also returns whether the key shows anything. Derived when
    /// drawing; nothing is stored.
    pub(crate) fn key_text_image(
        &self,
        layer: &str,
        target: ArtworkTarget,
        text: &sdeck_plus::button_text::ButtonText,
    ) -> Result<(gtk::gdk_pixbuf::Pixbuf, bool), String> {
        let path = self.drawn_background(layer, target);
        let icon = self.control_icon(layer, target);
        let over_artwork = icon.as_ref().is_some_and(ControlIcon::shown_over_artwork);
        if path.is_none() || over_artwork {
            if let Some(icon) = icon {
                if let Some(image) = icon.compose(Some(text))? {
                    return Ok((image, true));
                }
            }
        }
        let shown = path.is_some() || !text.text.is_empty();
        let model = self.layers.borrow().model();
        let image =
            sdeck_plus::image_output::compose_button_image_for(model, path.as_deref(), text)?;
        Ok((image, shown))
    }

    /// Whether `target` shows live information on `layer`.
    pub(crate) fn shows_info(&self, layer: &str, target: ArtworkTarget) -> bool {
        self.shown_targets(layer)
            .iter()
            .any(|(shown, _)| *shown == target)
    }

    pub(crate) fn restore_button_preview(&self, target: &ArtworkTarget) {
        let layer = self.layers.borrow().active().to_owned();
        if let Some((_, shown)) = self
            .shown_targets(&layer)
            .into_iter()
            .find(|(shown, _)| shown == target)
        {
            self.paint_info_preview(*target, &self.shown_value(&layer, *target, &shown));
            return;
        }
        let text = {
            let store = self.store.borrow();
            let Some(store) = store.as_ref() else {
                return;
            };
            store.button_text_in_layer(&layer, *target).cloned()
        };
        let path = self.drawn_background(&layer, *target);
        let icon = self.control_icon(&layer, *target);
        let model = self.layers.borrow().model();
        let span = self.merged_span(&layer, *target);
        for (picture_target, picture) in self.pictures.borrow().iter() {
            if picture_target == target {
                set_button_picture(
                    model,
                    (*target, span),
                    picture,
                    path.clone(),
                    text.as_ref(),
                    icon.as_ref(),
                );
            }
        }
        if !matches!(target, ArtworkTarget::Keypad(_)) {
            self.paint_navigation_previews(&layer);
        }
    }

    /// The autosave that records picture changes, once the editor is built.
    pub(crate) fn autosave(&self) -> Option<autosave::Autosave> {
        self.text_editor
            .borrow()
            .upgrade()
            .map(|editor| editor.autosave().clone())
    }

    /// Show the selected key's text and picture again: the stores changed.
    pub(crate) fn reload_editor(&self) {
        if let Some(editor) = self.text_editor.borrow().upgrade() {
            editor.load_context(true);
        }
    }

    pub(crate) fn import(
        &self,
        owner: &ChooserOwner,
        path: &std::path::Path,
    ) -> Result<(), String> {
        let current = self
            .chooser_owners
            .borrow()
            .get(&owner.name)
            .is_some_and(|incarnation| Rc::ptr_eq(incarnation, &owner.incarnation));
        if !current {
            return Err(format!("The chooser's layer '{}' was removed or replaced. Close it and choose an image for an existing layer.", owner.shown));
        }
        if !self.layers.borrow().has_configuration_owner(&owner.name) {
            return Err(removed_layer(&owner.shown));
        }
        let shown = match self.autosave() {
            Some(autosave) => {
                autosave.edit_artwork(&owner.name, owner.target, "Saved", false, |store| {
                    store
                        .assign_in_layer(&owner.name, owner.target, path)
                        .map(drop)
                })?
            }
            None => {
                assign_chooser_artwork(
                    &self.layers,
                    &mut self.store.borrow_mut(),
                    &owner.name,
                    owner.target,
                    path,
                )?;
                false
            }
        };
        let active = {
            let layers = self.layers.borrow();
            layers.artwork_owner(layers.active(), owner.target) == owner.name
        };
        // Choosing the same picture again still sends it.
        if active && !shown {
            self.refresh(true);
        } else {
            self.repainted();
        }
        Ok(())
    }
}

/// The action a key or touch section stands for on `layer`: a key's press, a section's tap,
/// else its hold.
pub(crate) fn target_action(
    layers: &LayerStore,
    layer: &str,
    target: ArtworkTarget,
) -> Option<Action> {
    match target {
        ArtworkTarget::Keypad(key) => layers.binding(layer, &Trigger::KeyPress(key)),
        ArtworkTarget::EncoderZone(zone) => layers
            .binding(layer, &Trigger::ZoneTap(zone))
            .or_else(|| layers.binding(layer, &Trigger::ZonePress(zone))),
        ArtworkTarget::TouchStripBackground => None,
    }
}

/// A binding icon derived for one key or touch section without artwork.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ControlIcon {
    /// The model whose key size the picture is composed for.
    model: &'static sdeck_plus::device_model::DeviceModel,
    target: ArtworkTarget,
    /// The merge a touch section `target` is the first of: its picture is
    /// drawn at the merged width.
    span: Option<SectionSpan>,
    icon: BindingIcon,
    pub(crate) caption: String,
    /// A page indicator paints at this section's outer left/right edge.
    previous: bool,
    next: bool,
    /// The key's own artwork (or its share of the page's keypad background),
    /// drawn under the icon instead of black.
    background: Option<std::path::PathBuf>,
}

impl ControlIcon {
    /// Whether the icon shows even though the control has artwork of its
    /// own: a missing file's cross replaces it, a timer icon draws over it.
    fn shown_over_artwork(&self) -> bool {
        self.icon == BindingIcon::MissingFile || self.background.is_some()
    }

    /// The key image or transparent touch-section foreground, or `None` when
    /// user button text leaves no room for an icon.
    fn compose(
        &self,
        text: Option<&sdeck_plus::button_text::ButtonText>,
    ) -> Result<Option<gtk::gdk_pixbuf::Pixbuf>, String> {
        match self.target {
            ArtworkTarget::Keypad(_) => sdeck_plus::binding_icons::compose_key_image_over_for(
                self.model,
                self.icon,
                &self.caption,
                text,
                self.background.as_deref(),
            ),
            ArtworkTarget::EncoderZone(zone) => sdeck_plus::binding_icons::compose_span_image_for(
                self.model,
                self.span.unwrap_or(SectionSpan::single(zone)),
                self.icon,
                &self.caption,
                self.previous,
                self.next,
            )
            .map(Some),
            ArtworkTarget::TouchStripBackground => Ok(None),
        }
    }
}

/// Composite a touch section's foreground (transparent apart from its page
/// indicators) over that section's binding icon.
fn with_icon_under(
    icon: &ControlIcon,
    foreground: &gtk::gdk_pixbuf::Pixbuf,
) -> Result<gtk::gdk_pixbuf::Pixbuf, String> {
    let Some(base) = icon.compose(None)? else {
        return Ok(foreground.clone());
    };
    foreground.composite(
        &base,
        0,
        0,
        base.width(),
        base.height(),
        0.0,
        0.0,
        1.0,
        1.0,
        gtk::gdk_pixbuf::InterpType::Nearest,
        255,
    );
    Ok(base)
}

/// `span` is the merge a touch section `target` is the first of: an SVG is
/// then drawn at the merged width.
fn set_button_picture(
    model: &sdeck_plus::device_model::DeviceModel,
    (target, span): (ArtworkTarget, Option<SectionSpan>),
    picture: &Picture,
    path: Option<std::path::PathBuf>,
    text: Option<&sdeck_plus::button_text::ButtonText>,
    icon: Option<&ControlIcon>,
) {
    let over_artwork = icon.is_some_and(ControlIcon::shown_over_artwork);
    if path.is_none() || over_artwork {
        match icon.map(|icon| icon.compose(text)).transpose() {
            Ok(Some(Some(image))) => {
                picture.set_paintable(Some(&gtk::gdk::Texture::for_pixbuf(&image)));
                picture.set_visible(true);
                return;
            }
            Ok(_) => {}
            Err(error) => eprintln!("Could not compose binding icon preview: {error}"),
        }
    }
    match (text, path) {
        (Some(text), path) => {
            match sdeck_plus::image_output::compose_button_image_for(model, path.as_deref(), text) {
                Ok(image) => {
                    picture.set_paintable(Some(&gtk::gdk::Texture::for_pixbuf(&image)));
                    picture.set_visible(true);
                }
                Err(error) => eprintln!("Could not compose button preview: {error}"),
            }
        }
        // An SVG is drawn at the control's size, as the device draws it.
        (None, Some(svg)) if sdeck_plus::image_output::is_svg(&svg) => {
            picture.set_filename(None::<&std::path::Path>);
            let cover = match span {
                Some(span) => sdeck_plus::image_output::cover_span_picture_for(model, span, &svg),
                None => sdeck_plus::image_output::cover_picture_for(model, target, &svg),
            };
            match cover {
                Ok(image) => picture.set_paintable(Some(&gtk::gdk::Texture::for_pixbuf(&image))),
                Err(error) => eprintln!("Could not draw SVG preview {}: {error}", svg.display()),
            }
            picture.set_visible(true);
        }
        (None, path) => set_picture_path(picture, path),
    }
}

pub(crate) fn set_picture_path(picture: &Picture, path: Option<std::path::PathBuf>) {
    // A key's share of a keypad background is no file: it is cut from the
    // background's picture.
    if let Some(share) = path
        .as_deref()
        .filter(|path| sdeck_plus::image_output::is_keypad_background_crop(path))
    {
        picture.set_filename(None::<&std::path::Path>);
        match sdeck_plus::image_output::decode_picture(share) {
            Ok(frame) => picture.set_paintable(Some(&gtk::gdk::Texture::for_pixbuf(&frame))),
            Err(error) => eprintln!("Could not draw a key's share of the background: {error}"),
        }
        picture.set_visible(true);
        return;
    }
    picture.set_filename(path.as_deref());
    if let Some(path) = &path {
        // Use the same first-frame decoder as the hardware image pipeline.
        match gtk::gdk_pixbuf::Pixbuf::from_file(path) {
            Ok(frame) => picture.set_paintable(Some(&gtk::gdk::Texture::for_pixbuf(&frame))),
            Err(error) => eprintln!(
                "Could not decode artwork preview {}: {error}",
                path.display()
            ),
        }
    }
    picture.set_visible(path.is_some());
}

/// Why an image chosen for a page that is gone is not assigned.
fn removed_layer(owner: &str) -> String {
    format!("The chooser's layer '{owner}' was removed. Close it and choose an image for an existing layer.")
}

pub(crate) fn assign_chooser_artwork(
    layers: &RefCell<LayerStore>,
    store: &mut Option<ArtworkStore>,
    owner: &str,
    target: ArtworkTarget,
    path: &std::path::Path,
) -> Result<(), String> {
    if !layers.borrow().has_configuration_owner(owner) {
        return Err(removed_layer(owner));
    }
    store
        .as_mut()
        .ok_or("Artwork storage is unavailable; repair it and restart.")?
        .assign_in_layer(owner, target, path)
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[cfg(test)]
pub(crate) fn remove_layer_with_artwork(
    layers: &RefCell<LayerStore>,
    artwork: &mut Option<ArtworkStore>,
    index: usize,
) -> Result<Option<LayerStore>, String> {
    let name = layers.borrow().names().get(index).cloned();
    let Some(name) = name.filter(|name| name != "Base") else {
        return Ok(None);
    };
    artwork
        .as_mut()
        .ok_or("Artwork storage is unavailable; repair it and restart.")?
        .remove_layer(&name)
        .map_err(|error| error.to_string())?;
    Ok(remove_selected_layer(layers, index))
}
