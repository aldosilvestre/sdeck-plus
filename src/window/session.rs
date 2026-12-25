//! One model's session in the window: its action worker, stores and editor, and the parts of
//! the window the editor is built into.

use super::{DeviceLifecycle, Flushers, LayerWorker};
#[cfg(test)]
use crate::BindingUi;
use crate::{
    button_text_editor, feature_runtime, preview, studio, ui, ArtworkUi, EventSurface, LayerCommand,
};
use gtk::{prelude::*, ApplicationWindow, Box as GtkBox, Label};
use sdeck_plus::local_artwork::ArtworkTarget;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::mpsc,
    thread,
};

/// What building a session needs from the window it joins.
pub(super) struct SessionHost<'a> {
    pub(super) window: &'a ApplicationWindow,
    pub(super) lifecycle: &'a Rc<RefCell<DeviceLifecycle>>,
    pub(super) toast: &'a ui::Toast,
    /// What a key swap in progress makes insensitive.
    pub(super) shell: &'a GtkBox,
    /// Where the window tells what needs no decision.
    pub(super) banners: &'a studio::banners::Banners,
    /// The window's connection status and detail labels.
    pub(super) labels: (&'a Label, &'a Label),
    /// What each session's plugin sidebar is wired to as it is built.
    pub(super) plugins: &'a feature_runtime::PluginSidebars,
    /// Where each session registers what saves its pending edit.
    pub(super) flushers: &'a Flushers,
    /// Whether the empty page guide was dismissed, shared by every session.
    pub(super) guide_dismissed: &'a Rc<Cell<bool>>,
}

/// What builds a model's session in the window `host` describes. It keeps the window, the
/// lifecycle and the shell only weakly: the registry that keeps it is kept by the window.
pub(super) fn session_factory(host: &SessionHost) -> feature_runtime::SessionFactory {
    Box::new({
        let window = host.window.downgrade();
        let lifecycle = Rc::downgrade(host.lifecycle);
        let toast = host.toast.clone();
        let shell = host.shell.downgrade();
        let labels = (host.labels.0.clone(), host.labels.1.clone());
        let plugins = host.plugins.clone();
        let flushers = Rc::clone(host.flushers);
        let banners = host.banners.clone();
        let guide_dismissed = Rc::clone(host.guide_dismissed);
        move |model, opened, send_initial| {
            let ((window, lifecycle), shell) = window
                .upgrade()
                .zip(lifecycle.upgrade())
                .zip(shell.upgrade())
                .ok_or("the window is closing")?;
            build_session(
                &SessionHost {
                    window: &window,
                    lifecycle: &lifecycle,
                    toast: &toast,
                    shell: &shell,
                    banners: &banners,
                    labels: (&labels.0, &labels.1),
                    plugins: &plugins,
                    flushers: &flushers,
                    guide_dismissed: &guide_dismissed,
                },
                model,
                opened,
                send_initial,
            )
        }
    })
}

/// One model's session: its action worker, channel, stores and editor. Its
/// pictures and controls are addressed to the model, so they reach the right
/// devices whichever session the window shows.
fn build_session(
    host: &SessionHost,
    model: &'static sdeck_plus::device_model::DeviceModel,
    opened: feature_runtime::OpenedSession,
    send_initial: bool,
) -> Result<feature_runtime::Created, String> {
    let feature_runtime::OpenedSession {
        layers,
        artwork: opened_artwork,
        organization,
        obs,
    } = opened;
    let layers = Rc::new(RefCell::new(layers));
    let (events, receiver) = mpsc::channel();
    let (artwork_sender, device_sender) = host
        .lifecycle
        .borrow()
        .hid
        .as_ref()
        .map(|hid| hid.model_senders(model))
        .ok_or("the device monitor is closed")?;
    let (layer_sender, layer_receiver) = mpsc::channel::<LayerCommand>();
    let layer_stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let layer_root = layers.borrow().root().to_owned();
    let worker = {
        let (results, stop) = (events.clone(), layer_stop.clone());
        thread::Builder::new()
            .name("layer-worker".into())
            .spawn(move || {
                feature_runtime::run_worker_at(layer_receiver, results, stop, Some(layer_root));
            })
            .map_err(|error| error.to_string())?
    };
    host.lifecycle.borrow_mut().workers.push(LayerWorker {
        sender: layer_sender.clone(),
        handle: worker,
        stop: layer_stop,
    });

    let (store, artwork_error) = match opened_artwork {
        Ok(store) => (Some(store), None),
        Err(error) => (None, Some(format!("Could not open or migrate artwork: {error}. Artwork writes and layer removal are disabled. Check permissions and repair the artwork manifest/assets in the app data directory, then restart. Original files have not been replaced."))),
    };
    let artwork = ArtworkUi {
        store: Rc::new(RefCell::new(store)),
        layers: layers.clone(),
        pictures: Rc::new(RefCell::new(Vec::new())),
        output: artwork_sender,
        last_layer: Rc::new(RefCell::new(None)),
        chooser_owners: Rc::new(RefCell::new(std::collections::BTreeMap::new())),
        selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
        text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
        info: Rc::default(),
    };
    let body = studio::build_body(
        host.window.clone(),
        layers,
        artwork.clone(),
        layer_sender,
        BodyHost {
            toast: host.toast.clone(),
            shell: host.shell,
            banners: host.banners,
            plugins: Some(host.plugins),
            guide_dismissed: host.guide_dismissed,
        },
        send_initial,
    );
    // Editing is switched off on the body's editor alone: the header stays usable, and the
    // banner over the editor can be read.
    body.feature_runtime
        .attach_configuration_root(body.editing.upcast_ref());
    match body.feature_runtime.start_plugins(&events) {
        Ok(Some(worker)) => host.lifecycle.borrow_mut().plugin_workers.push(worker),
        Ok(None) => {}
        Err(error) => eprintln!("Could not start the plugin worker: {error}"),
    }
    match body.feature_runtime.start_plugin_values(&events) {
        Ok(Some(worker)) => host.lifecycle.borrow_mut().plugin_workers.push(worker),
        Ok(None) => {}
        Err(error) => eprintln!("Could not start the plugin value worker: {error}"),
    }
    body.feature_runtime
        .configure(organization, obs, device_sender, events);
    let surface = EventSurface::new(host.labels, host.toast, &body, &artwork);
    host.flushers
        .borrow_mut()
        .push(body.feature_runtime.clone());
    Ok(feature_runtime::Created {
        session: feature_runtime::Session::new(model, body, surface, receiver),
        artwork_error,
    })
}

/// One model's complete editor: everything below the header.
pub(crate) struct Body {
    pub(crate) root: GtkBox,
    /// The editor inside `root`: everything but the banner that says why it does not respond.
    pub(crate) editing: GtkBox,
    pub(crate) preview: Rc<preview::PreviewView>,
    pub(crate) touch_status: Label,
    pub(crate) feature_runtime: feature_runtime::FeatureRuntime,
    /// The frame of the panels. It never scrolls: the window cannot get smaller than
    /// the panels, and each panel scrolls inside itself.
    #[cfg(test)]
    pub(crate) content_scroll: gtk::ScrolledWindow,
    // Keep the weakly referenced editor callbacks alive with the body.
    pub(crate) _text_editor: Rc<button_text_editor::ButtonTextEditor>,
    pub(crate) _panel: Rc<studio::Panel>,
    #[cfg(test)]
    pub(crate) layer_picker: gtk::DropDown,
    #[cfg(test)]
    pub(crate) binding_ui: BindingUi,
    #[cfg(test)]
    #[cfg(test)]
    pub(crate) artwork_section: GtkBox,
    #[cfg(test)]
    pub(crate) target_picker: gtk::DropDown,
}

/// The shared window parts a body is built into.
pub(crate) struct BodyHost<'a> {
    pub(crate) toast: ui::Toast,
    pub(crate) shell: &'a GtkBox,
    /// Where the window tells what needs no decision.
    pub(crate) banners: &'a studio::banners::Banners,
    /// Whether the empty page guide was dismissed, shared by every session.
    pub(crate) guide_dismissed: &'a Rc<Cell<bool>>,
    /// What the plugin sidebar is wired to before anything is built from it; a body built
    /// without a window around it (tests) has none and loads no plugins.
    pub(crate) plugins: Option<&'a feature_runtime::PluginSidebars>,
}
