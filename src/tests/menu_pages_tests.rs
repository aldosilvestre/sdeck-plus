//! The app Menu on the guided overlay anatomy (odd/tasks/guided-workspace.md, T10; S9): Help and
//! Updates are pages of its popover, the import review names the deck whose configuration is
//! replaced, and everything stays inside the smallest window.
use super::preview_model_tests::descendants_of;
use super::*;
use std::path::PathBuf;

/// The smallest window the three panels of the app allow.
const SMALL: (i32, i32) = (935, 480);
const DEFAULT: (i32, i32) = (DEFAULT_WIDTH, DEFAULT_HEIGHT);

/// The production window over a scratch configuration; the layer commands stay with the test.
struct App {
    window: ApplicationWindow,
    widgets: MonitorWidgets,
    requests: mpsc::Receiver<LayerCommand>,
    sandbox: PathBuf,
}

impl Drop for App {
    fn drop(&mut self) {
        self.widgets.help_menu.popdown();
        self.window.destroy();
        let _ = std::fs::remove_dir_all(&self.sandbox);
    }
}

impl App {
    fn new(tag: &str, size: (i32, i32)) -> Option<Self> {
        if !init_gtk_for_test() {
            return None;
        }
        gtk::Settings::default()
            .unwrap()
            .set_gtk_enable_animations(false);
        let (sandbox, store, images, _) = artwork_fixture(tag);
        let layers = Rc::new(RefCell::new(store));
        let (output, _hardware) = mpsc::channel();
        let artwork = ArtworkUi {
            store: Rc::new(RefCell::new(Some(images))),
            layers: layers.clone(),
            pictures: Rc::new(RefCell::new(Vec::new())),
            output,
            last_layer: Rc::new(RefCell::new(None)),
            chooser_owners: Rc::new(RefCell::new(Default::default())),
            selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
            text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
            info: Rc::default(),
        };
        let (commands, requests) = mpsc::channel();
        let window = ApplicationWindow::builder()
            .default_width(size.0)
            .default_height(size.1)
            .build();
        install_style(&window);
        let widgets = build_widgets(window.clone(), layers, artwork, commands);
        window.set_child(Some(&widgets.root));
        window.present();
        wait_for_frame(&window);
        Some(Self {
            window,
            widgets,
            requests,
            sandbox,
        })
    }

    fn menu_button(&self) -> &gtk::MenuButton {
        &self.widgets.help_menu
    }

    fn popover(&self) -> gtk::Popover {
        self.menu_button().popover().expect("the menu popover")
    }

    fn open(&self) {
        self.menu_button().popup();
        let popover = self.popover();
        wait_until("the menu", || popover.is_mapped());
        wait_for_frame(&popover);
    }

    /// The layer commands that ask for an import.
    fn imports(&self) -> usize {
        self.requests
            .try_iter()
            .filter(|command| matches!(command, LayerCommand::ImportConfiguration { .. }))
            .count()
    }
}

/// Run the main loop until `done` holds, bounded.
fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let wake = glib::timeout_add_local(Duration::from_millis(20), || glib::ControlFlow::Continue);
    let started = std::time::Instant::now();
    while !done() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}"
        );
        glib::MainContext::default().iteration(true);
    }
    wake.remove();
}

/// The captions of a button, the first being its name.
fn labels_of(widget: &impl IsA<gtk::Widget>) -> Vec<String> {
    descendants_of::<Label>(widget.as_ref())
        .iter()
        .map(|label| label.text().to_string())
        .collect()
}

/// The labels shown below `widget` right now.
fn shown(widget: &impl IsA<gtk::Widget>) -> Vec<String> {
    descendants_of::<Label>(widget.as_ref())
        .iter()
        .filter(|label| label.is_mapped())
        .map(|label| label.text().to_string())
        .collect()
}

/// The title of the page the popover shows, if it shows one.
fn page_title(popover: &gtk::Popover) -> Option<String> {
    descendants_of::<Label>(popover.upcast_ref())
        .iter()
        .find(|label| label.is_mapped() && label.has_css_class("overlay-title"))
        .map(|label| label.text().to_string())
}

fn find_row(popover: &gtk::Popover, caption: &str) -> Option<Button> {
    descendants_of::<Button>(popover.upcast_ref())
        .into_iter()
        .find(|button| {
            button.is_mapped() && labels_of(button).first().map(String::as_str) == Some(caption)
        })
}

fn row(popover: &gtk::Popover, caption: &str) -> Button {
    find_row(popover, caption).unwrap_or_else(|| panic!("a {caption} row"))
}

fn back_button(popover: &gtk::Popover) -> Button {
    descendants_of::<Button>(popover.upcast_ref())
        .into_iter()
        .find(|button| {
            button.is_mapped() && button.tooltip_text().as_deref() == Some("Back to Menu")
        })
        .expect("the back button")
}

fn focus_is_on(window: &impl IsA<gtk::Window>, widget: &impl IsA<gtk::Widget>) -> bool {
    gtk::prelude::GtkWindowExt::focus(window.as_ref())
        .is_some_and(|focus| focus == *widget.as_ref() || focus.is_ancestor(widget))
}

fn visible_windows() -> usize {
    gtk::Window::toplevels()
        .snapshot()
        .into_iter()
        .filter_map(|window| window.downcast::<gtk::Window>().ok())
        .filter(|window| window.is_visible())
        .count()
}

/// Run the Escape shortcut `widget`'s controllers carry, as the key press would.
fn escape(widget: &impl IsA<gtk::Widget>) -> bool {
    let widget = widget.as_ref();
    let controllers = widget.observe_controllers();
    for index in 0..controllers.n_items() {
        let Some(controller) = controllers
            .item(index)
            .and_then(|item| item.downcast::<gtk::ShortcutController>().ok())
        else {
            continue;
        };
        for position in 0..controller.n_items() {
            let Some(shortcut) = controller
                .item(position)
                .and_then(|item| item.downcast::<gtk::Shortcut>().ok())
            else {
                continue;
            };
            if shortcut
                .trigger()
                .is_some_and(|trigger| trigger.to_str() == "Escape")
            {
                return shortcut.action().is_some_and(|action| {
                    action.activate(gtk::ShortcutActionFlags::empty(), widget, None)
                });
            }
        }
    }
    false
}

/// Send `key` to the key controllers of `widget`, as a key press would; true when one took it.
fn press(widget: &impl IsA<gtk::Widget>, key: gtk::gdk::Key) -> bool {
    use gtk::glib::translate::IntoGlib;
    let controllers = widget.as_ref().observe_controllers();
    (0..controllers.n_items())
        .filter_map(|index| {
            controllers
                .item(index)?
                .downcast::<gtk::EventControllerKey>()
                .ok()
        })
        .any(|controller| {
            controller.emit_by_name::<bool>(
                "key-pressed",
                &[&key.into_glib(), &0u32, &gtk::gdk::ModifierType::empty()],
            )
        })
}

#[test]
fn help_and_updates_are_pages_of_the_menu_with_a_back_button_focus_and_escape() {
    run_gtk_test(|| {
        let Some(app) = App::new("menu-pages", DEFAULT) else {
            return;
        };
        let (window, popover) = (&app.window, app.popover());
        // As opened from the keyboard or by a click: the focus returns to the button.
        app.menu_button().grab_focus();
        app.open();
        assert!(focus_is_on(window, &row(&popover, "Help")), "focus goes in");
        assert_eq!(page_title(&popover), None, "the rows have no header");
        // Up and Down go round the four rows.
        let rows = row(&popover, "Help").parent().expect("the rows");
        for (key, caption) in [
            (gtk::gdk::Key::Down, "Updates"),
            (gtk::gdk::Key::Down, "Import configuration\u{2026}"),
            (gtk::gdk::Key::End, "Export configuration\u{2026}"),
            (gtk::gdk::Key::Down, "Help"),
            (gtk::gdk::Key::Up, "Export configuration\u{2026}"),
            (gtk::gdk::Key::Home, "Help"),
        ] {
            assert!(press(&rows, key), "{caption}");
            assert!(focus_is_on(window, &row(&popover, caption)), "{caption}");
        }

        let windows = visible_windows();
        row(&popover, "Help").emit_clicked();
        wait_until("the Help page", || {
            page_title(&popover).as_deref() == Some("Setup help")
        });
        assert!(popover.is_visible(), "the menu stays open");
        assert_eq!(visible_windows(), windows, "no dialog");
        assert!(shown(&popover).contains(&"1. Select a control".to_string()));
        assert!(find_row(&popover, "Updates").is_none(), "the rows give way");
        let back = back_button(&popover);
        assert!(focus_is_on(window, &back), "focus goes to the back button");
        back.emit_clicked();
        wait_until("the rows", || find_row(&popover, "Updates").is_some());
        assert_eq!(page_title(&popover), None);
        assert!(
            focus_is_on(window, &row(&popover, "Help")),
            "focus returns to the row that opened the page"
        );

        row(&popover, "Updates").emit_clicked();
        wait_until("the Updates page", || {
            page_title(&popover).as_deref() == Some("Updates")
        });
        assert_eq!(visible_windows(), windows, "no dialog");
        let version = format!("sdeck-plus {}", env!("CARGO_PKG_VERSION"));
        assert!(shown(&popover).contains(&version), "{:?}", shown(&popover));
        back_button(&popover).emit_clicked();
        wait_until("the rows", || find_row(&popover, "Updates").is_some());
        assert!(focus_is_on(window, &row(&popover, "Updates")));

        // Escape closes the whole menu from a page, and the focus goes back to its button.
        row(&popover, "Help").emit_clicked();
        wait_until("the Help page", || page_title(&popover).is_some());
        assert!(escape(&popover), "Escape is handled");
        wait_until("the menu to close", || !popover.is_mapped());
        wait_until("the focus to come back", || {
            focus_is_on(window, app.menu_button())
        });
        app.open();
        assert_eq!(page_title(&popover), None, "it opens on its rows again");
        assert!(focus_is_on(window, &row(&popover, "Help")));
    });
}

#[test]
fn the_update_indicator_opens_the_updates_page_and_gives_the_focus_back() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        gtk::Settings::default()
            .unwrap()
            .set_gtk_enable_animations(false);
        let window = ApplicationWindow::builder()
            .default_width(SMALL.0)
            .default_height(SMALL.1)
            .build();
        install_style(&window);
        let menu = crate::configuration_menu::ConfigurationMenu::new(
            &window,
            &GtkBox::new(Orientation::Vertical, 0),
        );
        let updates = crate::update_check::Panel::new();
        menu.add_updates(&updates.body);
        menu.bind_updates(&updates);
        let header = GtkBox::new(Orientation::Horizontal, 8);
        header.set_halign(gtk::Align::End);
        header.set_valign(gtk::Align::Start);
        header.append(&updates.indicator);
        header.append(menu.button());
        window.set_child(Some(&header));
        window.present();
        wait_for_frame(&window);
        updates.render_install(
            &crate::update_check::UpdateState::Available("v9.9.9".into()),
            &crate::update_install::InstallState::Idle,
            crate::update_install::Origin::Installer,
        );
        let popover = menu.button().popover().expect("the menu popover");

        updates.indicator.grab_focus();
        updates.indicator.emit_clicked();
        wait_until("the Updates page", || {
            page_title(&popover).as_deref() == Some("Updates")
        });
        let texts = shown(&popover);
        assert!(
            texts.contains(&"Update available: v9.9.9".to_string()),
            "{texts:?}"
        );
        let have = format!("You have v{}.", env!("CARGO_PKG_VERSION"));
        assert!(texts.contains(&have), "{texts:?}");
        // The one primary action is in the action row and has the focus.
        assert!(updates.update.is_mapped() && updates.manual.is_mapped());
        assert!(updates.update.has_css_class("suggested-action"));
        assert!(focus_is_on(&window, &updates.update));
        assert!(escape(&popover));
        wait_until("the menu to close", || !popover.is_mapped());
        wait_until("the focus to come back", || {
            focus_is_on(&window, &updates.indicator)
        });

        // The Updates row says which release waits.
        menu.button().popup();
        wait_until("the menu", || popover.is_mapped());
        let entry = row(&popover, "Updates");
        assert!(shown(&entry).contains(&"v9.9.9 available".to_string()));
        updates.render(&crate::update_check::UpdateState::UpToDate);
        assert!(!shown(&entry).contains(&"v9.9.9 available".to_string()));
        menu.button().popdown();
        window.destroy();
    });
}

/// The popover is no taller than the room under the Menu button.
fn assert_inside_window(app: &App, what: &str) {
    let popover = app.popover();
    wait_for_frame(&popover);
    let bounds = app
        .menu_button()
        .compute_bounds(&app.window)
        .expect("the button's place");
    let room = app.window.height() - (bounds.y() + bounds.height()).ceil() as i32;
    let tall = popover.child().expect("the menu's frame").height();
    assert!(
        tall + 2 <= room,
        "{what}: {tall} tall with {room} below the button"
    );
}

#[test]
fn the_menu_and_its_pages_fit_the_smallest_window_and_scroll() {
    run_gtk_test(|| {
        let Some(app) = App::new("menu-small", SMALL) else {
            return;
        };
        assert!(
            app.window.height() <= 484,
            "the small window: {}",
            app.window.height()
        );
        let popover = app.popover();
        app.open();
        assert_inside_window(&app, "the rows");
        for caption in ["Help", "Updates"] {
            row(&popover, caption).emit_clicked();
            wait_until("the page", || page_title(&popover).is_some());
            assert_inside_window(&app, caption);
            let back = back_button(&popover);
            let child = popover.child().unwrap();
            let bounds = back.compute_bounds(&child).unwrap();
            assert!(
                bounds.y() >= 0.0 && bounds.y() + bounds.height() <= child.height() as f32,
                "{caption}: the header stays in view"
            );
            if caption == "Help" {
                let scroller = descendants_of::<gtk::ScrolledWindow>(popover.upcast_ref())
                    .into_iter()
                    .find(|scroller| scroller.is_mapped())
                    .expect("the page's scroller");
                let adjustment = scroller.vadjustment();
                assert!(
                    adjustment.upper() > adjustment.page_size(),
                    "the steps scroll: {} in {}",
                    adjustment.upper(),
                    adjustment.page_size()
                );
            }
            back.emit_clicked();
            wait_until("the rows", || find_row(&popover, "Help").is_some());
        }
    });
}

#[test]
fn the_import_review_names_the_device_and_only_import_replaces_the_configuration() {
    run_gtk_test(|| {
        let Some(app) = App::new("menu-import", DEFAULT) else {
            return;
        };
        let menu = &app.widgets._configuration_menu;
        let runtime = &app.widgets.feature_runtime;
        let root = app.widgets.root.clone();
        let path = app.sandbox.join("studio.sdeck-plus.json");
        let review = || {
            menu.select_path_for_test(true, path.clone());
            menu.confirmation_for_test().expect("the review")
        };

        let dialog = review();
        wait_for_frame(&dialog);
        let texts = labels_of(&dialog);
        assert!(
            texts.contains(&"Replace the Stream Deck + configuration?".to_string()),
            "{texts:?}"
        );
        assert!(
            texts.contains(&path.to_string_lossy().into_owned()),
            "{texts:?}"
        );
        let cancel = dialog
            .widget_for_response(gtk::ResponseType::Cancel)
            .expect("Cancel");
        assert!(focus_is_on(&dialog, &cancel), "Cancel has the focus");
        dialog.response(gtk::ResponseType::Cancel);
        assert!(menu.confirmation_for_test().is_none());
        // Escape closes the window, which refuses too.
        review().close();
        wait_until("the review to close", || {
            menu.confirmation_for_test().is_none()
        });
        assert_eq!(app.imports(), 0, "refused: nothing is asked of the worker");
        assert!(root.is_sensitive());
        assert_eq!(runtime.status.text(), "");

        review().response(gtk::ResponseType::Accept);
        assert_eq!(app.imports(), 1);
        assert!(!root.is_sensitive(), "the window waits");
        assert_eq!(runtime.status.text(), "Importing configuration...");
        // While one runs, another is refused.
        review().response(gtk::ResponseType::Accept);
        assert_eq!(app.imports(), 0);
        assert_eq!(
            runtime.status.text(),
            "Wait for the current configuration operation to finish."
        );
        assert!(!root.is_sensitive());
        let configuration = app.sandbox.join("data");
        assert!(!runtime.complete_configuration_import(&configuration, Err("bad file".into())));
        assert!(root.is_sensitive(), "a failure gives the window back");
        assert_eq!(
            runtime.status.text(),
            "Could not import configuration: bad file"
        );

        // Export starts at once from its file, and makes the window wait the same way.
        menu.select_path_for_test(false, app.sandbox.join("out.sdeck-plus.json"));
        assert!(!root.is_sensitive());
        assert_eq!(runtime.status.text(), "Exporting configuration...");
        runtime.complete_configuration_export(&path, Ok(()));
        assert!(root.is_sensitive());
    });
}
