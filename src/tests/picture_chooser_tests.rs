//! A key's picture chosen in the real file chooser, from step 2 of the panel: it is still there
//! after the app is quit and opened again, Undo takes it back, and a write the disk refuses is
//! said so and changes nothing.
use super::model_session_tests::{start, Harness};
use super::preview_model_tests::descendants_of;
use super::studio_step_panel_tests::{label_texts, picture_file, with_class};
use super::*;
use sdeck_plus::{device_model::PLUS, preview_layout::ControlRef};

const CHILD: &str = "SDECK_PICTURE_CHOOSER_CHILD";
const KEY: ArtworkTarget = ArtworkTarget::Keypad(3);

/// A button on screen by its caption.
fn shown_button(harness: &Harness, caption: &str) -> Button {
    descendants_of::<Button>(harness.window.upcast_ref())
        .into_iter()
        .find(|button| button.is_mapped() && button_caption(button).as_deref() == Some(caption))
        .unwrap_or_else(|| panic!("no {caption} button on screen"))
}

/// Selects key 3 on the deck and opens "How it looks".
fn open_the_picture(harness: &Harness) {
    let preview = harness.session.runtime().preview().expect("the preview");
    preview
        .control(ControlRef::Key(3))
        .unwrap()
        .downcast::<Button>()
        .unwrap()
        .emit_clicked();
    let header = with_class(harness.window.upcast_ref(), "step-header")
        .into_iter()
        .find(|header| {
            label_texts(header)
                .iter()
                .any(|text| text == "How it looks")
        })
        .expect("step 2")
        .downcast::<Button>()
        .unwrap();
    if !descendants_of::<Button>(harness.window.upcast_ref())
        .iter()
        .any(|button| button.is_mapped() && button_caption(button).as_deref() == Some("Image…"))
    {
        header.emit_clicked();
    }
    wait_for_frame(&harness.window);
}

/// "Image…", then `file` picked in the chooser it opens.
fn choose(harness: &Harness, file: &std::path::Path) {
    let open = || {
        gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|window| window.downcast::<gtk::FileChooserDialog>().ok())
            .find(|chooser| chooser.is_visible())
    };
    shown_button(harness, "Image…").emit_clicked();
    super::harness::wait_within("the file chooser", Duration::from_secs(10), move || {
        open().is_some()
    });
    let chooser = open().unwrap();
    chooser.set_file(&gtk::gio::File::for_path(file)).unwrap();
    let chosen = chooser.clone();
    super::harness::wait_within(
        "the file to be chosen",
        Duration::from_secs(10),
        move || chosen.file().is_some(),
    );
    chooser.response(ResponseType::Accept);
    super::harness::wait_within("the chooser to close", Duration::from_secs(10), move || {
        open().is_none()
    });
}

/// The bytes of the picture the stores hold for key 3.
fn kept(harness: &Harness) -> Option<Vec<u8>> {
    let artwork = harness.session.runtime().artwork().clone();
    let store = artwork.store.borrow();
    let path = store
        .as_ref()
        .unwrap()
        .assigned_path_in_layer("Base", KEY)?;
    Some(std::fs::read(path).unwrap())
}

fn said(harness: &Harness, text: &str) -> bool {
    descendants_of::<Label>(harness.window.upcast_ref())
        .iter()
        .any(|label| label.is_mapped() && label.text().starts_with(text))
}

/// `artwork.conf` made unwritable while this lives: a folder stands where it goes.
struct Refusing(std::path::PathBuf, Vec<u8>);

impl Refusing {
    fn disk(harness: &Harness) -> Self {
        let path = harness.root(&PLUS).join("artwork.conf");
        let previous = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("sentinel"), b"keep").unwrap();
        Self(path, previous)
    }
}

impl Drop for Refusing {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
        std::fs::write(&self.0, &self.1).unwrap();
    }
}

fn chosen_pictures() {
    let Some(harness) = start("picture-chooser", |_| {}) else {
        return;
    };
    let red = picture_file("chooser-red", 0xff00_00ff);
    let green = picture_file("chooser-green", 0x00ff_00ff);
    let blue = picture_file("chooser-blue", 0x0000_ffff);
    let [red_bytes, green_bytes] = [&red, &green].map(|file| std::fs::read(file).unwrap());

    open_the_picture(&harness);
    choose(&harness, &red);
    assert_eq!(kept(&harness), Some(red_bytes.clone()));
    // Quit and opened again: the picture is the key's, and is offered to be cleared.
    let harness = harness.reopen();
    open_the_picture(&harness);
    assert_eq!(kept(&harness), Some(red_bytes.clone()));
    assert!(shown_button(&harness, "Clear image").is_sensitive());

    let autosave = harness.session.runtime().binding_ui().autosave.clone();
    choose(&harness, &green);
    assert_eq!(kept(&harness), Some(green_bytes.clone()));
    let steps = autosave.history_len();
    {
        let _disk = Refusing::disk(&harness);
        // A refused Undo changes nothing and stays on offer.
        autosave.undo_button().emit_clicked();
        assert_eq!(kept(&harness), Some(green_bytes.clone()));
        assert_eq!(autosave.history_len(), steps);
        // A refused choice says so: nothing is changed, recorded or called saved.
        choose(&harness, &blue);
        wait_for_frame(&harness.window);
        assert!(said(&harness, "Could not assign image: "));
        assert_eq!(kept(&harness), Some(green_bytes.clone()));
        assert_eq!(autosave.history_len(), steps);
    }
    autosave.undo_button().emit_clicked();
    assert_eq!(kept(&harness), Some(red_bytes.clone()));
    let harness = harness.reopen();
    open_the_picture(&harness);
    assert_eq!(kept(&harness), Some(red_bytes));
    for file in [red, green, blue] {
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn a_picture_from_the_file_chooser_is_kept_undone_and_never_claimed_when_refused() {
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    if std::env::var_os(CHILD).is_some() {
        run_gtk_test(chosen_pictures);
        return;
    }
    // GTK's own chooser, never a desktop portal's: the test can see it, and nothing opens on
    // the desktop of whoever runs it. GTK reads these as it starts, hence a child process.
    let own = std::env::temp_dir().join(format!("sdeck-picture-chooser-{}", std::process::id()));
    let test = std::thread::current().name().unwrap().to_owned();
    let folders = own.clone();
    let status = super::harness::holding_the_display(move || {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args([test.as_str(), "--exact", "--nocapture", "--test-threads=1"])
            .env(CHILD, "1")
            .env("GDK_DEBUG", "no-portals")
            .env("GSETTINGS_BACKEND", "memory")
            .env("XDG_CONFIG_HOME", folders.join("config"))
            .env("XDG_DATA_HOME", folders.join("data"))
            .status()
            .unwrap()
    });
    let _ = std::fs::remove_dir_all(own);
    assert!(status.success(), "the chooser's process failed: {status}");
}
