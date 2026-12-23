//! Merging and splitting the touch sections of the shown touch page from the
//! touch section editor (odd/tasks/plugin-presets.md S5, S11). A merge that
//! takes bindings or pictures away asks first; both are saved with the
//! paired layers save and redrawn on the device. The pictures a merge takes
//! in are removed only once the worker confirms its save (T7).
use super::*;
use sdeck_plus::binding_editor::ControlKind;
use sdeck_plus::layers::{MergeLoss, SectionSpan, Trigger};
use std::collections::VecDeque;

const MERGE: &str = "Merge with next";
const MERGE_NAME: &str = "Merge with next section";
const SPLIT: &str = "Split";
const SPLIT_NAME: &str = "Split section";

/// The section row of the touch section editor: what the selected section
/// is ("Touch section 2", "Touch sections 2–3"), then Merge with next and Split.
#[derive(Clone)]
pub(super) struct SectionControls {
    pub(super) root: GtkBox,
    label: Label,
    merge: Button,
    split: Button,
    /// The one open merge confirmation.
    confirmation: Rc<RefCell<Option<gtk::Dialog>>>,
    /// The strip picture picker of step 2, which lists a merged section once.
    targets: Rc<RefCell<glib::WeakRef<gtk::DropDown>>>,
    /// Merges queued for saving whose taken-in sections hold pictures, in
    /// the order the worker saves them.
    unsaved: Rc<RefCell<VecDeque<UnsavedMerge>>>,
}

/// The pictures to remove once the save of a merge succeeds.
struct UnsavedMerge {
    owner: String,
    merge: SectionSpan,
    sections: Vec<u8>,
}

impl SectionControls {
    pub(super) fn new() -> Self {
        let root = GtkBox::new(Orientation::Vertical, 4);
        let label = Label::new(Some("Touch section"));
        label.set_xalign(0.0);
        let merge = crate::ui::button("insert-link-symbolic", MERGE);
        merge.update_property(&[gtk::accessible::Property::Label(MERGE_NAME)]);
        let split = crate::ui::button("edit-cut-symbolic", SPLIT);
        split.update_property(&[gtk::accessible::Property::Label(SPLIT_NAME)]);
        root.append(&label);
        let row = GtkBox::new(Orientation::Horizontal, 6);
        row.append(&merge);
        row.append(&split);
        root.append(&row);
        root.set_visible(false);
        Self {
            root,
            label,
            merge,
            split,
            confirmation: Rc::default(),
            targets: Rc::default(),
            unsaved: Rc::default(),
        }
    }

    pub(super) fn bind(&self, runtime: &FeatureRuntime) {
        let callback = runtime.clone();
        self.merge
            .connect_clicked(move |_| callback.request_section_merge());
        let callback = runtime.clone();
        self.split
            .connect_clicked(move |_| callback.split_sections());
        for picker in [
            &runtime.ui.control_picker,
            &runtime.ui.control_number_picker,
        ] {
            let callback = runtime.clone();
            picker.connect_selected_notify(move |_| callback.refresh_section_controls());
        }
    }
}

impl FeatureRuntime {
    pub(crate) fn section_controls(&self) -> &GtkBox {
        &self.section_controls.root
    }

    /// The strip picture picker follows the merges of the shown touch page.
    pub(crate) fn attach_appearance_targets(&self, picker: &gtk::DropDown) {
        *self.section_controls.targets.borrow_mut() = picker.downgrade();
    }

    #[cfg(test)]
    pub(crate) fn section_confirmation_for_test(&self) -> Option<gtk::Dialog> {
        self.section_controls.confirmation.borrow().clone()
    }

    /// The shown touch page and the section, or merge, the editor is on: only
    /// a touch section of a model with sections to merge.
    fn selected_span(&self) -> Option<(String, SectionSpan)> {
        if self.ui.control_kind() != ControlKind::Touch {
            return None;
        }
        let section = self.ui.control_number()?;
        let layers = self.layers.borrow();
        let model = layers.model();
        if !model.has_touch() || model.zones() < 2 || !model.is_valid_zone(section) {
            return None;
        }
        let owner = layers.touchscreen_owner(layers.active())?.to_owned();
        let span = layers.section_span(&owner, section);
        Some((owner, span))
    }

    /// Show the section row for a touch section, with what it can do there,
    /// and keep the strip picture picker on the shown touch page's sections.
    pub(super) fn refresh_section_controls(&self) {
        let controls = &self.section_controls;
        let selected = self.selected_span();
        controls.root.set_visible(selected.is_some());
        if let Some((_, span)) = selected {
            let zones = self.layers.borrow().model().zones();
            controls.label.set_text(&if span.is_merged() {
                format!("Touch sections {}\u{2013}{}", span.first, span.last)
            } else {
                format!("Touch section {}", span.first)
            });
            let next = span.last < zones;
            controls.merge.set_sensitive(next);
            controls.merge.set_tooltip_text(Some(&if next {
                format!("{MERGE_NAME}\nJoins it and the next section into one wider section with one tap, one hold and one picture. The dials keep their own bindings.")
            } else {
                format!("{MERGE_NAME}\nThe last section has no next section to merge with.")
            }));
            controls.split.set_sensitive(span.is_merged());
            controls.split.set_tooltip_text(Some(&if span.is_merged() {
                format!("{SPLIT_NAME}\nSeparates the merged sections again. The first keeps the tap, hold and picture; the others start empty.")
            } else {
                format!("{SPLIT_NAME}\nThis section is not merged.")
            }));
        }
        let picker = controls.targets.borrow().upgrade();
        if let Some(picker) = picker {
            crate::refresh_appearance_targets(&picker, &self.artwork);
        }
    }

    /// Merge the selected section (or merge) with the next one; asks first
    /// when that takes bindings or pictures away.
    fn request_section_merge(&self) {
        let Some((owner, span)) = self.selected_span() else {
            return;
        };
        // The next section, or the whole merge it is part of, joins in.
        let next = {
            let layers = self.layers.borrow();
            (span.last < layers.model().zones()).then(|| layers.section_span(&owner, span.last + 1))
        };
        let Some(next) = next else {
            return;
        };
        let merge = SectionSpan {
            first: span.first,
            last: next.last,
        };
        match self.merge_loss(&owner, merge) {
            Ok(loss) if loss.is_empty() => self.merge_sections(&owner, merge, &loss),
            Ok(loss) => self.confirm_section_merge(owner, merge, loss),
            Err(error) => self
                .ui
                .report(&format!("Could not merge sections: {error}"), true),
        }
    }

    /// What merging `merge` on touch page `owner` would take away.
    fn merge_loss(&self, owner: &str, merge: SectionSpan) -> Result<MergeLoss, String> {
        let layers = self.layers.borrow();
        if !layers.diagnostics().is_empty() {
            return Err("repair the profile configuration first".into());
        }
        let artwork = self.artwork.store.borrow();
        let artwork = artwork
            .as_ref()
            .ok_or("artwork storage is unavailable; repair it and restart")?;
        layers
            .merge_loss(owner, merge.first, merge.last, artwork)
            .map_err(|error| error.to_string())
    }

    /// Ask before a merge that removes bindings or pictures, listing them.
    fn confirm_section_merge(&self, owner: String, merge: SectionSpan, loss: MergeLoss) {
        let Some(parent) = self
            .section_controls
            .root
            .root()
            .and_then(|root| root.downcast::<gtk::Window>().ok())
        else {
            return;
        };
        if let Some(dialog) = self.section_controls.confirmation.borrow_mut().take() {
            dialog.destroy();
        }
        let title = if merge.count() == 2 {
            format!("Merge touch sections {} and {}?", merge.first, merge.last)
        } else {
            format!("Merge touch sections {} to {}?", merge.first, merge.last)
        };
        let dialog = gtk::MessageDialog::builder()
            .transient_for(&parent)
            .modal(true)
            .destroy_with_parent(true)
            .message_type(gtk::MessageType::Question)
            .text(title)
            .secondary_text(format!(
                "The merged section keeps the tap, hold and picture of touch section {}. Merging removes:",
                merge.first
            ))
            .build();
        crate::ui::style_confirm_dialog(&dialog);
        dialog.set_default_size(400, -1);
        crate::ui::dismiss_button(dialog.upcast_ref(), "Cancel", gtk::ResponseType::Cancel);
        dialog
            .add_button("Merge", gtk::ResponseType::Accept)
            .add_css_class("destructive-action");
        dialog.set_default_response(gtk::ResponseType::Cancel);
        if let Some(area) = dialog.message_area().downcast_ref::<GtkBox>() {
            for text in [
                self.loss_lines(&loss),
                "The dials keep their bindings. This cannot be undone.".to_owned(),
            ] {
                let label = Label::new(Some(&text));
                label.set_xalign(0.0);
                label.set_wrap(true);
                label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
                label.set_max_width_chars(48);
                area.append(&label);
            }
        }
        let runtime = self.clone();
        dialog.connect_response(move |dialog, response| {
            let current = runtime.section_controls.confirmation.borrow().as_ref()
                == Some(dialog.upcast_ref::<gtk::Dialog>());
            if current {
                runtime.section_controls.confirmation.borrow_mut().take();
                if response == gtk::ResponseType::Accept {
                    runtime.confirmed_section_merge(&owner, merge, &loss);
                }
            }
            dialog.destroy();
        });
        let confirmation = self.section_controls.confirmation.clone();
        dialog.connect_close_request(move |dialog| {
            if confirmation.borrow().as_ref() == Some(dialog.upcast_ref::<gtk::Dialog>()) {
                confirmation.borrow_mut().take();
            }
            glib::Propagation::Proceed
        });
        self.section_controls
            .confirmation
            .replace(Some(dialog.clone().upcast()));
        dialog.present();
    }

    /// One line per binding and picture `loss` names, in section order.
    fn loss_lines(&self, loss: &MergeLoss) -> String {
        let layers = self.layers.borrow();
        let caption = |trigger: &Trigger| {
            layers
                .binding(&loss.owner, trigger)
                .map(|action| {
                    sdeck_plus::binding_editor::action_caption(
                        &sdeck_plus::asset_links::unlink_action(layers.root(), &action),
                        &layers.page_names(),
                    )
                })
                .unwrap_or_default()
        };
        let mut lines = Vec::new();
        for section in loss.sections() {
            for (trigger, event) in [
                (Trigger::ZoneTap(section), "tap"),
                (Trigger::ZonePress(section), "press and hold"),
            ] {
                if loss.bindings.contains(&trigger) {
                    lines.push(format!(
                        "\u{2022} Touch section {section}, {event}: {}",
                        caption(&trigger)
                    ));
                }
            }
            if loss.artwork.contains(&section) {
                lines.push(format!("\u{2022} Touch section {section}, picture"));
            }
        }
        lines.join("\n")
    }

    /// Merge after the confirmation, unless what it would remove changed
    /// while the question was open.
    fn confirmed_section_merge(&self, owner: &str, merge: SectionSpan, confirmed: &MergeLoss) {
        match self.merge_loss(owner, merge) {
            Ok(loss) if loss == *confirmed => self.merge_sections(owner, merge, &loss),
            Ok(_) => self.ui.report(
                "The sections changed while you were asked; nothing was merged. Try again.",
                true,
            ),
            Err(error) => self
                .ui
                .report(&format!("Could not merge sections: {error}"), true),
        }
    }

    /// Merge and queue the paired layers save; the pictures of the sections
    /// the merge took in go once that save succeeds
    /// ([`Self::complete_section_merge`]).
    fn merge_sections(&self, owner: &str, merge: SectionSpan, loss: &MergeLoss) {
        let mut next = self.layers.borrow().clone();
        if let Err(error) = next.merge_sections(owner, merge.first, merge.last) {
            self.ui
                .report(&format!("Could not merge sections: {error}"), true);
            return;
        }
        *self.layers.borrow_mut() = next;
        let layer = owner.to_owned();
        let queued = self.persist_as(self.layers.borrow().clone(), |store, organization| {
            LayerCommand::SaveMerge {
                store,
                organization,
                layer,
                first: merge.first,
                last: merge.last,
            }
        });
        // A save that was not queued keeps the pictures.
        if queued && !loss.artwork.is_empty() {
            self.section_controls
                .unsaved
                .borrow_mut()
                .push_back(UnsavedMerge {
                    owner: owner.to_owned(),
                    merge,
                    sections: loss.artwork.clone(),
                });
        }
        self.sections_changed();
        self.ui.report(
            &format!(
                "Touch sections {}\u{2013}{} merged.",
                merge.first, merge.last
            ),
            false,
        );
    }

    /// The worker saved, or failed to save, the merge of sections `first` to
    /// `last` of touch page `layer`: remove the pictures it took in only after
    /// a success; a failure keeps them and says so. The merge stays in memory
    /// either way, as after any failed save.
    pub(crate) fn complete_section_merge(
        &self,
        layer: &str,
        first: u8,
        last: u8,
        result: Result<(), String>,
    ) {
        let unsaved = {
            let mut unsaved = self.section_controls.unsaved.borrow_mut();
            unsaved
                .iter()
                .position(|pending| {
                    pending.owner == layer && pending.merge == SectionSpan { first, last }
                })
                .and_then(|index| unsaved.remove(index))
        };
        let sections = format!("{first}\u{2013}{last}");
        if let Err(error) = result {
            let kept = if unsaved.is_some() {
                " Their pictures were kept."
            } else {
                ""
            };
            self.ui.report(
                &format!("The merge of touch sections {sections} was not saved: {error}.{kept}"),
                true,
            );
            self.layer_save_failed(&error);
            return;
        }
        let Some(unsaved) = unsaved else {
            return;
        };
        let cleared = self
            .artwork
            .store
            .borrow_mut()
            .as_mut()
            .ok_or_else(|| "artwork storage is unavailable".to_owned())
            .and_then(|store| {
                store
                    .clear_sections_in_layer(&unsaved.owner, &unsaved.sections)
                    .map_err(|error| error.to_string())
            });
        if let Err(error) = cleared {
            self.ui.report(
                &format!(
                    "Touch sections {sections} merged. Their pictures could not be removed: {error}"
                ),
                true,
            );
        }
    }

    /// Split the selected merge back into its sections; the first keeps its
    /// bindings and picture.
    fn split_sections(&self) {
        let Some((owner, span)) = self.selected_span() else {
            return;
        };
        if !span.is_merged() {
            return;
        }
        let mut next = self.layers.borrow().clone();
        let result = if next.diagnostics().is_empty() {
            next.split_section(&owner, span.first)
                .map_err(|error| error.to_string())
        } else {
            Err("repair the profile configuration first".into())
        };
        if let Err(error) = result {
            self.ui
                .report(&format!("Could not split sections: {error}"), true);
            return;
        }
        *self.layers.borrow_mut() = next;
        self.persist(self.layers.borrow().clone());
        self.sections_changed();
        self.ui.report(
            &format!("Touch sections {}\u{2013}{} split.", span.first, span.last),
            false,
        );
    }

    /// After a merge or split: the summaries, the whole strip on the device
    /// (the page is the same, so only a forced redraw sends it), the section
    /// row and the strip picture picker.
    fn sections_changed(&self) {
        self.ui.refresh_summaries(&self.layers);
        self.artwork.refresh(true);
        self.refresh_section_controls();
    }
}
