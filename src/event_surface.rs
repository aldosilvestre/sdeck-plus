//! What a model's events are applied to (its editor, the preview that mirrors the device and
//! the connection labels) and the preview's feedback for live input.

use crate::{
    appearance_label, feature_runtime, preview, show_connection_state, ui, ArtworkUi, Body,
};
#[cfg(test)]
use crate::{LayerCommand, MonitorWidgets};
use gtk::{glib, prelude::*, Label};
use sdeck_plus::{
    event_api::MonitorEvent,
    layers::{LayerStore, SectionSpan},
    preview_layout::ControlRef,
    protocol,
};
#[cfg(test)]
use std::sync::mpsc;
use std::{cell::RefCell, rc::Rc, time::Duration};

/// One running total per dial of the widest supported model.
pub(crate) fn dial_totals() -> RefCell<Vec<i64>> {
    let dials = sdeck_plus::device_model::DeviceModel::supported()
        .map(|model| usize::from(model.dials))
        .max()
        .unwrap_or_default();
    RefCell::new(vec![0; dials])
}

/// What a model's events are applied to: its editor, the preview that mirrors
/// the device, and the window's connection labels.
pub(crate) struct EventSurface {
    pub(crate) status: Label,
    pub(crate) connection_detail: Label,
    pub(crate) toast: ui::Toast,
    pub(crate) feature_runtime: feature_runtime::FeatureRuntime,
    pub(crate) preview: Rc<preview::PreviewView>,
    pub(crate) touch_status: Label,
    pub(crate) artwork: ArtworkUi,
    pub(crate) ticks: RefCell<Vec<i64>>,
}

impl EventSurface {
    pub(crate) fn new(
        header: (&Label, &Label),
        toast: &ui::Toast,
        body: &Body,
        artwork: &ArtworkUi,
    ) -> Self {
        Self {
            status: header.0.clone(),
            connection_detail: header.1.clone(),
            toast: toast.clone(),
            feature_runtime: body.feature_runtime.clone(),
            preview: body.preview.clone(),
            touch_status: body.touch_status.clone(),
            artwork: artwork.clone(),
            ticks: dial_totals(),
        }
    }

    /// A failure of a picture or a worker: on the session's status line until dismissed, and
    /// in the toast too when another session is on screen.
    fn alert(&self, message: &str) {
        self.feature_runtime.report(message, true);
        if self
            .feature_runtime
            .sidebar_root()
            .is_some_and(|root| !root.is_mapped())
        {
            self.toast.show(message, true);
        }
    }

    /// Apply a batch: focus changes first, so everything after them already
    /// sees the focused application.
    pub(crate) fn apply_all(&self, events: Vec<MonitorEvent>, accepts_input: bool) {
        for event in &events {
            if let MonitorEvent::ApplicationFocus(result) = event {
                self.feature_runtime.focus_changed(result.clone());
            }
        }
        for event in events {
            self.apply(event, accepts_input);
        }
    }

    /// One event, except focus (see [`Self::apply_all`]). Connection reports
    /// are only handled here for a window that serves a single model; the
    /// session registry handles them itself.
    pub(crate) fn apply(&self, message: MonitorEvent, accepts_input: bool) {
        let Self {
            status,
            connection_detail,
            toast,
            feature_runtime,
            preview,
            touch_status,
            artwork,
            ticks,
        } = self;
        match message {
            MonitorEvent::ApplicationFocus(_) => {}
            MonitorEvent::Heartbeat => {}
            MonitorEvent::ActionDispatched => {
                feature_runtime.sync_info_from(&artwork.layers.borrow());
            }
            MonitorEvent::ConfigurationExportResult { path, result } => {
                let failed = result.is_err();
                feature_runtime.complete_configuration_export(&path, result);
                toast.show(&feature_runtime.status.text(), failed);
            }
            MonitorEvent::ConfigurationImportResult { root, result } => {
                let imported = feature_runtime.complete_configuration_import(&root, result);
                toast.show(&feature_runtime.status.text(), !imported);
            }
            MonitorEvent::KeySwapResult {
                layer,
                first,
                second,
                result,
            } => {
                feature_runtime.complete_key_swap(&layer, first, second, result);
            }
            MonitorEvent::SectionMergeResult {
                layer,
                first,
                last,
                result,
            } => {
                feature_runtime.complete_section_merge(&layer, first, last, result);
            }
            MonitorEvent::Connection(state) => {
                if !state.is_connected() {
                    feature_runtime.cancel_key_holds();
                }
                let connected = show_connection_state(status, connection_detail, &state, None);
                if connected {
                    artwork.refresh(true);
                }
            }
            MonitorEvent::Input { event, .. } => {
                if accepts_input {
                    feature_runtime.execute_input(&event);
                }
                match event {
                    protocol::Event::Key { index, pressed } => {
                        if let Some(label) = preview.key_label(index) {
                            label.set_text(&format!(
                                "KEY {} · {}",
                                index + 1,
                                if pressed { "PRESSED" } else { "IDLE" }
                            ));
                            set_active(&label, pressed);
                        }
                        // A touch button is reported as an index after the keys.
                        let widget = match preview.model().touch_button_at(index) {
                            Some(number) => preview.control(ControlRef::TouchButton(number)),
                            None => control_at(preview, ControlRef::Key, index),
                        };
                        if let Some(widget) = widget {
                            set_pressed(&widget, pressed);
                        }
                    }
                    protocol::Event::EncoderButton { index, pressed } => {
                        if let Some(label) = preview.dial_label(index) {
                            label.set_text(&format!(
                                "DIAL {}\n{} · {} ticks",
                                index + 1,
                                if pressed { "PRESSED" } else { "IDLE" },
                                ticks.borrow().get(index).copied().unwrap_or_default()
                            ));
                            set_active(&label, pressed);
                        }
                        if let Some(widget) = control_at(preview, ControlRef::Dial, index) {
                            set_pressed(&widget, pressed);
                        }
                    }
                    protocol::Event::Rotation {
                        index,
                        ticks: delta,
                    } => {
                        let mut totals = ticks.borrow_mut();
                        let total = totals.get_mut(index).map(|total| {
                            *total += i64::from(delta);
                            *total
                        });
                        if let Some(label) = preview.dial_label(index) {
                            label.set_text(&format!(
                                "DIAL {}\n{} ticks · {delta:+}",
                                index + 1,
                                total.unwrap_or_default()
                            ));
                        }
                        if let Some(widget) = control_at(preview, ControlRef::Dial, index) {
                            flash(&widget, "control-rotated");
                        }
                    }
                    protocol::Event::TouchTap { x, y } => {
                        touch_status.set_text(&format!("TAP     ·     X {x}   /   Y {y}"));
                        flash_zones_in(
                            preview.model().zone_px().0,
                            &preview.zone_widgets(),
                            &active_merges(&artwork.layers),
                            x,
                            x,
                        );
                    }
                    protocol::Event::TouchPress { x, y } => {
                        touch_status.set_text(&format!("PRESS & HOLD     ·     X {x}   /   Y {y}"));
                        flash_zones_in(
                            preview.model().zone_px().0,
                            &preview.zone_widgets(),
                            &active_merges(&artwork.layers),
                            x,
                            x,
                        );
                    }
                    protocol::Event::TouchFlick {
                        start_x,
                        start_y,
                        end_x,
                        end_y,
                    } => {
                        touch_status.set_text(&format!(
                            "FLICK     ·     ({start_x}, {start_y})  →  ({end_x}, {end_y})"
                        ));
                        flash_zones_in(
                            preview.model().zone_px().0,
                            &preview.zone_widgets(),
                            &active_merges(&artwork.layers),
                            start_x.min(end_x),
                            start_x.max(end_x),
                        );
                    }
                }
            }
            MonitorEvent::ArtworkResult { target, result, .. } => match result {
                Ok(()) => {}
                Err(error) => {
                    let name = appearance_label(&artwork.layers.borrow(), target);
                    self.alert(&format!(
                        "Artwork update failed for {name} (local assignment retained): {error}",
                    ));
                }
            },
            MonitorEvent::DeviceResult { action, result, .. } => match result {
                Ok(()) => {
                    feature_runtime.report(&format!("Device: {} applied.", action.summary()), false)
                }
                Err(error) => feature_runtime.report(
                    &format!("Device: {} failed: {error}", action.summary()),
                    true,
                ),
            },
            MonitorEvent::AppEvent { name } => feature_runtime.report(&name, false),
            MonitorEvent::Info { source, value } => artwork.update_info(source, value),
            MonitorEvent::PluginValue {
                layer,
                target,
                binding,
                result,
            } => artwork.update_plugin_value(layer, target, binding, result),
            MonitorEvent::PluginFinished { plugin_id } => artwork.plugin_finished(&plugin_id),
            MonitorEvent::StepFinished { step, result } => {
                feature_runtime.step_finished(step, result);
            }
            MonitorEvent::BindingSaveResult(result) => {
                // A failed write is taken back and named by control before it is shown; a
                // success never replaces the "Saved" that offers Undo.
                feature_runtime.binding_save_answered(result);
            }
            MonitorEvent::Reconciled {
                result,
                on_disk,
                unwritten,
            } => {
                feature_runtime.closing_save_answered(result, on_disk, unwritten);
            }
            MonitorEvent::LayerSaveFailed(error) => {
                // In the toast, where the outcome of the write that closes it shows too.
                feature_runtime.report(&error, true);
                toast.show(&error, true);
                feature_runtime.layer_save_failed(&error);
            }
            MonitorEvent::ProfileSaveResult(result) => {
                let (message, failed) = match &result {
                    Ok(()) => ("Profile saved successfully.".to_owned(), false),
                    Err(error) => (format!("Could not save profile: {error}"), true),
                };
                feature_runtime.report_profile_save(&message, failed);
                // A success never replaces the "Saved" that offers Undo.
                toast.show_background(&message, failed);
                // Closed like any write outside an edit: written again, or named as at risk.
                if let Err(error) = result {
                    feature_runtime.layer_save_failed(&error);
                }
            }
            MonitorEvent::LayerError(error) => self.alert(&error),
        }
    }
}

/// [`EventSurface`] polling for a window whose model never changes.
#[cfg(test)]
pub(crate) fn start_event_updates(
    widgets: MonitorWidgets,
    receiver: mpsc::Receiver<MonitorEvent>,
    _layers: Rc<RefCell<LayerStore>>,
    artwork: ArtworkUi,
    _layer_sender: mpsc::Sender<LayerCommand>,
    _app_event_sender: mpsc::Sender<MonitorEvent>,
) -> glib::SourceId {
    // The tests' first-model snapshots must not keep the first preview alive.
    let widgets = {
        let mut widgets = widgets;
        widgets.key_labels.clear();
        widgets.encoder_labels.clear();
        widgets.key_widgets.clear();
        widgets.encoder_widgets.clear();
        widgets.zone_widgets.clear();
        widgets
    };
    let surface = EventSurface {
        status: widgets.status.clone(),
        connection_detail: widgets.connection_detail.clone(),
        toast: widgets.toast.clone(),
        feature_runtime: widgets.feature_runtime.clone(),
        preview: widgets.preview.clone(),
        touch_status: widgets.touch_status.clone(),
        artwork,
        ticks: dial_totals(),
    };
    glib::timeout_add_local(Duration::from_millis(40), move || {
        // The widgets live as long as the polling does.
        let _ = &widgets;
        surface.apply_all(receiver.try_iter().collect(), true);
        surface.feature_runtime.poll_key_holds();
        glib::ControlFlow::Continue
    })
}

/// The preview control for the zero-based input `index`, if the shown model
/// has it; input from controls it lacks is ignored.
fn control_at(
    preview: &preview::PreviewView,
    control: fn(u8) -> ControlRef,
    index: usize,
) -> Option<gtk::Widget> {
    let number = u8::try_from(index.checked_add(1)?).ok()?;
    preview.control(control(number))
}

pub(crate) fn set_pressed(widget: &gtk::Widget, pressed: bool) {
    if pressed {
        widget.add_css_class("control-pressed");
    } else {
        widget.remove_css_class("control-pressed");
    }
}

/// Briefly highlights a control for momentary input such as rotation or taps.
pub(crate) fn flash(widget: &gtk::Widget, class: &'static str) {
    widget.add_css_class(class);
    let widget = widget.downgrade();
    glib::timeout_add_local_once(Duration::from_millis(300), move || {
        if let Some(widget) = widget.upgrade() {
            widget.remove_css_class(class);
        }
    });
}

/// Flash the sections the touch from `from_x` to `to_x` crosses; sections the
/// preview has no widget for are ignored. A touch on a section of a merge
/// flashes the merge: the widget of its first section, which covers it.
fn flash_zones_in(
    zone_width: u32,
    zones: &[gtk::Widget],
    merged: &[SectionSpan],
    from_x: u16,
    to_x: u16,
) {
    let width = zone_width.max(1);
    let last = zones.len().saturating_sub(1);
    let section =
        |x: u16| usize::try_from(u32::from(x) / width).map_or(last, |zone| zone.min(last));
    let mut flashed = None;
    for zone in section(from_x)..=section(to_x) {
        let number = u8::try_from(zone + 1).unwrap_or(u8::MAX);
        let shown = merged
            .iter()
            .find(|span| span.contains(number))
            .map_or(number, |span| span.first);
        if flashed == Some(shown) {
            continue;
        }
        flashed = Some(shown);
        if let Some(widget) = zones.get(usize::from(shown) - 1) {
            flash(widget, "control-touched");
        }
    }
}

/// [`flash_zones_in`] for the Stream Deck +'s 200 px sections, none merged.
#[cfg(test)]
pub(crate) fn flash_zones(zones: &[gtk::Widget], from_x: u16, to_x: u16) {
    flash_zones_in(
        sdeck_plus::device_model::PLUS.zone_px().0,
        zones,
        &[],
        from_x,
        to_x,
    );
}

/// The merged touch sections of the page `layers` shows.
fn active_merges(layers: &RefCell<LayerStore>) -> Vec<SectionSpan> {
    let layers = layers.borrow();
    layers.merged_sections(layers.active()).to_vec()
}

pub(crate) fn set_active(label: &Label, active: bool) {
    // Hidden key/dial labels retain state; their surface renders the live highlight.
    if !label.is_visible() {
        if let Some(surface) = label.parent() {
            if active {
                surface.add_css_class("control-active");
            } else {
                surface.remove_css_class("control-active");
            }
        }
    }
    if active {
        label.add_css_class("control-active");
    } else {
        label.remove_css_class("control-active");
    }
}
