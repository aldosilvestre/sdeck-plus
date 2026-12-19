//! Values that plugin actions report for the controls they are bound to.
use crate::{
    plugin_runtime::{Admitted, QueryRequest, QuerySender, Rejected},
    ArtworkTarget, ArtworkUi,
};
use gtk::glib;
use sdeck_plus::{
    features::FeatureAction,
    info::{Glyph, InfoSource, InfoValue, InformationBinding},
    layers::{Action, Trigger},
    plugins::{PluginBinding, PluginDisplay, PluginValueBinding, QueryOutcome},
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How often the refresh timer looks at the controls. A value's interval is a multiple of a
/// second, so a half-second step keeps a tick within half a second of its due time.
pub(crate) const REFRESH_STEP: Duration = Duration::from_millis(500);

/// What a key or touch section shows from a binding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Shown {
    /// An explicit live-information choice.
    Info(InfoSource),
    /// The value a plugin action with a display reports.
    Plugin(PluginBinding),
    /// A standalone plugin value, with the settings of this control.
    PluginValue(PluginValueBinding),
    /// The live signal peak of the named OBS input.
    ObsMeter(String),
    /// The fader level and mute state of the named OBS input.
    ObsVolume(String),
}

impl From<PluginDisplay> for Shown {
    fn from(display: PluginDisplay) -> Self {
        match display {
            PluginDisplay::Action(binding) => Self::Plugin(binding),
            PluginDisplay::Value(binding) => Self::PluginValue(binding),
        }
    }
}

/// What the enabled plugins declare about the values they report; rebuilt from the manifests
/// whenever the plugin list changes (`PluginHub::value_catalog`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ValueCatalog {
    /// `(plugin id, value id)` of every enabled value that can be chosen without an action.
    pub(crate) standalone: BTreeSet<(String, String)>,
    /// Seconds between two queries of the value an enabled action displays, by
    /// `(plugin id, action id)`; only for values that declare `refresh_seconds`.
    pub(crate) action_refresh: BTreeMap<(String, String), u32>,
    /// The same for enabled standalone values, by `(plugin id, value id)`.
    pub(crate) value_refresh: BTreeMap<(String, String), u32>,
}

impl ValueCatalog {
    /// Whether any enabled value asks to be refreshed.
    pub(crate) fn refreshes(&self) -> bool {
        !self.action_refresh.is_empty() || !self.value_refresh.is_empty()
    }

    fn interval(&self, display: &PluginDisplay) -> Option<Duration> {
        let seconds = match display {
            PluginDisplay::Action(binding) => self
                .action_refresh
                .get(&(binding.plugin_id.clone(), binding.action_id.clone())),
            PluginDisplay::Value(binding) => self
                .value_refresh
                .get(&(binding.plugin_id.clone(), binding.value_id.clone())),
        }?;
        Some(Duration::from_secs(u64::from(*seconds)))
    }
}

/// A query handed to the worker whose answer has not come back: the control and what it asked.
type Pending = (String, ArtworkTarget, PluginDisplay);

/// When a control showing a value that refreshes is asked again.
struct Scheduled {
    display: PluginDisplay,
    due: Instant,
}

/// In-memory answers of plugins; never stored in any configuration.
#[derive(Default)]
pub(crate) struct PluginValues {
    displays: BTreeSet<(String, String)>,
    catalog: ValueCatalog,
    /// Default images of the enabled plugins' actions, by `(plugin id, action id)`; never
    /// copied into the artwork store.
    images: BTreeMap<(String, String), PathBuf>,
    values: HashMap<(String, ArtworkTarget), (PluginDisplay, InfoValue)>,
    queries: Option<QuerySender>,
    /// Queries the worker holds that have not answered yet, counted per control and request.
    pending: Vec<(Pending, usize)>,
    /// The next periodic query of each control on the active page that shows a value which
    /// refreshes.
    scheduled: HashMap<(String, ArtworkTarget), Scheduled>,
    /// Whether a device of this session is connected; only then is anything refreshed.
    live: bool,
    /// The GTK timer that drives [`ArtworkUi::plugin_refresh_tick`], while any value refreshes.
    timer: Option<glib::SourceId>,
}

impl PluginValues {
    /// A request was queued: its answer is awaited.
    fn expect(&mut self, key: Pending) {
        match self.pending.iter_mut().find(|(known, _)| *known == key) {
            Some((_, count)) => *count += 1,
            None => self.pending.push((key, 1)),
        }
    }

    /// An answer came back for `key`.
    fn answered(&mut self, key: &Pending) {
        if let Some(at) = self.pending.iter().position(|(known, _)| known == key) {
            self.pending[at].1 -= 1;
            if self.pending[at].1 == 0 {
                self.pending.remove(at);
            }
        }
    }

    /// Whether any query of the control is still unanswered, whatever it asked.
    fn is_awaiting(&self, layer: &str, target: ArtworkTarget) -> bool {
        self.pending
            .iter()
            .any(|((on, shown, _), _)| on == layer && *shown == target)
    }
}

/// Shown until a plugin has answered.
fn placeholder() -> InfoValue {
    InfoValue::text(Glyph::None, "...")
}

impl ArtworkUi {
    /// Replaces the enabled plugin actions that declare a display; the answers kept so far
    /// are forgotten when the set changes. Returns whether it changed.
    pub(crate) fn set_plugin_displays(&self, displays: BTreeSet<(String, String)>) -> bool {
        let mut info = self.info.borrow_mut();
        if info.plugin.displays == displays {
            return false;
        }
        info.plugin.displays = displays;
        info.plugin.values.clear();
        true
    }

    /// Replaces what the enabled plugins declare about standalone and refreshing values (see
    /// `PluginHub::value_catalog`); the answers kept so far are forgotten when it changes.
    /// Returns whether it changed.
    pub(crate) fn set_plugin_values(&self, catalog: ValueCatalog) -> bool {
        let mut info = self.info.borrow_mut();
        if info.plugin.catalog == catalog {
            return false;
        }
        info.plugin.catalog = catalog;
        info.plugin.values.clear();
        info.plugin.scheduled.clear();
        true
    }

    /// Replaces the default images of the enabled plugins' actions (see
    /// `PluginHub::action_images`). Returns whether they changed.
    pub(crate) fn set_plugin_images(&self, images: BTreeMap<(String, String), PathBuf>) -> bool {
        let mut info = self.info.borrow_mut();
        if info.plugin.images == images {
            return false;
        }
        info.plugin.images = images;
        true
    }

    /// The default image of the enabled plugin action that a key or touch section stands for on
    /// `layer` (see `ArtworkUi::control_action`). The control shows it only where it has no
    /// picture of its own (see `ArtworkUi::drawn_background`).
    pub(crate) fn plugin_image(&self, layer: &str, target: ArtworkTarget) -> Option<PathBuf> {
        if self.info.borrow().plugin.images.is_empty() {
            return None;
        }
        let Some(Action::Feature(FeatureAction::Plugin(binding))) =
            self.control_action(layer, target)
        else {
            return None;
        };
        self.info
            .borrow()
            .plugin
            .images
            .get(&(binding.plugin_id, binding.action_id))
            .cloned()
    }

    /// Forgets every answer of plugin `plugin`, which was removed: none of them is drawn again,
    /// and none of its controls is asked again.
    pub(crate) fn forget_plugin_values(&self, plugin: &str) {
        let mut info = self.info.borrow_mut();
        info.plugin
            .values
            .retain(|_, (display, _)| display.plugin_id() != plugin);
        info.plugin
            .scheduled
            .retain(|_, scheduled| scheduled.display.plugin_id() != plugin);
    }

    pub(crate) fn set_plugin_queries(&self, queries: QuerySender) {
        let mut info = self.info.borrow_mut();
        info.plugin.queries = Some(queries);
        // A new worker starts with nothing waiting.
        info.plugin.pending.clear();
        info.plugin.scheduled.clear();
    }

    /// Says whether a device of this session is connected. Values that refresh are asked again
    /// only while one is; with none, nothing is scheduled.
    pub(crate) fn set_plugin_refresh_live(&self, live: bool) {
        let mut info = self.info.borrow_mut();
        info.plugin.live = live;
        if !live {
            info.plugin.scheduled.clear();
        }
    }

    /// The plugin binding under `trigger`, when its action is enabled and declares a display.
    fn displaying_binding(&self, layer: &str, trigger: &Trigger) -> Option<PluginBinding> {
        let Some(Action::Feature(FeatureAction::Plugin(binding))) =
            self.layers.borrow().binding(layer, trigger)
        else {
            return None;
        };
        let key = (binding.plugin_id.clone(), binding.action_id.clone());
        self.info
            .borrow()
            .plugin
            .displays
            .contains(&key)
            .then_some(binding)
    }

    /// An explicitly selected plugin value wins over an action's value. Only an enabled action
    /// that still declares a display, or an enabled value that still stands alone, is
    /// queryable; a missing or disabled choice stays stored but draws nothing and is never run.
    fn available_display(&self, display: PluginDisplay) -> Option<PluginDisplay> {
        let info = self.info.borrow();
        let available = match &display {
            PluginDisplay::Action(binding) => info
                .plugin
                .displays
                .contains(&(binding.plugin_id.clone(), binding.action_id.clone())),
            PluginDisplay::Value(binding) => info
                .plugin
                .catalog
                .standalone
                .contains(&(binding.plugin_id.clone(), binding.value_id.clone())),
        };
        available.then_some(display)
    }

    /// The plugin display a touch section shows, unless another information choice covers it.
    /// The triggers are those whose live information it shows, in the same order
    /// (`LayerStore::section_triggers`): a merged section shows its own tap's or hold's
    /// value, never that of the dials under it.
    fn zone_plugin(&self, layer: &str, zone: u8) -> Option<PluginDisplay> {
        let store = self.layers.borrow();
        if store.zone_info_source(layer, zone).is_some() {
            return None;
        }
        if let Some(binding) = store.zone_information(layer, zone) {
            return match binding {
                InformationBinding::Plugin { binding } => {
                    self.available_display(PluginDisplay::Action(binding))
                }
                InformationBinding::PluginValue { binding } => {
                    self.available_display(PluginDisplay::Value(binding))
                }
                InformationBinding::ObsMeter { .. } | InformationBinding::ObsVolume { .. } => None,
            };
        }
        let triggers = store.section_triggers(layer, zone);
        drop(store);
        triggers
            .iter()
            .find_map(|trigger| self.displaying_binding(layer, trigger))
            .map(PluginDisplay::Action)
    }

    /// Everything a key or touch section asks a plugin for on `layer`, in key, section, window
    /// order. A control with an explicit live-information choice is not one of them: that
    /// choice wins.
    fn plugin_displays(&self, layer: &str) -> Vec<(ArtworkTarget, PluginDisplay)> {
        {
            let info = self.info.borrow();
            if info.plugin.displays.is_empty() && info.plugin.catalog.standalone.is_empty() {
                return Vec::new();
            }
        }
        let model = self.layers.borrow().model();
        let keys = model.key_numbers().filter_map(|key| {
            let trigger = Trigger::KeyPress(key);
            let explicit = {
                let layers = self.layers.borrow();
                if layers.info_source(layer, &trigger).is_some() {
                    return None;
                }
                layers.information(layer, &trigger)
            };
            let display = match explicit {
                Some(InformationBinding::Plugin { binding }) => PluginDisplay::Action(binding),
                Some(InformationBinding::PluginValue { binding }) => PluginDisplay::Value(binding),
                Some(
                    InformationBinding::ObsMeter { .. } | InformationBinding::ObsVolume { .. },
                ) => return None,
                None => PluginDisplay::Action(self.displaying_binding(layer, &trigger)?),
            };
            Some((ArtworkTarget::Keypad(key), self.available_display(display)?))
        });
        let zones = model.zone_numbers().filter_map(|zone| {
            Some((
                ArtworkTarget::EncoderZone(zone),
                self.zone_plugin(layer, zone)?,
            ))
        });
        let window = if model.has_info_window() {
            let trigger = Trigger::Window;
            let store = self.layers.borrow();
            if store.info_source(layer, &trigger).is_some() {
                None
            } else {
                match store.information(layer, &trigger) {
                    Some(InformationBinding::Plugin { binding }) => {
                        self.available_display(PluginDisplay::Action(binding))
                    }
                    Some(InformationBinding::PluginValue { binding }) => {
                        self.available_display(PluginDisplay::Value(binding))
                    }
                    _ => None,
                }
                .map(|display| (ArtworkTarget::TouchStripBackground, display))
            }
        } else {
            None
        };
        keys.chain(zones).chain(window).collect()
    }

    /// Keys and touch sections that show the value of a plugin action on `layer`. A control
    /// with an explicit live-information choice is not one of them: that choice wins.
    #[cfg(test)]
    pub(crate) fn plugin_targets(&self, layer: &str) -> Vec<(ArtworkTarget, PluginBinding)> {
        self.plugin_displays(layer)
            .into_iter()
            .filter_map(|(target, display)| match display {
                PluginDisplay::Action(binding) => Some((target, binding)),
                PluginDisplay::Value(_) => None,
            })
            .collect()
    }

    /// Everything a key or touch section draws instead of its usual picture on `layer`.
    pub(crate) fn shown_targets(&self, layer: &str) -> Vec<(ArtworkTarget, Shown)> {
        let mut shown: Vec<_> = self
            .info_targets(layer)
            .into_iter()
            .map(|(target, source)| (target, Shown::Info(source)))
            .chain(
                self.plugin_displays(layer)
                    .into_iter()
                    .map(|(target, display)| (target, Shown::from(display))),
            )
            .collect();
        shown.extend(
            self.obs_meter_targets(layer)
                .into_iter()
                .map(|(target, name)| (target, Shown::ObsMeter(name))),
        );
        shown.extend(
            self.obs_volume_targets(layer)
                .into_iter()
                .map(|(target, name)| (target, Shown::ObsVolume(name))),
        );
        shown.sort_by_key(|(target, _)| match target {
            ArtworkTarget::Keypad(key) => (0, *key),
            ArtworkTarget::EncoderZone(zone) => (1, *zone),
            ArtworkTarget::TouchStripBackground => (2, 0),
        });
        shown
    }

    /// What a touch section shows on `layer`, if anything.
    pub(crate) fn zone_shown(&self, layer: &str, zone: u8) -> Option<Shown> {
        let store = self.layers.borrow();
        if let Some(source) = store.zone_info_source(layer, zone) {
            return Some(Shown::Info(source));
        }
        match store.zone_information(layer, zone) {
            Some(InformationBinding::ObsMeter { input }) => return Some(Shown::ObsMeter(input)),
            Some(InformationBinding::ObsVolume { input }) => return Some(Shown::ObsVolume(input)),
            _ => {}
        }
        drop(store);
        self.zone_plugin(layer, zone).map(Shown::from)
    }

    /// The picture value for one shown thing: the reading, or the plugin's latest answer
    /// (a placeholder until it has answered).
    pub(crate) fn shown_value(
        &self,
        layer: &str,
        target: ArtworkTarget,
        shown: &Shown,
    ) -> InfoValue {
        match shown {
            Shown::ObsMeter(name) => self
                .info
                .borrow()
                .obs_meters
                .get(name)
                .cloned()
                .unwrap_or_else(placeholder),
            Shown::ObsVolume(name) => self
                .info
                .borrow()
                .obs_volumes
                .get(name)
                .cloned()
                .unwrap_or_else(placeholder),
            Shown::Info(source) => self.info_value(*source),
            Shown::Plugin(binding) => self.plugin_value(layer, target, binding),
            Shown::PluginValue(binding) => {
                self.display_value(layer, target, &PluginDisplay::Value(binding.clone()))
            }
        }
    }

    pub(crate) fn plugin_value(
        &self,
        layer: &str,
        target: ArtworkTarget,
        binding: &PluginBinding,
    ) -> InfoValue {
        self.display_value(layer, target, &PluginDisplay::Action(binding.clone()))
    }

    /// The latest answer for `display` on one control, a placeholder until it has answered.
    fn display_value(
        &self,
        layer: &str,
        target: ArtworkTarget,
        display: &PluginDisplay,
    ) -> InfoValue {
        self.info
            .borrow()
            .plugin
            .values
            .get(&(layer.to_owned(), target))
            .filter(|(answered, _)| answered == display)
            .map_or_else(placeholder, |(_, value)| value.clone())
    }

    /// Stores a plugin's answer for one control and redraws just that control, in the window
    /// and on the device. An answer for a control that no longer shows that binding is stale
    /// and dropped, as is one the control's live information or a countdown covers.
    pub(crate) fn update_plugin_value(
        &self,
        layer: String,
        target: ArtworkTarget,
        binding: impl Into<PluginDisplay>,
        result: Result<QueryOutcome, String>,
    ) {
        let display = binding.into();
        self.settle(&layer, target, &display);
        let current = self
            .plugin_displays(&layer)
            .iter()
            .any(|(shown, bound)| *shown == target && *bound == display);
        if !current {
            return;
        }
        let value = match result {
            Ok(outcome) => InfoValue {
                level: outcome.level,
                detail: outcome.detail.unwrap_or_default(),
                ..InfoValue::text(Glyph::None, &outcome.headline)
            },
            Err(_) => InfoValue {
                inactive: true,
                ..InfoValue::text(Glyph::None, "--")
            },
        };
        let previous = self
            .info
            .borrow_mut()
            .plugin
            .values
            .insert((layer.clone(), target), (display.clone(), value.clone()));
        if previous.is_some_and(|(bound, shown)| bound == display && shown == value) {
            return;
        }
        if self.layers.borrow().active() != layer || self.countdown_shows(&layer, target) {
            return;
        }
        self.paint_info_preview(target, &value);
        self.send_merged(
            &layer,
            self.shown_command(&layer, target, &Shown::from(display)),
        );
    }

    /// Asks the plugins for the values of the controls on `layer`; with `plugin`, only the
    /// controls of that plugin. Answers arrive later as [`MonitorEvent::PluginValue`].
    pub(crate) fn request_plugin_values(&self, layer: &str, plugin: Option<&str>) {
        self.request_plugin_values_at(layer, plugin, Instant::now());
    }

    /// [`Self::request_plugin_values`] at the instant `now`: a control whose value refreshes is
    /// next asked one interval after it.
    pub(crate) fn request_plugin_values_at(&self, layer: &str, plugin: Option<&str>, now: Instant) {
        let Some(queries) = self.info.borrow().plugin.queries.clone() else {
            return;
        };
        for (target, display) in self.plugin_displays(layer) {
            if plugin.is_some_and(|plugin| plugin != display.plugin_id()) {
                continue;
            }
            let request = QueryRequest {
                layer: layer.to_owned(),
                target,
                binding: display.clone(),
            };
            match queries.submit(request) {
                Ok(admitted) => self.asked(layer, target, display, admitted, now),
                Err(error) => eprintln!("A plugin value was not requested: {error:?}"),
            }
        }
    }

    /// A plugin finished an action: what it shows may have changed, so ask again.
    pub(crate) fn plugin_finished(&self, plugin: &str) {
        let layer = self.layers.borrow().active().to_owned();
        self.request_plugin_values(&layer, Some(plugin));
    }

    /// Notes a request the worker accepted: it is outstanding until its answer comes back, and
    /// a value that refreshes is next asked one interval after `now`.
    fn asked(
        &self,
        layer: &str,
        target: ArtworkTarget,
        display: PluginDisplay,
        admitted: Admitted,
        now: Instant,
    ) {
        let mut info = self.info.borrow_mut();
        if admitted == Admitted::Queued {
            info.plugin
                .expect((layer.to_owned(), target, display.clone()));
        }
        if let Some(interval) = info.plugin.catalog.interval(&display) {
            info.plugin.scheduled.insert(
                (layer.to_owned(), target),
                Scheduled {
                    display,
                    due: now + interval,
                },
            );
        }
    }

    /// An answer came back: one request fewer is outstanding for that control.
    fn settle(&self, layer: &str, target: ArtworkTarget, display: &PluginDisplay) {
        let key = (layer.to_owned(), target, display.clone());
        self.info.borrow_mut().plugin.answered(&key);
    }

    /// Asks again, at the instant `now`, the controls on the active page whose value has a
    /// refresh interval that has run out. Nothing is asked unless a device of the session is
    /// connected, and for a control:
    ///
    /// - never while its previous query is still outstanding, and
    /// - never into a busy queue (see [`QuerySender::submit_periodic`]): the tick is skipped, not
    ///   made up, and the control is asked at its next interval.
    ///
    /// A control that left the page, lost its binding, changed what it shows or whose plugin was
    /// disabled or removed stops being asked. A failed query shows the usual unavailable picture
    /// and is tried again only at the next interval.
    pub(crate) fn plugin_refresh_tick(&self, now: Instant) {
        let (queries, live, refreshes) = {
            let info = self.info.borrow();
            (
                info.plugin.queries.clone(),
                info.plugin.live,
                info.plugin.catalog.refreshes(),
            )
        };
        let Some(queries) = queries.filter(|_| live && refreshes) else {
            self.info.borrow_mut().plugin.scheduled.clear();
            return;
        };
        let layer = self.layers.borrow().active().to_owned();
        let wanted: Vec<_> = {
            let displays = self.plugin_displays(&layer);
            let info = self.info.borrow();
            displays
                .into_iter()
                .filter_map(|(target, display)| {
                    let interval = info.plugin.catalog.interval(&display)?;
                    Some((target, display, interval))
                })
                .collect()
        };
        let mut due = Vec::new();
        {
            let mut info = self.info.borrow_mut();
            info.plugin.scheduled.retain(|(on, target), scheduled| {
                *on == layer
                    && wanted
                        .iter()
                        .any(|(shown, display, _)| shown == target && *display == scheduled.display)
            });
            for (target, display, interval) in wanted {
                let key = (layer.clone(), target);
                let entry = info
                    .plugin
                    .scheduled
                    .entry(key)
                    .or_insert_with(|| Scheduled {
                        display: display.clone(),
                        due: now + interval,
                    });
                if now < entry.due {
                    continue;
                }
                entry.due = now + interval;
                if !info.plugin.is_awaiting(&layer, target) {
                    due.push(QueryRequest {
                        layer: layer.clone(),
                        target,
                        binding: display,
                    });
                }
            }
        }
        for request in due {
            let (target, display) = (request.target, request.binding.clone());
            match queries.submit_periodic(request) {
                Ok(admitted) => {
                    if admitted == Admitted::Queued {
                        self.info
                            .borrow_mut()
                            .plugin
                            .expect((layer.clone(), target, display));
                    }
                }
                // The queue is busy: this tick is skipped.
                Err(Rejected::Busy) => {}
                Err(Rejected::Stopped) => break,
            }
        }
    }

    /// Whether any enabled value asks to be refreshed.
    pub(crate) fn plugin_refresh_wanted(&self) -> bool {
        let info = self.info.borrow();
        info.plugin.catalog.refreshes() && info.plugin.queries.is_some()
    }

    /// Test hook: whether the refresh timer is running.
    #[cfg(test)]
    pub(crate) fn plugin_refresh_timer_running(&self) -> bool {
        self.info.borrow().plugin.timer.is_some()
    }

    /// Starts the timer that drives [`Self::plugin_refresh_tick`] while any enabled value
    /// refreshes, and ends it when none does, so a plugin list without `refresh_seconds` has no
    /// timer at all. Call it on the GTK thread after the plugin list or the worker changed.
    pub(crate) fn sync_plugin_refresh_timer(&self) {
        let wanted = self.plugin_refresh_wanted();
        let running = self.info.borrow().plugin.timer.is_some();
        if wanted && !running {
            let ui = self.clone();
            let timer = glib::timeout_add_local(REFRESH_STEP, move || ui.refresh_timer_fired());
            self.info.borrow_mut().plugin.timer = Some(timer);
        } else if !wanted && running {
            let mut info = self.info.borrow_mut();
            if let Some(timer) = info.plugin.timer.take() {
                timer.remove();
            }
            info.plugin.scheduled.clear();
        }
    }

    /// One step of the refresh timer; it ends with the session (the worker stopped) or when
    /// nothing refreshes any more.
    fn refresh_timer_fired(&self) -> glib::ControlFlow {
        if !self.plugin_refresh_wanted()
            || self
                .info
                .borrow()
                .plugin
                .queries
                .as_ref()
                .is_none_or(QuerySender::is_stopped)
        {
            let mut info = self.info.borrow_mut();
            // The source ends with this return: forget its id instead of removing it again.
            info.plugin.timer = None;
            info.plugin.scheduled.clear();
            return glib::ControlFlow::Break;
        }
        self.plugin_refresh_tick(Instant::now());
        glib::ControlFlow::Continue
    }
}
