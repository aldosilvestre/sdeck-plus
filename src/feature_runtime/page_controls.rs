//! The shown model's way around its pages: the tree sidebar, the breadcrumb, the guide of an
//! empty page and the popovers they open, kept in step with the session's stores.

use super::{pages::Removal, FeatureRuntime};
use crate::{
    feature_editor::choice::Choice,
    studio::{
        breadcrumb::{Breadcrumb, BreadcrumbIntent, PagePath},
        guide::{EmptyPageGuide, GuideIntent, QuickStart},
        manage_plugins::ManagePlugins,
        obs_settings::ObsSettings,
        page_minis::PageMinis,
        rule_line::RuleLine,
        sidebar::{LinkTarget, MiniKey, PageMini, Place, Sidebar, SidebarIntent},
        tree_menus::{NameForm, NameRequest, NewProfileForm, Rule, RuleForm},
    },
    ui,
};
use gtk::{glib, prelude::*, Box as GtkBox, Button, Orientation};
use sdeck_plus::{
    binding_editor::ControlKind,
    device_model::DeviceModel,
    layers::{Action, LayerStore, Trigger},
    organization::{Crumb, Organization, OrganizationTree, TreeFolder, TreePage},
    preview_layout::ControlRef,
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

/// The actions the guide of an empty page offers to start with.
const QUICK_STARTS: [(&str, Choice); 3] = [
    ("play-pause", Choice::PlayPause),
    ("mute", Choice::Mute),
    ("scene", Choice::Scene),
];

/// Shows another connected model; the session registry gives it to each session.
pub(crate) type DeviceChooser = Rc<dyn Fn(&'static DeviceModel)>;

/// The widgets that take the tree's place while organization.json cannot be used.
struct Unavailable {
    root: GtkBox,
    reason: gtk::Label,
    shown: Cell<bool>,
}

/// What a session shows to move around: built once, filled from the stores on every change.
pub(crate) struct Navigation {
    pub(super) sidebar: Sidebar,
    pub(super) breadcrumb: Breadcrumb,
    pub(super) guide: EmptyPageGuide,
    /// Step 3's line about the shown profile's automatic switching.
    switching: RuleLine,
    pub(super) names: NameForm,
    pub(super) new_profile: NewProfileForm,
    pub(super) rule: RuleForm,
    pub(super) plugins: ManagePlugins,
    pub(super) obs: ObsSettings,
    unavailable: Unavailable,
    minis: RefCell<PageMinis>,
    /// A refresh of the miniatures waits for the main loop.
    scheduled: Cell<bool>,
    /// Shared by every session: a dismissed guide stays dismissed until the app closes.
    pub(super) guide_dismissed: RefCell<Rc<Cell<bool>>>,
    pub(super) device_chooser: RefCell<Option<DeviceChooser>>,
    /// The removal question on screen.
    #[cfg(test)]
    pub(super) removal: RefCell<Option<gtk::Dialog>>,
}

impl Navigation {
    pub(super) fn new(runtime: &FeatureRuntime) -> Self {
        let model = runtime.layers.borrow().model();
        let host = runtime.clone();
        let sidebar = Sidebar::new(move |intent| host.sidebar_intent(intent));
        let host = runtime.clone();
        sidebar.set_link_source(move || host.link_target());
        sidebar.set_new_profile_description(&crate::new_profile_tooltip(model));
        let host = runtime.clone();
        let breadcrumb = Breadcrumb::new(move |intent| host.breadcrumb_intent(intent));
        let choices = QUICK_STARTS.map(|(id, choice)| QuickStart {
            id: id.to_owned(),
            label: choice.label().to_owned(),
            icon: choice.binding_icon(),
        });
        let host = runtime.clone();
        let guide = EmptyPageGuide::new(model, &choices, move |intent| host.guide_intent(intent));
        let host = runtime.clone();
        let switching = RuleLine::new(move |profile| {
            host.sidebar_intent(SidebarIntent::EditFocusRule { profile });
        });
        let parent = sidebar.popover_parent().clone();
        let host = runtime.clone();
        let new_profile = NewProfileForm::new(&parent, move |name, application, returns| {
            host.create_profile(name, application, returns)
        });
        let host = runtime.clone();
        let rule = RuleForm::new(&parent, move |rule| host.save_focus_rule(rule));
        let host = runtime.clone();
        let plugins = ManagePlugins::new(sidebar.footer().plugins_anchor(), move |intent| {
            host.plugin_intent(intent)
        });
        let host = runtime.clone();
        let obs = ObsSettings::new(sidebar.footer().obs_anchor(), move |intent| {
            host.obs_intent(intent)
        });
        let root = GtkBox::new(Orientation::Vertical, 8);
        root.add_css_class("sidebar-unavailable");
        let reason = ui::helper("");
        root.append(&reason);
        // The note takes the label's place in the box.
        ui::overlay::note_around(ui::overlay::Tone::Warning, &reason);
        // The picker of the editor stands in for the tree: every page stays reachable.
        root.append(&crate::labeled(
            "Page (organization unavailable)",
            &runtime.ui.layer_picker,
        ));
        sidebar.footer().set_devices(&[], model);
        Self {
            sidebar,
            breadcrumb,
            guide,
            switching,
            names: NameForm::new(&parent),
            new_profile,
            rule,
            plugins,
            obs,
            unavailable: Unavailable {
                root,
                reason,
                shown: Cell::new(false),
            },
            minis: RefCell::default(),
            scheduled: Cell::new(false),
            guide_dismissed: RefCell::default(),
            device_chooser: RefCell::default(),
            #[cfg(test)]
            removal: RefCell::default(),
        }
    }
}

/// The pages of the folder that holds the page `key`, among `pages` and below them.
fn folder_of<'a>(pages: &'a [TreePage], key: &str) -> Option<&'a [TreePage]> {
    if pages.iter().any(|page| page.key == key) {
        return Some(pages);
    }
    below(pages.iter().flat_map(|page| &page.folders), key)
}

// As deep as the tree, which `Organization::tree` bounds.
fn below<'a>(
    mut folders: impl Iterator<Item = &'a TreeFolder>,
    key: &str,
) -> Option<&'a [TreePage]> {
    folders.find_map(|folder| folder_of(&folder.pages, key))
}

/// What the breadcrumb shows for the active page.
fn page_path(
    organization: Option<&Organization>,
    layers: &LayerStore,
    tree: &OrganizationTree,
) -> PagePath {
    let Some(organization) = organization else {
        return PagePath {
            trail: vec![Crumb::Page {
                name: "Organization unavailable · page bindings remain editable".into(),
                key: layers.active().into(),
            }],
            ..PagePath::default()
        };
    };
    let info = organization.current(layers);
    let trail = tree.path_to(layers.active()).unwrap_or_default();
    let siblings = tree.profiles.iter().find_map(|profile| {
        folder_of(&profile.pages, layers.active())
            .or_else(|| below(profile.loose_folders.iter(), layers.active()))
    });
    let any = |wanted: fn(u16, u16) -> bool| {
        siblings.is_some_and(|pages| pages.iter().any(|page| wanted(page.number, info.page)))
    };
    PagePath {
        previous: any(|page, shown| page < shown),
        next: any(|page, shown| page > shown),
        // A folder that lost its page has no parent to go back to.
        parent: trail
            .windows(2)
            .any(|pair| matches!(pair, [Crumb::Page { .. }, Crumb::Folder { .. }])),
        page: usize::from(info.page),
        pages: usize::from(info.page_count),
        trail,
    }
}

/// Whether the active keypad page holds nothing of its own.
fn is_empty(layers: &LayerStore, minis: &BTreeMap<String, PageMini>) -> bool {
    let active = layers.active();
    let keys_blank = minis
        .get(active)
        .is_none_or(|mini| mini.keys.iter().all(|key| *key == MiniKey::Empty));
    let touch_buttons_blank = layers.model().touch_button_numbers().all(|number| {
        layers
            .binding(active, &Trigger::TouchButton(number))
            .is_none_or(|action| action == Action::None)
    });
    let window_blank = layers
        .layers()
        .get(active)
        .is_none_or(|page| !page.displays.contains_key(&Trigger::Window));
    keys_blank && touch_buttons_blank && window_blank
}

impl FeatureRuntime {
    /// What moves around the pages; there from the moment the runtime is built.
    pub(super) fn navigation(&self) -> Option<&Navigation> {
        self.navigation.get()
    }

    /// The tree sidebar with its footer.
    pub(crate) fn sidebar_root(&self) -> Option<gtk::Widget> {
        self.navigation()
            .map(|navigation| navigation.sidebar.root())
    }

    /// The breadcrumb and the guide of an empty page, for the column of the deck.
    pub(crate) fn page_header(&self) -> Vec<gtk::Widget> {
        self.navigation().map_or_else(Vec::new, |navigation| {
            vec![
                navigation.breadcrumb.root().clone().upcast(),
                navigation.guide.root().clone().upcast(),
            ]
        })
    }

    /// The shown profile's automatic switching, for the step panel.
    pub(crate) fn switching_line(&self) -> Option<gtk::Widget> {
        self.navigation()
            .map(|navigation| navigation.switching.widget().clone())
    }

    /// The window the session is shown in.
    pub(super) fn window(&self) -> Option<gtk::Window> {
        self.sidebar_root()?.root()?.downcast().ok()
    }

    /// Brings the tree, the breadcrumb and the guide in step with the stores.
    pub(super) fn refresh_navigation(&self) {
        let Some(navigation) = self.navigation() else {
            return;
        };
        let (tree, path, active, pending, empty, profile) = {
            let layers = self.layers.borrow();
            let organization = self.organization.borrow();
            let tree = organization.as_ref().map_or_else(
                || OrganizationTree {
                    profiles: Vec::new(),
                },
                |organization| {
                    let mut synced = organization.clone();
                    synced.sync(&layers);
                    synced.tree()
                },
            );
            let artwork = self.artwork.store.borrow();
            let mut minis = navigation.minis.borrow_mut();
            let pending = minis
                .update(&layers, artwork.as_ref(), layers.model())
                .pending;
            let path = page_path(organization.as_ref(), &layers, &tree);
            let empty = is_empty(&layers, minis.minis());
            let profile = organization
                .as_ref()
                .map(|organization| organization.profile_for_key(layers.active()));
            let active = layers.active().to_owned();
            (tree, path, active, pending, empty, profile)
        };
        if let Some(profile) = profile {
            // Coming back to a profile shows the page it was left on.
            self.profile_memory
                .borrow_mut()
                .insert(profile, active.clone());
        }
        self.show_availability(navigation);
        let shown = tree.path_to(&active).and_then(|path| match path.first()? {
            Crumb::Profile { name, .. } => {
                tree.profiles.iter().find(|profile| profile.name == *name)
            }
            _ => None,
        });
        navigation.switching.show(shown);
        navigation
            .sidebar
            .update(&tree, navigation.minis.borrow().minis(), &active);
        navigation.breadcrumb.show(&path);
        navigation
            .guide
            .show(empty, navigation.guide_dismissed.borrow().get());
        if pending {
            self.schedule_navigation_refresh();
        }
    }

    /// The page list in place of the tree while the organization cannot be written.
    fn show_availability(&self, navigation: &Navigation) {
        let unavailable = &navigation.unavailable;
        let missing = self.organization.borrow().is_none();
        if unavailable.shown.replace(missing) == missing {
            return;
        }
        if missing {
            unavailable.reason.set_text(&self.status.text());
        }
        navigation
            .sidebar
            .set_notice(missing.then_some(unavailable.root.upcast_ref()));
    }

    /// [`Self::refresh_navigation`] once the main loop is idle: pictures changed, or some still
    /// wait for their colour.
    pub(crate) fn schedule_navigation_refresh(&self) {
        let Some(navigation) = self.navigation() else {
            return;
        };
        if navigation.scheduled.replace(true) {
            return;
        }
        let runtime = self.clone();
        glib::idle_add_local_once(move || {
            if let Some(navigation) = runtime.navigation() {
                navigation.scheduled.set(false);
            }
            runtime.refresh_navigation();
        });
    }

    /// An import or a reload replaced the files behind the pictures.
    pub(super) fn forget_page_colours(&self) {
        if let Some(navigation) = self.navigation() {
            navigation.minis.borrow_mut().forget_colours();
        }
    }

    /// Every session shares one dismissal of the empty page guide.
    pub(crate) fn share_guide_dismissal(&self, dismissed: &Rc<Cell<bool>>) {
        if let Some(navigation) = self.navigation() {
            navigation.guide_dismissed.replace(dismissed.clone());
            self.refresh_navigation();
        }
    }

    /// The registry's way to show another model, for the footer's device selector.
    pub(crate) fn set_device_chooser(&self, chooser: DeviceChooser) {
        if let Some(navigation) = self.navigation() {
            navigation.device_chooser.replace(Some(chooser));
        }
    }

    /// The connected models and the one the window shows, in the sidebar's footer.
    pub(crate) fn show_devices(
        &self,
        connected: &[&'static DeviceModel],
        shown: &'static DeviceModel,
    ) {
        if let Some(navigation) = self.navigation() {
            navigation.sidebar.footer().set_devices(connected, shown);
        }
    }

    /// Whether the keyboard is on the footer's device selector.
    pub(crate) fn device_picker_has_focus(&self) -> bool {
        self.navigation()
            .is_some_and(|navigation| navigation.sidebar.footer().picker_has_focus())
    }

    pub(crate) fn focus_device_picker(&self) {
        if let Some(navigation) = self.navigation() {
            navigation.sidebar.footer().focus_picker();
        }
    }

    /// The control a folder link would be saved on.
    fn link_target(&self) -> LinkTarget {
        let unchosen = self
            .preview
            .borrow()
            .upgrade()
            .is_some_and(|preview| !preview.shows_selection());
        if unchosen {
            return LinkTarget::Unavailable("Select a control first.");
        }
        match (self.ui.control_kind(), self.ui.control_number()) {
            (ControlKind::Window, _) => LinkTarget::Unavailable("The info window takes no action."),
            (ControlKind::Background, _) => {
                LinkTarget::Unavailable("The background takes no action.")
            }
            (control, Some(number)) => {
                LinkTarget::Control(super::binding_save::control_label(control, number))
            }
            (_, None) => LinkTarget::Unavailable("Select a control first."),
        }
    }

    /// Where `page` sits, for a popover's subtitle: its folder, else its profile.
    fn place_of(&self, page: &str) -> Option<String> {
        let organization = self.organization.borrow();
        let tree = organization.as_ref()?.tree();
        tree.path_to(page)?
            .iter()
            .rev()
            .find_map(|crumb| match crumb {
                Crumb::Folder { name, .. } => Some(format!("In folder \u{201c}{name}\u{201d}")),
                Crumb::Profile { name, .. } => Some(format!("In profile \u{201c}{name}\u{201d}")),
                Crumb::Page { .. } => None,
            })
    }

    fn page_name(&self, key: &str) -> Option<String> {
        let organization = self.organization.borrow();
        let tree = organization.as_ref()?.tree();
        match tree.path_to(key)?.pop()? {
            Crumb::Page { name, .. } => Some(name),
            Crumb::Profile { .. } | Crumb::Folder { .. } => None,
        }
    }

    fn sidebar_intent(&self, intent: SidebarIntent) {
        let Some(navigation) = self.navigation() else {
            return;
        };
        match intent {
            SidebarIntent::SelectPage { key } => self.show_page(&key),
            SidebarIntent::SelectProfile { profile } => self.choose_profile(&profile),
            SidebarIntent::NewPage { profile, beside } => self.ask_new_page(&profile, beside),
            SidebarIntent::NewFolder { page } => self.ask_new_folder(page),
            SidebarIntent::RenamePage { key } => self.ask_page_name(key),
            SidebarIntent::DeletePage { key } => self.confirm_removal(Removal::Page(key)),
            SidebarIntent::RenameFolder { page, name } => self.ask_folder_name(page, name),
            SidebarIntent::DeleteFolder { page, name } => {
                self.confirm_removal(Removal::Folder { page, name })
            }
            SidebarIntent::LinkFolder { page, name } => self.link_folder(&page, &name),
            SidebarIntent::NewProfile => navigation.new_profile.open(
                &navigation.sidebar.anchor(Place::Header),
                self.layers.borrow().names(),
            ),
            SidebarIntent::EditFocusRule { profile } => self.ask_focus_rule(&profile),
            SidebarIntent::DeleteProfile { profile } => {
                self.confirm_removal(Removal::Profile(profile))
            }
            SidebarIntent::AddPlugin => self.add_plugin(),
            SidebarIntent::UpdatePlugins => self.ui.plugins.rescan(),
            SidebarIntent::ManagePlugins => self.manage_plugins(),
            SidebarIntent::OpenObsSettings => navigation.obs.open(),
            SidebarIntent::SelectDevice(model) => {
                let chooser = navigation.device_chooser.borrow().clone();
                if let Some(chooser) = chooser {
                    chooser(model);
                }
            }
        }
    }

    fn ask_new_page(&self, profile: &str, beside: String) {
        let Some(navigation) = self.navigation() else {
            return;
        };
        let runtime = self.clone();
        navigation.names.open(
            &navigation.sidebar.anchor(Place::NewPage(profile)),
            NameRequest {
                title: "New page".into(),
                subtitle: self.place_of(&beside),
                label: "Page name",
                placeholder: "Page name",
                initial: String::new(),
                confirm: "Create page",
                check: None,
                submit: Box::new(move |name| runtime.create_page(&beside, name)),
            },
        );
    }

    fn ask_page_name(&self, key: String) {
        // The page's own name, without the number that tells it from another of that name.
        let own = self
            .organization
            .borrow()
            .as_ref()
            .and_then(|organization| organization.own_page_name(&key));
        let (Some(navigation), Some(name)) = (self.navigation(), own) else {
            return;
        };
        let runtime = self.clone();
        let shown = self.is_shown(&key);
        navigation.names.open(
            &navigation.sidebar.anchor(Place::Page(&key)),
            NameRequest {
                title: "Rename page".into(),
                subtitle: None,
                label: "Page name",
                placeholder: "Page name",
                initial: name,
                confirm: "Save name",
                check: None,
                submit: Box::new(move |name| runtime.rename_page(&key, name, shown)),
            },
        );
    }

    /// The names of the folders that hang from `page`.
    fn folders_on(&self, page: &str) -> Vec<String> {
        self.organization
            .borrow()
            .as_ref()
            .map_or_else(Vec::new, |organization| {
                organization.folders_on(&self.layers.borrow(), page)
            })
    }

    fn ask_new_folder(&self, page: String) {
        let (Some(navigation), Some(name)) = (self.navigation(), self.page_name(&page)) else {
            return;
        };
        let existing = self.folders_on(&page);
        let runtime = self.clone();
        navigation.names.open(
            &navigation.sidebar.anchor(Place::Header),
            NameRequest {
                title: "New folder".into(),
                subtitle: Some(format!(
                    "In page \u{201c}{name}\u{201d}. Group pages into folders."
                )),
                label: "Folder name",
                placeholder: "New folder name",
                initial: String::new(),
                confirm: "Create folder",
                check: Some(Box::new(move |name| {
                    super::folder_panel::refusal(name, &existing, None)
                })),
                submit: Box::new(move |name| runtime.create_folder(&page, name.trim())),
            },
        );
    }

    fn ask_folder_name(&self, page: String, old: String) {
        let Some(navigation) = self.navigation() else {
            return;
        };
        let existing = self.folders_on(&page);
        let (current, runtime) = (old.clone(), self.clone());
        navigation.names.open(
            &navigation.sidebar.anchor(Place::Folder {
                page: &page,
                name: &old,
            }),
            NameRequest {
                title: format!("Rename folder \u{201c}{old}\u{201d}"),
                subtitle: None,
                label: "Folder name",
                placeholder: "Folder name",
                initial: old.clone(),
                confirm: "Save name",
                check: Some(Box::new(move |name| {
                    super::folder_panel::refusal(name, &existing, Some(&current))
                        .map_err(|refusal| refusal.or_else(|| Some("Enter a folder name".into())))
                })),
                submit: Box::new(move |name| runtime.rename_folder(&page, &old, name.trim())),
            },
        );
    }

    fn ask_focus_rule(&self, profile: &str) {
        let Some(navigation) = self.navigation() else {
            return;
        };
        let rule = {
            let organization = self.organization.borrow();
            let Some(organization) = organization.as_ref() else {
                return;
            };
            Rule {
                profile: profile.to_owned(),
                application: organization
                    .profile_application(profile)
                    .unwrap_or_default()
                    .to_owned(),
                returns: organization.profile_returns_to_previous(profile),
            }
        };
        navigation
            .rule
            .open(&navigation.sidebar.anchor(Place::Profile(profile)), rule);
    }

    fn breadcrumb_intent(&self, intent: BreadcrumbIntent) {
        match intent {
            BreadcrumbIntent::Open(key) => self.show_page(&key),
            BreadcrumbIntent::Navigate(action) => {
                self.flush_keeping_choice();
                self.navigate(&action);
            }
        }
    }

    fn guide_intent(&self, intent: GuideIntent) {
        match intent {
            GuideIntent::Dismiss => {
                if let Some(navigation) = self.navigation() {
                    navigation.guide_dismissed.borrow().set(true);
                }
            }
            GuideIntent::QuickStart(id) => {
                let choice = QUICK_STARTS
                    .into_iter()
                    .find(|(known, _)| *known == id)
                    .map(|(_, choice)| choice);
                if let Some(choice) = choice {
                    self.quick_start(choice);
                }
            }
        }
    }

    /// Selects the first free key of the shown page and gives it `choice`, as choosing the
    /// action for that key does.
    fn quick_start(&self, choice: Choice) {
        let (Some(navigation), Some(preview)) =
            (self.navigation(), self.preview.borrow().upgrade())
        else {
            return;
        };
        let free = {
            let layers = self.layers.borrow();
            let minis = navigation.minis.borrow();
            minis.minis().get(layers.active()).and_then(|mini| {
                layers
                    .model()
                    .key_numbers()
                    .zip(&mini.keys)
                    .find(|(_, cell)| **cell == MiniKey::Empty)
                    .map(|(number, _)| number)
            })
        };
        let Some(key) = free.and_then(|number| {
            preview
                .control(ControlRef::Key(number))
                .and_downcast::<Button>()
        }) else {
            return;
        };
        // The same selection a click makes: what was typed elsewhere is saved first.
        key.emit_clicked();
        let ui = &self.ui;
        {
            // Showing the action's form is the assignment itself, not an edit of it.
            let _quiet = ui.autosave.quiet();
            ui.clear_action_fields();
            ui.action_picker.set_selected(5);
            ui.feature_editor.select_catalog_choice(choice);
            ui.update_action_visibility();
        }
        // Complete, it saves at once; one that needs input says what is missing.
        ui.autosave.commit_form();
        // Its form is what is to be seen, whichever step was open.
        ui.action_asked();
    }
}

/// What GTK tests reach: the real sidebar, forms and popovers of a session.
#[cfg(test)]
impl FeatureRuntime {
    fn built(&self) -> &Navigation {
        self.navigation().expect("a session has its sidebar")
    }

    pub(crate) fn sidebar_footer(&self) -> &crate::studio::sidebar::Footer {
        self.built().sidebar.footer()
    }

    pub(crate) fn name_form(&self) -> &NameForm {
        &self.built().names
    }

    pub(crate) fn new_profile_form(&self) -> &NewProfileForm {
        &self.built().new_profile
    }

    pub(crate) fn rule_form(&self) -> &RuleForm {
        &self.built().rule
    }

    pub(crate) fn manage_plugins_popover(&self) -> &ManagePlugins {
        &self.built().plugins
    }

    pub(crate) fn obs_form(&self) -> &ObsSettings {
        &self.built().obs
    }

    /// The last removal question asked, while it is on screen.
    pub(crate) fn removal_question(&self) -> Option<gtk::Dialog> {
        self.built()
            .removal
            .borrow()
            .clone()
            .filter(|dialog| dialog.is_visible())
    }

    pub(crate) fn breadcrumb_root(&self) -> gtk::Widget {
        self.built().breadcrumb.root().clone().upcast()
    }

    pub(crate) fn guide_root(&self) -> gtk::Widget {
        self.built().guide.root().clone().upcast()
    }
}
