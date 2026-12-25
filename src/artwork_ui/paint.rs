//! Painting the preview's live information, scrolling titles and page indicators.

use super::{with_icon_under, ArtworkUi, PreviewTitle};
use gtk::{glib, prelude::*};
use sdeck_plus::local_artwork::ArtworkTarget;
use std::time::Duration;

impl ArtworkUi {
    /// Draw the same picture in the window's preview of `target`.
    pub(crate) fn paint_info_preview(
        &self,
        target: ArtworkTarget,
        value: &sdeck_plus::info::InfoValue,
    ) {
        self.paint_info_preview_at(target, value, std::time::Instant::now());
    }

    /// [`Self::paint_info_preview`] as of `now`: a scrolling title is drawn at
    /// its marquee phase, and keeps scrolling until something else shows.
    fn paint_info_preview_at(
        &self,
        target: ArtworkTarget,
        value: &sdeck_plus::info::InfoValue,
        now: std::time::Instant,
    ) {
        let layer = self.layers.borrow().active().to_owned();
        let model = self.layers.borrow().model();
        let extent = match target {
            ArtworkTarget::Keypad(_) => {
                sdeck_plus::info_render::marquee_extent_for(model, value, None)
            }
            ArtworkTarget::EncoderZone(zone) => {
                let layers = self.layers.borrow();
                sdeck_plus::info_render::marquee_extent_span_for(
                    model,
                    value,
                    layers.section_span(&layer, zone),
                    layers.section_indicators(&layer, zone),
                )
            }
            ArtworkTarget::TouchStripBackground if model.has_info_window() => {
                sdeck_plus::info_render::window_marquee_extent(model, value)
            }
            ArtworkTarget::TouchStripBackground => return,
        };
        let elapsed = self.preview_marquee_phase(target, value, extent, now);
        if let ArtworkTarget::EncoderZone(zone) = target {
            if self.indicated_zone(&layer, zone) {
                self.paint_touchscreen_zone(&layer, zone, Some(value), elapsed);
                return;
            }
        }
        let background = self.drawn_background(&layer, target);
        let image = match target {
            ArtworkTarget::Keypad(_) => sdeck_plus::info_render::compose_info_image_for(
                model,
                value,
                background.as_deref(),
                elapsed,
            ),
            ArtworkTarget::EncoderZone(zone) => sdeck_plus::info_render::compose_span_image_for(
                model,
                self.layers.borrow().section_span(&layer, zone),
                value,
                background.as_deref(),
                (false, false),
                elapsed,
            ),
            ArtworkTarget::TouchStripBackground => {
                sdeck_plus::info_render::compose_window_image_for(
                    model,
                    value,
                    background.as_deref(),
                    elapsed,
                )
            }
        };
        match image {
            Ok(image) => {
                let pictures = self.pictures.borrow();
                if let Some((_, picture)) = pictures.iter().find(|(shown, _)| *shown == target) {
                    picture.set_paintable(Some(&gtk::gdk::Texture::for_pixbuf(&image)));
                    picture.set_visible(true);
                }
            }
            Err(error) => eprintln!("Could not draw live information preview: {error}"),
        }
    }

    /// Follow the title `target` now shows, scrolling over `extent` (see
    /// `info_render::marquee_extent_for`): start or keep its marquee (and
    /// the timer) when it scrolls, forget it otherwise. Returns its phase.
    fn preview_marquee_phase(
        &self,
        target: ArtworkTarget,
        value: &sdeck_plus::info::InfoValue,
        extent: Option<(f64, f64)>,
        now: std::time::Instant,
    ) -> Duration {
        let mut info = self.info.borrow_mut();
        let marquee = &mut info.marquee;
        let Some(extent) = extent else {
            marquee.running.remove(&target);
            return Duration::ZERO;
        };
        let title = marquee
            .running
            .entry(target)
            .and_modify(|title| {
                if title.value != *value || title.extent != extent {
                    title.value = value.clone();
                    title.extent = extent;
                    title.started = now;
                }
            })
            .or_insert_with(|| PreviewTitle {
                value: value.clone(),
                extent,
                started: now,
                offset: 0.0,
            });
        let elapsed = now.saturating_duration_since(title.started);
        title.offset = sdeck_plus::info_render::marquee_offset(extent.0, extent.1, elapsed).round();
        let idle = marquee.timer.is_none();
        drop(info);
        if idle {
            let ui = self.clone();
            let timer = glib::timeout_add_local(Duration::from_millis(100), move || {
                ui.tick_preview_marquee(std::time::Instant::now())
            });
            self.info.borrow_mut().marquee.timer = Some(timer);
        }
        elapsed
    }

    /// Redraw the preview titles whose position moved by `now`. The timer
    /// stops once no title scrolls or their window is gone.
    pub(crate) fn tick_preview_marquee(&self, now: std::time::Instant) -> glib::ControlFlow {
        let layer = self.layers.borrow().active().to_owned();
        let shown = self.shown_targets(&layer);
        let running: Vec<_> = self
            .info
            .borrow()
            .marquee
            .running
            .iter()
            .map(|(target, title)| (*target, title.extent, title.started, title.offset))
            .collect();
        for (target, (full, column), started, offset) in running {
            let alive = self
                .pictures
                .borrow()
                .iter()
                .any(|(shown, picture)| *shown == target && picture.root().is_some());
            let source = shown
                .iter()
                .find(|(shown, _)| *shown == target)
                .map(|(_, source)| source);
            match source.filter(|_| alive && !self.countdown_shows(&layer, target)) {
                Some(source) => {
                    let elapsed = now.saturating_duration_since(started);
                    let moved =
                        sdeck_plus::info_render::marquee_offset(full, column, elapsed).round();
                    // A window hidden in the tray keeps its pictures; skip
                    // drawing them until they are shown again.
                    let visible = self
                        .pictures
                        .borrow()
                        .iter()
                        .any(|(shown, picture)| *shown == target && picture.is_mapped());
                    if visible && moved != offset {
                        self.paint_info_preview_at(
                            target,
                            &self.shown_value(&layer, target, source),
                            now,
                        );
                    }
                }
                None => {
                    self.info.borrow_mut().marquee.running.remove(&target);
                }
            }
        }
        let mut info = self.info.borrow_mut();
        if info.marquee.running.is_empty() {
            // Returning Break removes the source; only forget its id.
            info.marquee.timer = None;
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    }

    fn paint_touchscreen_zone(
        &self,
        layer: &str,
        zone: u8,
        value: Option<&sdeck_plus::info::InfoValue>,
        elapsed: Duration,
    ) {
        let target = ArtworkTarget::EncoderZone(zone);
        let background = self.drawn_background(layer, target);
        let (previous, next) = self.layers.borrow().touchscreen_navigation(layer);
        let icon = value
            .is_none()
            .then(|| self.control_icon(layer, target))
            .flatten();
        let model = self.layers.borrow().model();
        let span = self.layers.borrow().section_span(layer, zone);
        match sdeck_plus::image_output::compose_touchscreen_span_for(
            model,
            span,
            background.as_deref(),
            value,
            (previous, next),
            elapsed,
        )
        .and_then(|indicators| match &icon {
            // The page indicators still paint last, over the binding icon.
            Some(icon) => with_icon_under(icon, &indicators),
            None => Ok(indicators),
        }) {
            Ok(image) => {
                if let Some((_, picture)) = self
                    .pictures
                    .borrow()
                    .iter()
                    .find(|(shown, _)| *shown == target)
                {
                    picture.set_paintable(Some(&gtk::gdk::Texture::for_pixbuf(&image)));
                    picture.set_visible(true);
                }
            }
            Err(error) => eprintln!("Could not draw touchscreen page indicator: {error}"),
        }
    }

    pub(super) fn paint_navigation_previews(&self, layer: &str) {
        for zone in self.indicator_zones(layer) {
            // Information previews already paint their indicators with their value.
            if self.indicated_zone(layer, zone) && self.zone_shown(layer, zone).is_none() {
                self.paint_touchscreen_zone(layer, zone, None, Duration::ZERO);
            }
        }
    }

    pub(super) fn paint_info_previews(&self, layer: &str) {
        for (target, shown) in self.shown_targets(layer) {
            if !self.countdown_shows(layer, target) {
                self.paint_info_preview(target, &self.shown_value(layer, target, &shown));
            }
        }
        self.paint_countdown_preview(layer);
    }
}
