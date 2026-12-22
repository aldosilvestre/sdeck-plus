//! Merged touch sections: neighbouring fixed sections of one touch page that
//! show and run as one wider section. A merge is stored on its touch page in
//! `touchscreen.json` (version 3) and addressed by its first section: its tap
//! (`ztap:<first>`), press (`zpress:<first>`) and picture
//! (`encoder-zone-<first>`). The dials under it keep their own bindings.
use super::*;
use std::ops::RangeInclusive;

/// Touch sections `first..=last` of one touch page merged into one section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SectionSpan {
    pub first: u8,
    pub last: u8,
}

impl SectionSpan {
    /// Touch section `section` on its own: what a section outside every merge shows as.
    pub const fn single(section: u8) -> Self {
        Self {
            first: section,
            last: section,
        }
    }

    /// Whether touch section `section` is part of this merge.
    pub fn contains(self, section: u8) -> bool {
        (self.first..=self.last).contains(&section)
    }

    /// Every section it covers, first to last.
    pub fn sections(self) -> RangeInclusive<u8> {
        self.first..=self.last
    }

    /// How many sections it covers (one for a section on its own).
    pub fn count(self) -> u8 {
        self.last.saturating_sub(self.first).saturating_add(1)
    }

    /// Whether it covers more than one section.
    pub fn is_merged(self) -> bool {
        self.first < self.last
    }

    /// The sections this merge takes in: every one after its first.
    pub fn absorbed(self) -> RangeInclusive<u8> {
        self.first.saturating_add(1)..=self.last
    }

    fn covers(self, other: Self) -> bool {
        self.first <= other.first && other.last <= self.last
    }

    fn overlaps(self, other: Self) -> bool {
        self.first <= other.last && other.first <= self.last
    }
}

/// What merging touch sections takes away, from [`LayerStore::merge_loss`]:
/// the tap and press bindings and the pictures of the sections the merge
/// takes in (every one after its first).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergeLoss {
    /// The touch page that owns the sections (the artwork layer of their pictures).
    pub owner: String,
    /// Tap and press triggers of the taken-in sections that hold a binding, in section order.
    pub bindings: Vec<Trigger>,
    /// Taken-in sections that hold a picture, ascending.
    pub artwork: Vec<u8>,
}

impl MergeLoss {
    /// Whether the merge takes nothing away, so it needs no confirmation.
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty() && self.artwork.is_empty()
    }

    /// The taken-in sections that lose a binding or a picture, ascending.
    pub fn sections(&self) -> Vec<u8> {
        let mut sections: Vec<u8> = self
            .bindings
            .iter()
            .filter_map(|trigger| match trigger {
                Trigger::ZoneTap(n) | Trigger::ZonePress(n) => Some(*n),
                _ => None,
            })
            .chain(self.artwork.iter().copied())
            .collect();
        sections.sort_unstable();
        sections.dedup();
        sections
    }
}

/// `spans` checked against `model` and sorted: each covers two or more
/// sections the model has, and none overlap.
pub(super) fn checked_spans(
    model: &DeviceModel,
    spans: impl IntoIterator<Item = (u8, u8)>,
) -> io::Result<Vec<SectionSpan>> {
    let mut spans: Vec<SectionSpan> = spans
        .into_iter()
        .map(|(first, last)| SectionSpan { first, last })
        .collect();
    spans.sort_unstable();
    for span in &spans {
        check_span(model, *span)?;
    }
    if spans.windows(2).any(|pair| pair[0].overlaps(pair[1])) {
        return Err(invalid("merged touch sections overlap"));
    }
    Ok(spans)
}

fn check_span(model: &DeviceModel, span: SectionSpan) -> io::Result<()> {
    if !model.has_touch() || model.zones() < 2 {
        Err(invalid("this device has no touch sections to merge"))
    } else if span.first >= span.last {
        Err(invalid(
            "a merged touch section needs at least two sections",
        ))
    } else if span.first < 1 || span.last > model.zones() {
        Err(invalid("touch section out of range"))
    } else {
        Ok(())
    }
}

impl Layer {
    /// Refuse a tap or press on a section a merge of this page takes in:
    /// the merged section is bound on its first section only.
    pub(in crate::layers) fn check_not_merged_away(&self, trigger: &Trigger) -> io::Result<()> {
        let (Trigger::ZoneTap(section) | Trigger::ZonePress(section)) = *trigger else {
            return Ok(());
        };
        match self
            .merged
            .iter()
            .find(|span| span.absorbed().contains(&section))
        {
            Some(span) => Err(invalid(&format!(
                "touch section {section} is merged into section {}",
                span.first
            ))),
            None => Ok(()),
        }
    }
}

impl LayerStore {
    /// Merged sections of the touch page shown with keypad page `layer` (or
    /// of touch page `layer`), sorted; empty without a touch page.
    pub fn merged_sections(&self, layer: &str) -> &[SectionSpan] {
        self.touchscreens
            .page(layer)
            .map_or(&[], |page| page.merged.as_slice())
    }

    /// The merge of that touch page that touch section `section` is part of.
    pub fn merged_section(&self, layer: &str, section: u8) -> Option<SectionSpan> {
        self.merged_sections(layer)
            .iter()
            .copied()
            .find(|span| span.contains(section))
    }

    /// What touch section `section` shows as on that touch page: the merge
    /// it is part of, or itself alone.
    pub fn section_span(&self, layer: &str, section: u8) -> SectionSpan {
        self.merged_section(layer, section)
            .unwrap_or(SectionSpan::single(section))
    }

    /// The tap or press a touch on a section runs on that touch page: a touch
    /// anywhere in a merge is one on its first section. Other triggers are
    /// returned unchanged.
    pub(in crate::layers) fn merged_trigger(&self, layer: &str, trigger: Trigger) -> Trigger {
        match trigger {
            Trigger::ZoneTap(section) => Trigger::ZoneTap(self.section_span(layer, section).first),
            Trigger::ZonePress(section) => {
                Trigger::ZonePress(self.section_span(layer, section).first)
            }
            other => other,
        }
    }

    /// The triggers whose live information or plugin value touch section
    /// `section` shows on that touch page, in order: the dial under it
    /// (press, then turns), then its tap and hold. A merged section shows
    /// only its own tap and hold (on its first section), never the dials
    /// under it, and a section a merge takes in shows nothing of its own.
    pub fn section_triggers(&self, layer: &str, section: u8) -> Vec<Trigger> {
        let span = self.section_span(layer, section);
        let own = [Trigger::ZoneTap(section), Trigger::ZonePress(section)];
        if span.is_merged() {
            return if span.first == section {
                own.to_vec()
            } else {
                Vec::new()
            };
        }
        [
            Trigger::EncoderPress(section),
            Trigger::EncoderClockwise(section),
            Trigger::EncoderCounterClockwise(section),
        ]
        .into_iter()
        .chain(own)
        .collect()
    }

    /// Whether the previous and the next page indicator paint on touch
    /// section `section` of the touch page shown with keypad page `layer`:
    /// at the outer edge of the section, or merge, that starts at the first
    /// section or ends at the last, while such a touch page exists. A section
    /// a merge takes in shows none.
    pub fn section_indicators(&self, layer: &str, section: u8) -> (bool, bool) {
        let span = self.section_span(layer, section);
        if span.first != section || !self.model.is_valid_zone(section) {
            return (false, false);
        }
        let (previous, next) = self.touchscreen_navigation(layer);
        (
            previous && self.model.is_first_zone(span.first),
            next && self.model.is_last_zone(span.last),
        )
    }

    /// What [`Self::merge_sections`] with the same arguments would take away,
    /// to ask for confirmation first; changes nothing. Checks the request
    /// exactly as the merge does.
    ///
    /// # Errors
    /// The errors of [`Self::merge_sections`].
    pub fn merge_loss(
        &self,
        layer: &str,
        first: u8,
        last: u8,
        artwork: &ArtworkStore,
    ) -> io::Result<MergeLoss> {
        let (page, _) = self.planned_merge(layer, first, last)?;
        let span = SectionSpan { first, last };
        Ok(MergeLoss {
            owner: page.name.clone(),
            bindings: span
                .absorbed()
                .flat_map(|section| [Trigger::ZoneTap(section), Trigger::ZonePress(section)])
                .filter(|trigger| page.bindings.contains_key(trigger))
                .collect(),
            artwork: span
                .absorbed()
                .filter(|section| {
                    artwork
                        .assigned_path_in_layer(&page.name, ArtworkTarget::EncoderZone(*section))
                        .is_some()
                })
                .collect(),
        })
    }

    /// Merge touch sections `first..=last` of the touch page shown with
    /// keypad page `layer` (or of touch page `layer`) into one section, in
    /// memory; [`Self::persist`] saves it with the layers. Merges inside the
    /// new one are taken in; a merge it only partly covers is refused.
    ///
    /// The tap and press bindings of the taken-in sections (every one after
    /// `first`) are removed with their page returns and live information,
    /// and returned. Ask first with [`Self::merge_loss`]. Their pictures stay
    /// in the artwork store: once the layers are saved, remove them with
    /// [`ArtworkStore::clear_sections_in_layer`] (the loss's `owner` and
    /// `artwork`). The dials keep their bindings.
    ///
    /// # Errors
    /// Models without touch sections, fewer than two sections, sections out
    /// of range, a partly covered merge, an unknown touch page, an invalid
    /// touchscreen configuration or a pending dial migration; nothing
    /// changes then.
    pub fn merge_sections(
        &mut self,
        layer: &str,
        first: u8,
        last: u8,
    ) -> io::Result<Vec<RemovedBinding>> {
        let (_, spans) = self.planned_merge(layer, first, last)?;
        let page = self.touchscreens.page_mut(layer).expect("checked");
        let mut removed = Vec::new();
        for section in (SectionSpan { first, last }).absorbed() {
            for trigger in [Trigger::ZoneTap(section), Trigger::ZonePress(section)] {
                let page_return = page.returns.remove(&trigger);
                let display = page.displays.remove(&trigger);
                let action = page.bindings.remove(&trigger);
                let had_action = action.is_some();
                let info = display.as_ref().and_then(|binding| match binding {
                    DisplayBindingKind::Source(source) => Some(*source),
                    DisplayBindingKind::Plugin(_)
                    | DisplayBindingKind::PluginValue(_)
                    | DisplayBindingKind::ObsMeter { .. }
                    | DisplayBindingKind::ObsVolume { .. } => None,
                });
                if had_action || page_return.is_some() || display.is_some() {
                    removed.push(RemovedBinding {
                        layer: page.name.clone(),
                        trigger,
                        action: action.unwrap_or(Action::None),
                        had_action,
                        page_return,
                        info,
                        display,
                    });
                }
            }
        }
        page.merged = spans;
        Ok(removed)
    }

    /// Split the merge that starts at touch section `first` of that touch
    /// page back into its sections, in memory. Its bindings and picture stay
    /// on `first`; the other sections start empty.
    ///
    /// # Errors
    /// No merge starts at `first`, an unknown touch page or an invalid
    /// touchscreen configuration; nothing changes then.
    pub fn split_section(&mut self, layer: &str, first: u8) -> io::Result<SectionSpan> {
        if self.touchscreens.invalid {
            return Err(invalid("repair touchscreen configuration before saving"));
        }
        let page = self
            .touchscreens
            .page_mut(layer)
            .ok_or_else(|| invalid("unknown touchscreen page"))?;
        let index = page
            .merged
            .iter()
            .position(|span| span.first == first)
            .ok_or_else(|| {
                invalid(&format!(
                    "no merged touch section starts at section {first}"
                ))
            })?;
        Ok(page.merged.remove(index))
    }

    /// The touch page a merge applies to and its merges afterwards.
    fn planned_merge(
        &self,
        layer: &str,
        first: u8,
        last: u8,
    ) -> io::Result<(&Layer, Vec<SectionSpan>)> {
        if self.touchscreens.invalid {
            return Err(invalid("repair touchscreen configuration before saving"));
        }
        let span = SectionSpan { first, last };
        check_span(self.model, span)?;
        let page = self
            .touchscreens
            .page(layer)
            .ok_or_else(|| invalid("unknown touchscreen page"))?;
        if self.touchscreens.needs_dial_migration {
            // A version 1 file is rewritten as version 1 until it migrates.
            return Err(invalid(
                "touch pages must finish their migration before sections can be merged",
            ));
        }
        if page
            .merged
            .iter()
            .any(|other| span.overlaps(*other) && !span.covers(*other))
        {
            return Err(invalid("the sections overlap another merged section"));
        }
        let mut spans: Vec<SectionSpan> = page
            .merged
            .iter()
            .copied()
            .filter(|other| !span.covers(*other))
            .chain([span])
            .collect();
        spans.sort_unstable();
        Ok((page, spans))
    }
}
