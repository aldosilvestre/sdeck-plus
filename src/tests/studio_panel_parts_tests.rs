//! The step panel's three other parts, each built alone in a test window: the large preview of
//! the selected control (`studio::control_preview`), the chosen action's card
//! (`studio::action_card`) and the guidance shown with nothing selected (`studio::idle_panel`).
//! `STREAMDECK_PANEL_PARTS_QA_DIR=<dir>` also writes dark and light PNGs of them.
use super::*;
use crate::studio::action_card::{ActionCard, ChosenAction};
use crate::studio::control_preview::{Art, ControlPreview, Face, PREVIEW_MAX_WIDTH};
use crate::studio::idle_panel::IdlePanel;
use crate::studio::steps::{
    EntryIcon, EntryTone, FooterSlot, StatusTone, Step, StepPanel, StepState, PANEL_MIN_WIDTH,
    PANEL_WIDTH,
};
use gtk::gdk_pixbuf::{Colorspace, Pixbuf};
use sdeck_plus::device_model::{
    DeviceModel, CLASSIC, MINI, NEO, PLUS, PLUS_XL, VIRTUAL_CLASSIC, XL,
};
use sdeck_plus::info::{Glyph, InfoSource, InfoValue};
use std::path::{Path, PathBuf};

/// The surface of every key, strip and window, in both themes.
const HARDWARE: [u8; 3] = [0x08, 0x09, 0x0b];
const RED: [u8; 3] = [0xd0, 0x20, 0x20];
const GREEN: [u8; 3] = [0x20, 0xb0, 0x40];
const BLUE: [u8; 3] = [0x20, 0x40, 0xd0];
const WHITE: [u8; 3] = [0xf0, 0xf0, 0xf0];
const ORANGE: [u8; 3] = [0xd0, 0x80, 0x10];
/// The room a face has in the narrow panel: its 318 px less the panel's edge, the flow's and the
/// preview card's padding and the card's edges.
const NARROW_ROOM: i32 = PANEL_MIN_WIDTH - 1 - 2 * 14 - 2 * 10 - 2;

/// A window holding one widget, styled as the app styles its own.
struct Window(ApplicationWindow);

impl Window {
    fn new(child: &impl IsA<gtk::Widget>, width: i32, height: i32) -> Self {
        gtk::Settings::default()
            .expect("GTK settings")
            .set_gtk_enable_animations(false);
        let window = ApplicationWindow::builder()
            .default_width(width)
            .default_height(height)
            .build();
        install_style(&window);
        window.set_child(Some(child));
        window.present();
        let window = Self(window);
        window.settle();
        window
    }

    fn settle(&self) {
        for _ in 0..3 {
            wait_for_frame(&self.0);
        }
    }

    /// The colour drawn at (`x`, `y`) of `widget`.
    fn pixel(&self, widget: &impl IsA<gtk::Widget>, x: i32, y: i32) -> [u8; 3] {
        self.settle();
        let pixels = rendered_pixels(&self.0, widget);
        let width = widget.as_ref().width();
        let at = ((y * width + x) * 4) as usize;
        // The texture's memory is B, G, R, A.
        [pixels[at + 2], pixels[at + 1], pixels[at]]
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.0.destroy();
    }
}

fn near(actual: [u8; 3], wanted: [u8; 3]) -> bool {
    actual
        .iter()
        .zip(wanted)
        .all(|(actual, wanted)| actual.abs_diff(wanted) <= 12)
}

#[track_caller]
fn assert_colour(actual: [u8; 3], wanted: [u8; 3], what: &str) {
    assert!(
        near(actual, wanted),
        "{what}: {actual:?}, expected {wanted:?}"
    );
}

fn rgba(colour: [u8; 3]) -> u32 {
    u32::from_be_bytes([colour[0], colour[1], colour[2], 0xff])
}

fn pixbuf(width: i32, height: i32, colour: [u8; 3]) -> Pixbuf {
    let pixbuf = Pixbuf::new(Colorspace::Rgb, true, 8, width, height).expect("a pixbuf");
    pixbuf.fill(rgba(colour));
    pixbuf
}

fn solid(width: i32, height: i32, colour: [u8; 3]) -> gtk::gdk::Paintable {
    gtk::gdk::Texture::for_pixbuf(&pixbuf(width, height, colour)).upcast()
}

/// A strip picture with one colour per column of `column` pixels.
fn columns(column: i32, height: i32, colours: &[[u8; 3]]) -> gtk::gdk::Paintable {
    let image = pixbuf(column * colours.len() as i32, height, HARDWARE);
    for (index, colour) in colours.iter().enumerate() {
        image
            .new_subpixbuf(index as i32 * column, 0, column, height)
            .fill(rgba(*colour));
    }
    gtk::gdk::Texture::for_pixbuf(&image).upcast()
}

fn paintable(colour: [u8; 3]) -> Art {
    Art::Paintable(solid(120, 120, colour))
}

fn tree(root: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut found = vec![root.clone()];
    let mut child = root.first_child();
    while let Some(next) = child {
        found.extend(tree(&next));
        child = next.next_sibling();
    }
    found
}

fn with_class(root: &gtk::Widget, class: &str) -> Vec<gtk::Widget> {
    tree(root)
        .into_iter()
        .filter(|widget| widget.has_css_class(class))
        .collect()
}

#[track_caller]
fn one(root: &gtk::Widget, class: &str) -> gtk::Widget {
    let mut found = with_class(root, class);
    assert_eq!(found.len(), 1, "exactly one .{class}");
    found.remove(0)
}

fn mapped(root: &gtk::Widget, class: &str) -> bool {
    with_class(root, class)
        .iter()
        .any(|widget| widget.is_mapped())
}

fn labels(root: &gtk::Widget) -> Vec<Label> {
    tree(root)
        .into_iter()
        .filter(|widget| widget.is_mapped())
        .filter_map(|widget| widget.downcast::<Label>().ok())
        .collect()
}

fn texts(root: &gtk::Widget) -> Vec<String> {
    labels(root)
        .iter()
        .map(|label| label.text().to_string())
        .collect()
}

#[track_caller]
fn label_of(widget: &gtk::Widget) -> Label {
    widget.clone().downcast::<Label>().expect("a label")
}

/// The face of the preview: the hardware the control is.
#[track_caller]
fn face_size(preview: &ControlPreview) -> (i32, i32) {
    let face = one(preview.widget(), "preview-face");
    (face.width(), face.height())
}

fn pictures(root: &gtk::Widget) -> Vec<Picture> {
    tree(root)
        .into_iter()
        .filter_map(|widget| widget.downcast::<Picture>().ok())
        .collect()
}

/// `widget` within `area`, in `area`'s coordinates.
fn bounds(widget: &impl IsA<gtk::Widget>, area: &impl IsA<gtk::Widget>) -> (f32, f32, f32, f32) {
    let bounds = widget
        .as_ref()
        .compute_bounds(area)
        .expect("widgets of one tree");
    (bounds.x(), bounds.y(), bounds.width(), bounds.height())
}

fn minimum_width(widget: &gtk::Widget) -> i32 {
    widget.measure(Orientation::Horizontal, -1).0
}

fn show(preview: &ControlPreview, window: &Window, model: &DeviceModel, face: Face) {
    preview.show(model, &face, "Control");
    window.settle();
}

fn span(first: u8, last: u8) -> SectionSpan {
    SectionSpan { first, last }
}

#[test]
fn a_key_shows_the_decks_picture_and_its_hold_badge() {
    run_gtk_test(|| {
        let preview = ControlPreview::new();
        let window = Window::new(preview.widget(), 318, 300);
        let key = |hold| Face::Key {
            art: paintable(RED),
            hold,
        };
        preview.show(&PLUS, &key(true), "Key 1");
        window.settle();
        assert_eq!(face_size(&preview), (112, 112));
        let face = one(preview.widget(), "preview-face");
        assert_colour(window.pixel(&face, 56, 56), RED, "the key's picture");
        let badge = one(preview.widget(), "preview-hold-badge");
        assert!(badge.is_mapped());
        assert_eq!(label_of(&badge).text(), "hold");
        // In the top right corner of the key.
        let (x, y, width, _) = bounds(&badge, &face);
        assert!(
            x + width >= 112.0 - 10.0 && x + width <= 112.0,
            "{x} {width}"
        );
        assert!((0.0..=10.0).contains(&y), "{y}");
        accessible_name::assert_label(preview.widget(), "Preview of Key 1, with a hold action");

        preview.show(&PLUS, &key(false), "Key 2");
        window.settle();
        assert!(with_class(preview.widget(), "preview-hold-badge").is_empty());
        accessible_name::assert_label(preview.widget(), "Preview of Key 2");
        assert_eq!(with_class(preview.widget(), "preview-face").len(), 1);
    });
}

#[test]
fn the_preview_follows_the_decks_own_picture_until_another_control_is_shown() {
    run_gtk_test(|| {
        let preview = ControlPreview::new();
        let window = Window::new(preview.widget(), 318, 300);
        let source = Picture::new();
        source.set_visible(false);
        show(
            &preview,
            &window,
            &PLUS,
            Face::Key {
                art: Art::Follow(source.clone()),
                hold: false,
            },
        );
        let face = one(preview.widget(), "preview-face");
        let shown = pictures(&face);
        assert_eq!(shown.len(), 1);
        assert!(!shown[0].is_visible(), "an empty key shows no picture");
        assert_colour(window.pixel(&face, 56, 56), HARDWARE, "an empty key");

        // The deck paints its picture: the preview shows it at once.
        source.set_paintable(Some(&solid(120, 120, RED)));
        source.set_visible(true);
        assert_colour(window.pixel(&face, 56, 56), RED, "the deck's picture");
        source.set_paintable(Some(&solid(120, 120, BLUE)));
        assert_colour(window.pixel(&face, 56, 56), BLUE, "the next reading");

        // Another control: the old widgets go, and nothing follows the deck any more.
        let old = shown[0].downgrade();
        drop(shown);
        drop(face);
        show(&preview, &window, &PLUS, Face::TouchButton);
        assert!(old.upgrade().is_none(), "the old picture is gone");
        source.set_paintable(Some(&solid(120, 120, GREEN)));
        preview.clear();
        assert!(with_class(preview.widget(), "preview-face").is_empty());
        assert!(!preview.widget().is_visible());
    });
}

#[test]
fn hardware_stays_dark_in_the_light_theme() {
    run_gtk_test(|| {
        let settings = gtk::Settings::default().unwrap();
        let before = (
            settings.gtk_theme_name(),
            settings.is_gtk_application_prefer_dark_theme(),
        );
        settings.set_gtk_theme_name(Some("Adwaita"));
        settings.set_gtk_application_prefer_dark_theme(false);
        let preview = ControlPreview::new();
        let window = Window::new(preview.widget(), 318, 300);
        show(
            &preview,
            &window,
            &PLUS,
            Face::Key {
                art: Art::Blank,
                hold: false,
            },
        );
        let face = one(preview.widget(), "preview-face");
        let surface = window.pixel(&face, 56, 56);
        show(
            &preview,
            &window,
            &PLUS,
            Face::Dial {
                icon: None,
                legend: Some("Volume".into()),
            },
        );
        #[allow(deprecated)]
        let legend = one(preview.widget(), "dial-legend").style_context().color();
        let plate = window.pixel(&one(preview.widget(), "preview-face"), 12, 60);
        settings.set_gtk_theme_name(before.0.as_deref());
        settings.set_gtk_application_prefer_dark_theme(before.1);
        assert_colour(surface, HARDWARE, "a key in the light theme");
        assert!(legend.red() > 0.7 && legend.green() > 0.7, "light legend");
        assert!(plate.iter().all(|&channel| channel < 0x60), "{plate:?}");
    });
}

#[test]
fn every_control_of_every_model_fits_the_narrow_panel_at_the_devices_shape() {
    run_gtk_test(|| {
        let preview = ControlPreview::new();
        let panel = StepPanel::new();
        panel.set_preview(Some(preview.widget()));
        let window = Window::new(panel.widget(), PANEL_MIN_WIDTH, 600);
        const { assert!(PREVIEW_MAX_WIDTH <= NARROW_ROOM) };
        let long = "A very very long dial legend that must not widen the panel";
        for model in DeviceModel::connectable() {
            let mut faces = vec![Face::Key {
                art: paintable(RED),
                hold: true,
            }];
            if model.dials > 0 {
                faces.push(Face::Dial {
                    icon: Some(BindingIcon::Mute),
                    legend: Some(long.into()),
                });
            }
            if model.has_touch() {
                faces.push(Face::Strip {
                    merged: Vec::new(),
                    sections: Vec::new(),
                    background: Art::Blank,
                });
                for first in model.zone_numbers() {
                    for last in first..=model.zones() {
                        faces.push(Face::Section {
                            span: span(first, last),
                            art: Art::Blank,
                            background: Art::Blank,
                        });
                    }
                }
            }
            if model.touch_buttons > 0 {
                faces.push(Face::TouchButton);
            }
            if model.has_info_window() {
                faces.push(Face::Window { art: Art::Blank });
            }
            if model.has_keypad_background() {
                faces.push(Face::Background {
                    art: Art::Blank,
                    keys: Vec::new(),
                });
            }
            for face in faces {
                show(&preview, &window, model, face);
                let (width, height) = face_size(&preview);
                assert!(
                    width > 0 && height > 0 && width <= PREVIEW_MAX_WIDTH,
                    "{} {width}x{height}",
                    model.id
                );
                assert!(
                    minimum_width(preview.widget()) <= NARROW_ROOM,
                    "{}",
                    model.id
                );
                assert_eq!(panel.widget().width(), PANEL_MIN_WIDTH, "{}", model.id);
                let (x, _, face_width, _) =
                    bounds(&one(preview.widget(), "preview-face"), panel.widget());
                assert!(
                    x >= 0.0 && x + face_width <= PANEL_MIN_WIDTH as f32,
                    "{} {x} {face_width}",
                    model.id
                );
            }
        }
    });
}

#[test]
fn each_face_keeps_the_shape_the_device_has() {
    run_gtk_test(|| {
        let preview = ControlPreview::new();
        let window = Window::new(preview.widget(), 340, 400);
        let size = |model: &DeviceModel, face: Face| {
            show(&preview, &window, model, face);
            face_size(&preview)
        };
        let section = |first, last| Face::Section {
            span: span(first, last),
            art: Art::Blank,
            background: Art::Blank,
        };
        let strip = || Face::Strip {
            merged: Vec::new(),
            sections: Vec::new(),
            background: Art::Blank,
        };
        assert_eq!(size(&PLUS, section(1, 1)), (200, 100));
        assert_eq!(size(&PLUS, section(2, 3)), (248, 62));
        assert_eq!(size(&PLUS, strip()), (248, 31));
        assert_eq!(size(&PLUS_XL, section(6, 6)), (200, 100));
        assert_eq!(size(&PLUS_XL, strip()), (248, 21));
        assert_eq!(size(&NEO, Face::Window { art: Art::Blank }), (248, 58));
        assert_eq!(size(&NEO, Face::TouchButton), (72, 72));
        let background = || Face::Background {
            art: Art::Blank,
            keys: Vec::new(),
        };
        assert_eq!(size(&CLASSIC, background()), (248, 141));
        assert_eq!(size(&VIRTUAL_CLASSIC, background()), (248, 141));
        let key = Face::Key {
            art: Art::Blank,
            hold: false,
        };
        for model in [&PLUS, &MINI, &XL] {
            assert_eq!(size(model, key.clone()), (112, 112));
        }
        // A control the model has not got shows nothing.
        preview.show(&MINI, &section(1, 1), "Section 1");
        window.settle();
        assert!(with_class(preview.widget(), "preview-face").is_empty());
        assert!(!preview.widget().is_visible());
    });
}

#[test]
fn a_section_shows_its_share_of_the_strip_background_under_its_picture() {
    run_gtk_test(|| {
        let preview = ControlPreview::new();
        let window = Window::new(preview.widget(), 340, 300);
        let stripes = columns(200, 100, &[RED, GREEN, BLUE, WHITE]);
        let section = |first, last, art| Face::Section {
            span: span(first, last),
            art,
            background: Art::Paintable(stripes.clone()),
        };
        show(&preview, &window, &PLUS, section(3, 3, Art::Blank));
        let face = one(preview.widget(), "preview-face");
        for x in [3, 100, 196] {
            assert_colour(window.pixel(&face, x, 50), BLUE, "section 3's share");
        }
        show(&preview, &window, &PLUS, section(2, 3, Art::Blank));
        let face = one(preview.widget(), "preview-face");
        assert_colour(window.pixel(&face, 3, 30), GREEN, "the merge's left half");
        assert_colour(window.pixel(&face, 244, 30), BLUE, "the merge's right half");
        show(&preview, &window, &PLUS, section(1, 1, paintable(ORANGE)));
        let face = one(preview.widget(), "preview-face");
        assert_colour(
            window.pixel(&face, 100, 50),
            ORANGE,
            "the section's own picture",
        );
    });
}

#[test]
fn the_strip_places_each_sections_picture_where_the_deck_does() {
    run_gtk_test(|| {
        let preview = ControlPreview::new();
        let window = Window::new(preview.widget(), 340, 300);
        show(
            &preview,
            &window,
            &PLUS,
            Face::Strip {
                merged: vec![span(2, 3)],
                sections: [RED, GREEN, BLUE, WHITE].map(paintable).to_vec(),
                background: Art::Blank,
            },
        );
        let face = one(preview.widget(), "preview-face");
        assert_eq!((face.width(), face.height()), (248, 31));
        assert_colour(window.pixel(&face, 31, 15), RED, "section 1");
        assert_colour(window.pixel(&face, 70, 15), GREEN, "the merge's left end");
        assert_colour(window.pixel(&face, 178, 15), GREEN, "the merge's right end");
        assert_colour(window.pixel(&face, 217, 15), WHITE, "section 4");
        for x in (0..248).step_by(2) {
            let colour = window.pixel(&face, x, 15);
            assert!(!near(colour, BLUE), "the absorbed section shows at {x}");
        }
    });
}

#[test]
fn the_keypad_background_shows_through_the_key_windows_only() {
    run_gtk_test(|| {
        let preview = ControlPreview::new();
        let window = Window::new(preview.widget(), 340, 300);
        for model in [&CLASSIC, &VIRTUAL_CLASSIC] {
            let mut keys = vec![Art::Blank; usize::from(model.keys())];
            keys[0] = paintable(RED);
            show(
                &preview,
                &window,
                model,
                Face::Background {
                    art: Art::Paintable(solid(480, 272, ORANGE)),
                    keys,
                },
            );
            let face = one(preview.widget(), "preview-face");
            let centre = |key: u8| {
                let (x, y, width, height) = model.key_on_background(key).unwrap();
                let scale = 248.0 / 480.0;
                (
                    (f64::from(x + width / 2) * scale) as i32,
                    (f64::from(y + height / 2) * scale) as i32,
                )
            };
            let (first, second, last) = (centre(1), centre(2), centre(model.keys()));
            assert_colour(
                window.pixel(&face, first.0, first.1),
                RED,
                "key 1's picture",
            );
            assert_colour(window.pixel(&face, second.0, second.1), ORANGE, "key 2");
            assert_colour(window.pixel(&face, last.0, last.1), ORANGE, "the last key");
            let gap = ((first.0 + second.0) / 2, first.1);
            assert_colour(window.pixel(&face, gap.0, gap.1), HARDWARE, "between keys");
        }
    });
}

#[test]
fn a_dial_shows_the_knobs_icon_and_its_legend() {
    run_gtk_test(|| {
        let preview = ControlPreview::new();
        let window = Window::new(preview.widget(), 318, 300);
        let dial = |icon, legend: Option<&str>| Face::Dial {
            icon,
            legend: legend.map(str::to_owned),
        };
        let knob = |preview: &ControlPreview| {
            window.settle();
            let knob = one(preview.widget(), "preview-knob");
            assert_eq!((knob.width(), knob.height()), (84, 84));
            rendered_pixels(&window.0, &knob)
        };
        let long = "Microphone volume of the streaming input";
        show(&preview, &window, &PLUS, dial(None, None));
        let bare = knob(&preview);
        assert!(!mapped(preview.widget(), "dial-legend"));
        // "None" keeps a control visually empty, as on the deck.
        show(
            &preview,
            &window,
            &PLUS,
            dial(Some(BindingIcon::NoAction), None),
        );
        assert!(knob(&preview) == bare);
        show(
            &preview,
            &window,
            &PLUS,
            dial(Some(BindingIcon::Mute), Some(long)),
        );
        assert!(knob(&preview) != bare, "the icon is drawn");
        let legend = label_of(&one(preview.widget(), "dial-legend"));
        assert_eq!(legend.text(), long);
        assert_eq!(legend.tooltip_text().as_deref(), Some(long));
        assert!(legend.layout().is_ellipsized());
        assert!(legend.width() <= face_size(&preview).0);
    });
}

#[test]
fn the_info_window_names_itself_until_it_has_a_picture() {
    run_gtk_test(|| {
        let preview = ControlPreview::new();
        let window = Window::new(preview.widget(), 340, 300);
        show(&preview, &window, &NEO, Face::Window { art: Art::Blank });
        assert_eq!(texts(preview.widget()), ["Info window"]);
        let source = Picture::new();
        source.set_visible(false);
        let follow = Face::Window {
            art: Art::Follow(source.clone()),
        };
        show(&preview, &window, &NEO, follow);
        assert_eq!(texts(preview.widget()), ["Info window"]);
        source.set_paintable(Some(&solid(248, 58, GREEN)));
        source.set_visible(true);
        window.settle();
        assert!(texts(preview.widget()).is_empty());
        let face = one(preview.widget(), "preview-face");
        assert_colour(window.pixel(&face, 124, 29), GREEN, "the window's picture");
    });
}

#[test]
fn the_preview_is_the_picture_the_deck_shows_now() {
    run_gtk_test(|| {
        let Some(f) = preview_model_tests::model_fixture("panel-preview", &PLUS, |store, _| {
            store
                .bind("Base", Trigger::KeyPress(1), Action::Emit("live".into()))
                .unwrap();
        }) else {
            return;
        };
        let deck = f
            .artwork
            .pictures
            .borrow()
            .iter()
            .find(|(target, _)| *target == ArtworkTarget::Keypad(1))
            .map(|(_, picture)| picture.clone())
            .expect("the deck's picture of key 1");
        let preview = ControlPreview::new();
        let window = Window::new(preview.widget(), 318, 300);
        show(
            &preview,
            &window,
            &PLUS,
            Face::Key {
                art: Art::Follow(deck.clone()),
                hold: false,
            },
        );
        let shown = pictures(preview.widget()).remove(0);
        assert!(deck.paintable().is_some(), "the binding's icon is composed");
        assert_eq!(shown.paintable(), deck.paintable());
        let before = deck.paintable();
        f.artwork.refresh(true);
        assert_ne!(deck.paintable(), before, "the deck painted again");
        assert_eq!(shown.paintable(), deck.paintable());

        // Live information on the key: each reading reaches the preview with the deck.
        f.layers
            .borrow_mut()
            .set_info("Base", &Trigger::KeyPress(1), Some(InfoSource::Volume))
            .unwrap();
        f.artwork.refresh(true);
        let before = deck.paintable();
        f.artwork.update_info(
            InfoSource::Volume,
            InfoValue::gauge(Glyph::Speaker, 45, "45%".into()),
        );
        assert_ne!(deck.paintable(), before, "the deck painted the reading");
        assert_eq!(shown.paintable(), deck.paintable());

        // The deck's widgets going first leaves nothing to let go of.
        drop(deck);
        drop(f);
        preview.clear();
        assert!(with_class(preview.widget(), "preview-face").is_empty());
    });
}

#[test]
fn the_background_preview_is_what_the_decks_keys_show() {
    run_gtk_test(|| {
        let pictures_dir =
            std::env::temp_dir().join(format!("panel-background-{}", std::process::id()));
        std::fs::create_dir_all(&pictures_dir).unwrap();
        let file = pictures_dir.join("orange.png");
        pixbuf(960, 544, ORANGE).savev(&file, "png", &[]).unwrap();
        let Some(f) = preview_model_tests::model_fixture("panel-bg", &CLASSIC, |_, images| {
            images
                .assign_in_layer("Base", ArtworkTarget::TouchStripBackground, &file)
                .unwrap();
        }) else {
            return;
        };
        std::fs::remove_dir_all(&pictures_dir).unwrap();
        let deck = |wanted: ArtworkTarget| {
            f.artwork
                .pictures
                .borrow()
                .iter()
                .find(|(target, _)| *target == wanted)
                .map(|(_, picture)| picture.clone())
                .expect("the deck's picture")
        };
        let preview = ControlPreview::new();
        let window = Window::new(preview.widget(), 318, 300);
        show(
            &preview,
            &window,
            &CLASSIC,
            Face::Background {
                art: Art::Follow(deck(ArtworkTarget::TouchStripBackground)),
                keys: CLASSIC
                    .key_numbers()
                    .map(|key| Art::Follow(deck(ArtworkTarget::Keypad(key))))
                    .collect(),
            },
        );
        let face = one(preview.widget(), "preview-face");
        // Key 7's window shows its share of the background, the space beside it does not.
        let (x, y, width, height) = CLASSIC.key_on_background(7).unwrap();
        let scale = 248.0 / 480.0;
        let at = |pixels: u32| (f64::from(pixels) * scale) as i32;
        let centre = (at(x + width / 2), at(y + height / 2));
        assert_colour(window.pixel(&face, centre.0, centre.1), ORANGE, "key 7");
        assert_colour(
            window.pixel(&face, at(x + width) + 2, centre.1),
            HARDWARE,
            "between keys",
        );
    });
}

// --- The chosen action's card ---

fn shortcut() -> ChosenAction {
    ChosenAction {
        icon: EntryIcon::Widget(Rc::new(|| {
            binding_icon::binding_icon(BindingIcon::Shortcut).upcast()
        })),
        tone: EntryTone::Default,
        name: "Shortcut".into(),
        category: "Basic".into(),
        unavailable: None,
    }
}

const REASON: &str = "Plugin \"hello\" is not installed. The saved action \"say\" and its settings are kept; install the plugin and rescan, or choose another action.";

fn missing() -> ChosenAction {
    ChosenAction {
        icon: EntryIcon::Named("application-x-addon-symbolic".into()),
        tone: EntryTone::Default,
        name: "Say hello".into(),
        category: "Plugins".into(),
        unavailable: Some(REASON.into()),
    }
}

fn change_button(card: &ActionCard) -> Button {
    one(card.widget(), "action-card-change")
        .downcast::<Button>()
        .expect("a button")
}

#[test]
fn the_card_names_the_chosen_action_and_offers_change() {
    run_gtk_test(|| {
        let card = ActionCard::new();
        let window = Window::new(card.widget(), 318, 200);
        let changes = Rc::new(Cell::new(0));
        let count = changes.clone();
        card.connect_change(move || count.set(count.get() + 1));
        card.set_action(&shortcut());
        window.settle();
        assert_eq!(texts(card.widget()), ["Shortcut", "Basic", "Change"]);
        let name = label_of(&one(card.widget(), "action-card-name"));
        assert_eq!(name.tooltip_text().as_deref(), Some("Shortcut"));
        assert!(!mapped(card.widget(), "action-card-problem"));
        assert!(!card.widget().has_css_class("action-card-unavailable"));
        accessible_name::assert_label(card.widget(), "Action: Shortcut, Basic");

        let change = change_button(&card);
        accessible_name::assert_label(&change, "Change action");
        assert!(change.is_focusable() && change.is_sensitive());
        card.focus_change();
        assert_eq!(
            gtk::prelude::GtkWindowExt::focus(&window.0),
            Some(change.clone().upcast())
        );
        assert_eq!(changes.get(), 0);
        change.emit_clicked();
        assert_eq!(changes.get(), 1);

        // Another action replaces the icon and takes its colour.
        card.set_action(&ChosenAction {
            tone: EntryTone::Media,
            name: "Mute".into(),
            category: "Multimedia".into(),
            ..shortcut()
        });
        window.settle();
        let icon = one(card.widget(), "action-card-icon");
        assert!(icon.has_css_class("picker-tone-media"));
        assert_eq!(with_class(&icon, "binding-icon").len(), 1);
        assert_eq!(texts(card.widget()), ["Mute", "Multimedia", "Change"]);
    });
}

#[test]
fn an_unavailable_action_says_why_and_can_still_be_changed() {
    run_gtk_test(|| {
        let card = ActionCard::new();
        let window = Window::new(card.widget(), 318, 300);
        let changes = Rc::new(Cell::new(0));
        let count = changes.clone();
        card.connect_change(move || count.set(count.get() + 1));
        card.set_action(&missing());
        window.settle();
        assert!(card.widget().has_css_class("action-card-unavailable"));
        assert_eq!(
            texts(card.widget()),
            ["Say hello", "Plugins", "Change", "Unavailable", REASON]
        );
        let reason = label_of(&one(card.widget(), "action-card-reason"));
        assert!(!reason.layout().is_ellipsized(), "the whole reason is read");
        assert!(reason.layout().line_count() > 1);
        assert!(mapped(card.widget(), "action-card-problem"));
        accessible_name::assert_label(
            card.widget(),
            &format!("Action: Say hello, Plugins. Unavailable: {REASON}"),
        );
        let change = change_button(&card);
        assert!(change.is_sensitive());
        change.emit_clicked();
        assert_eq!(changes.get(), 1);

        card.set_action(&shortcut());
        window.settle();
        assert!(!card.widget().has_css_class("action-card-unavailable"));
        assert!(!mapped(card.widget(), "action-card-problem"));
        assert_eq!(texts(card.widget()), ["Shortcut", "Basic", "Change"]);
    });
}

#[test]
fn long_names_are_cut_with_a_tooltip_and_never_widen_the_panel() {
    run_gtk_test(|| {
        let card = ActionCard::new();
        let panel = StepPanel::new();
        panel.content(Step::Action).append(card.widget());
        panel.set_step_open(Step::Action, true);
        let window = Window::new(panel.widget(), PANEL_MIN_WIDTH, 500);
        let name = "Set the brightness of every connected device to the evening level";
        let category = "Plugin · A plugin with a very long name that goes on and on";
        let reason = format!("Missing file: /home/someone/{}", "sounds-".repeat(20));
        card.set_action(&ChosenAction {
            name: name.into(),
            category: category.into(),
            unavailable: Some(reason),
            ..shortcut()
        });
        window.settle();
        assert_eq!(panel.widget().width(), PANEL_MIN_WIDTH);
        let (x, _, width, _) = bounds(card.widget(), panel.widget());
        assert!(
            x >= 0.0 && x + width <= PANEL_MIN_WIDTH as f32,
            "{x} {width}"
        );
        for (class, full) in [
            ("action-card-name", name),
            ("action-card-category", category),
        ] {
            let label = label_of(&one(card.widget(), class));
            assert!(label.layout().is_ellipsized(), "{class}");
            assert_eq!(label.tooltip_text().as_deref(), Some(full), "{class}");
        }
        let (x, _, width, _) = bounds(&change_button(&card), card.widget());
        assert!(x >= 0.0 && x + width <= card.widget().width() as f32);
    });
}

// --- Nothing selected ---

#[test]
fn the_guidance_names_the_controls_of_the_shown_model() {
    run_gtk_test(|| {
        let panel = IdlePanel::new(&PLUS);
        let window = Window::new(panel.widget(), 340, 600);
        let intro =
            |controls: &str| format!("Click {controls} on the deck. Then follow three steps.");
        let all = |controls: &str| {
            vec![
                "Select a control".to_owned(),
                intro(controls),
                "1".into(),
                "What it does".into(),
                "Pick an action from the list: Basic, System, Multimedia, Organization, Device or OBS."
                    .into(),
                "2".into(),
                "How it looks".into(),
                "Button text, an image or live information on the key.".into(),
                "3".into(),
                "When it runs".into(),
                "Press or hold 2 seconds, and an optional return to a page.".into(),
            ]
        };
        assert_eq!(
            texts(panel.widget()),
            all("a key, a touch section or a dial")
        );
        for (model, controls) in [
            (&PLUS_XL, "a key, a touch section or a dial"),
            (&CLASSIC, "a key or the background"),
            (&VIRTUAL_CLASSIC, "a key or the background"),
            (&XL, "a key"),
            (&MINI, "a key"),
            (&NEO, "a key, a touch button or the info window"),
            (&PLUS, "a key, a touch section or a dial"),
        ] {
            panel.set_model(model);
            window.settle();
            assert_eq!(texts(panel.widget()), all(controls), "{}", model.id);
        }
    });
}

#[test]
fn the_guidance_fits_the_column_with_even_edges_and_nothing_to_focus() {
    run_gtk_test(|| {
        let panel = IdlePanel::new(&NEO);
        let window = Window::new(panel.widget(), PANEL_MIN_WIDTH, 420);
        // The column with its 1px edge: `width()` alone is what is inside it.
        let (_, _, outer, _) = bounds(panel.widget(), &window.0);
        assert_eq!(outer, PANEL_MIN_WIDTH as f32);
        assert!(minimum_width(panel.widget()) <= PANEL_MIN_WIDTH);
        let natural = panel.widget().measure(Orientation::Horizontal, -1).1;
        assert!(natural <= PANEL_WIDTH, "{natural}");
        for label in labels(panel.widget()) {
            let (x, _, width, _) = bounds(&label, panel.widget());
            assert!(
                x >= 0.0 && x + width <= panel.widget().width() as f32,
                "{}: {x} {width}",
                label.text()
            );
            assert!(!label.layout().is_ellipsized(), "{}", label.text());
        }
        // Right of the column's 1px edge the surface is even: no accent stripe (L8).
        let surface = window.pixel(panel.widget(), 10, 200);
        for x in 1..10 {
            for y in [20, 60, 120] {
                assert_colour(window.pixel(panel.widget(), x, y), surface, "left side");
            }
        }
        assert!(
            tree(panel.widget())
                .iter()
                .all(|widget| !(widget.is::<Button>() || widget.is::<Entry>())),
            "guidance only"
        );
    });
}

// --- Captures ---

/// A key picture as the app composes it.
fn icon_key(model: &DeviceModel, icon: BindingIcon, caption: &str) -> Art {
    let image = sdeck_plus::binding_icons::compose_key_image_for(model, icon, caption, None)
        .unwrap()
        .expect("room for the icon");
    Art::Paintable(gtk::gdk::Texture::for_pixbuf(&image).upcast())
}

fn text_key(text: &str, colour: [u8; 3]) -> Art {
    let value = sdeck_plus::button_text::ButtonText {
        text: text.into(),
        ..Default::default()
    };
    // The composer draws on an opaque picture, as the app's own key pictures are.
    let background = Pixbuf::new(Colorspace::Rgb, false, 8, 120, 120).unwrap();
    background.fill(rgba(colour));
    let image = sdeck_plus::image_output::compose_button_text_over(background, &value).unwrap();
    Art::Paintable(gtk::gdk::Texture::for_pixbuf(&image).upcast())
}

fn section_art(icon: BindingIcon, caption: &str, merged: SectionSpan) -> Art {
    let image = sdeck_plus::binding_icons::compose_span_image_for(
        &PLUS, merged, icon, caption, false, false,
    )
    .unwrap();
    Art::Paintable(gtk::gdk::Texture::for_pixbuf(&image).upcast())
}

/// A picture with visible structure, so a crop or a shift can be seen.
fn scenery(width: i32, height: i32) -> Art {
    let image = pixbuf(width, height, [0x25, 0x4b, 0x75]);
    let colours = [[0x5c, 0x35, 0x66], [0x24, 0x5c, 0x58], [0x66, 0x46, 0x2c]];
    for (index, x) in (0..width).step_by((width / 8).max(1) as usize).enumerate() {
        let band = (width / 16).max(1).min(width - x);
        let top = (index as i32 % 3) * height / 6;
        image
            .new_subpixbuf(x, top, band, height - top)
            .fill(rgba(colours[index % colours.len()]));
    }
    Art::Paintable(gtk::gdk::Texture::for_pixbuf(&image).upcast())
}

fn footer(panel: &StepPanel) {
    let remove = Button::with_label("Remove");
    remove.add_css_class("flat");
    let undo = Button::with_label("Undo");
    let test = Button::with_label("Test action");
    for (slot, button) in [
        (FooterSlot::Remove, remove),
        (FooterSlot::Undo, undo),
        (FooterSlot::Test, test),
    ] {
        panel.set_footer_widget(slot, Some(button.upcast_ref()));
    }
    panel.set_status("Autosaved", StatusTone::Ok);
}

fn capture(directory: &Path, widget: &gtk::Widget, width: i32, height: i32, name: &str) {
    let window = Window::new(widget, width, height);
    window.settle();
    super::documentation_screenshots::save(directory, window.0.upcast_ref(), name);
    window.0.set_child(None::<&gtk::Widget>);
}

#[test]
fn panel_parts_captures_when_a_qa_directory_is_set() {
    if std::env::var_os("STREAMDECK_PANEL_PARTS_QA_DIR").is_none() {
        return;
    }
    run_gtk_test(|| {
        let directory = PathBuf::from(std::env::var_os("STREAMDECK_PANEL_PARTS_QA_DIR").unwrap());
        std::fs::create_dir_all(&directory).unwrap();
        crate::app_icon::register().unwrap();
        let settings = gtk::Settings::default().unwrap();
        let before = (
            settings.gtk_theme_name(),
            settings.is_gtk_application_prefer_dark_theme(),
        );
        for (suffix, theme, dark) in [("dark", "Adwaita-dark", true), ("light", "Adwaita", false)] {
            settings.set_gtk_theme_name(Some(theme));
            settings.set_gtk_application_prefer_dark_theme(dark);

            // Every kind of face, one under another, at the narrow width.
            let faces: [(&DeviceModel, &str, Face); 12] = [
                (
                    &PLUS,
                    "Key: icon, hold",
                    Face::Key {
                        art: icon_key(&PLUS, BindingIcon::Mute, "Media Mute"),
                        hold: true,
                    },
                ),
                (
                    &PLUS,
                    "Key: text, hold",
                    Face::Key {
                        art: text_key("Studio", [0x55, 0x44, 0x7a]),
                        hold: true,
                    },
                ),
                (
                    &PLUS,
                    "Key: empty",
                    Face::Key {
                        art: Art::Blank,
                        hold: false,
                    },
                ),
                (
                    &PLUS,
                    "Dial",
                    Face::Dial {
                        icon: Some(BindingIcon::VolumeUp),
                        legend: Some("Microphone volume of the streaming input".into()),
                    },
                ),
                (
                    &PLUS,
                    "Section",
                    Face::Section {
                        span: span(2, 2),
                        art: section_art(BindingIcon::Mute, "Media Mute", span(2, 2)),
                        background: scenery(800, 100),
                    },
                ),
                (
                    &PLUS,
                    "Merged sections",
                    Face::Section {
                        span: span(2, 3),
                        art: section_art(BindingIcon::PlayPause, "Play / pause", span(2, 3)),
                        background: scenery(800, 100),
                    },
                ),
                (
                    &PLUS,
                    "Whole strip",
                    Face::Strip {
                        merged: vec![span(2, 3)],
                        sections: vec![
                            section_art(BindingIcon::VolumeUp, "Volume", span(1, 1)),
                            section_art(BindingIcon::PlayPause, "Play", span(2, 3)),
                            Art::Blank,
                            section_art(BindingIcon::Mute, "Mute", span(4, 4)),
                        ],
                        background: scenery(800, 100),
                    },
                ),
                (
                    &PLUS_XL,
                    "Whole strip, + XL",
                    Face::Strip {
                        merged: Vec::new(),
                        sections: Vec::new(),
                        background: scenery(1200, 100),
                    },
                ),
                (&NEO, "Touch button", Face::TouchButton),
                (&NEO, "Info window", Face::Window { art: Art::Blank }),
                (
                    &CLASSIC,
                    "Classic background",
                    Face::Background {
                        art: scenery(480, 272),
                        keys: {
                            let mut keys = vec![Art::Blank; 15];
                            keys[0] = icon_key(&CLASSIC, BindingIcon::Mute, "Mute");
                            keys
                        },
                    },
                ),
                (
                    &CLASSIC,
                    "No background",
                    Face::Background {
                        art: Art::Blank,
                        keys: Vec::new(),
                    },
                ),
            ];
            for (width, sheet) in [(PANEL_MIN_WIDTH, "faces-318"), (PANEL_WIDTH, "faces-340")] {
                let column = GtkBox::new(Orientation::Vertical, 6);
                column.add_css_class("step-panel");
                let mut previews = Vec::new();
                for (model, name, face) in &faces {
                    let preview = ControlPreview::new();
                    preview.show(model, face, name);
                    let holder = GtkBox::new(Orientation::Vertical, 6);
                    holder.add_css_class("step-preview");
                    holder.set_margin_start(14);
                    holder.set_margin_end(14);
                    holder.append(preview.widget());
                    let caption = Label::new(Some(name));
                    caption.add_css_class("step-caption-summary");
                    holder.append(&caption);
                    column.append(&holder);
                    previews.push(preview);
                }
                capture(
                    &directory,
                    column.upcast_ref(),
                    width,
                    600,
                    &format!("{sheet}-{suffix}"),
                );
            }

            // The parts in the panel they are for.
            let in_panel = |face: Face, model: &DeviceModel, title: &str, action: ChosenAction| {
                let preview = ControlPreview::new();
                preview.show(model, &face, title);
                let card = ActionCard::new();
                card.set_action(&action);
                let panel = StepPanel::new();
                panel.set_preview(Some(preview.widget()));
                panel.set_title(title);
                panel.set_summary(&format!("Press · {}", action.name));
                panel.content(Step::Action).append(card.widget());
                panel.set_step_summary(Step::Action, &action.name);
                panel.set_step_state(
                    Step::Action,
                    if action.unavailable.is_some() {
                        StepState::Attention
                    } else {
                        StepState::Done
                    },
                );
                panel.set_step_open(Step::Action, true);
                footer(&panel);
                (panel, preview, card)
            };
            let key = |art| Face::Key { art, hold: true };
            for (name, width, parts) in [
                (
                    "panel-key-340",
                    PANEL_WIDTH,
                    in_panel(
                        key(text_key("Play", [0x25, 0x4b, 0x75])),
                        &PLUS,
                        "Key 1",
                        shortcut(),
                    ),
                ),
                (
                    "panel-unavailable-318",
                    PANEL_MIN_WIDTH,
                    in_panel(
                        key(icon_key(&PLUS, BindingIcon::Generic, "Say hello")),
                        &PLUS,
                        "Key 2",
                        missing(),
                    ),
                ),
                (
                    "panel-long-318",
                    PANEL_MIN_WIDTH,
                    in_panel(
                        key(Art::Blank),
                        &PLUS,
                        "Key 3",
                        ChosenAction {
                            tone: EntryTone::Obs,
                            name: "Set source visibility in the current scene".into(),
                            category: "OBS · a very long category name that is cut".into(),
                            ..shortcut()
                        },
                    ),
                ),
            ] {
                capture(
                    &directory,
                    parts.0.widget(),
                    width,
                    600,
                    &format!("{name}-{suffix}"),
                );
            }

            for (model, name) in [(&PLUS, "plus"), (&NEO, "neo"), (&MINI, "mini")] {
                let idle = IdlePanel::new(model);
                capture(
                    &directory,
                    idle.widget(),
                    PANEL_MIN_WIDTH,
                    420,
                    &format!("idle-{name}-{suffix}"),
                );
            }
        }
        settings.set_gtk_theme_name(before.0.as_deref());
        settings.set_gtk_application_prefer_dark_theme(before.1);
    });
}
