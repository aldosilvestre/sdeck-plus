//! The sidebar's page miniatures built from the stores (odd/tasks/guided-workspace.md T5: S1):
//! what each cell reads, the colour of an assigned picture, what an update recomputes and how much
//! picture decoding one update may do. No widgets and no display.

use crate::studio::page_minis::{
    PageMinis, MAX_PICTURE_BYTES, PICTURES_PER_UPDATE, PIXELS_PER_UPDATE,
};
use crate::studio::sidebar::{MiniKey, Rgb};
use gtk::gdk_pixbuf::{Colorspace, Pixbuf};
use sdeck_plus::{
    button_text::ButtonText,
    device_model::{DeviceModel, CLASSIC, MINI, NEO, PLUS, PLUS_XL, VIRTUAL_CLASSIC, XL},
    info::InfoSource,
    layers::{Action, LayerStore, Trigger},
    local_artwork::{ArtworkStore, ArtworkTarget},
};
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const RED: u32 = 0xc81e_28ff;
const BLUE: u32 = 0x1e5a_c8ff;

struct Fixture {
    root: PathBuf,
    model: &'static DeviceModel,
    layers: LayerStore,
    artwork: ArtworkStore,
    minis: PageMinis,
}

impl Fixture {
    fn new(model: &'static DeviceModel) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "sdeck-page-minis-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let layers = LayerStore::open_at_model(&root, model).unwrap();
        let artwork = ArtworkStore::open_at_for_layer_model(&root, None, model).unwrap();
        Self {
            root,
            model,
            layers,
            artwork,
            minis: PageMinis::default(),
        }
    }

    /// A source picture of one colour (`0xRRGGBBAA`).
    fn png(&self, name: &str, width: i32, height: i32, colour: u32) -> PathBuf {
        let picture = Pixbuf::new(Colorspace::Rgb, true, 8, width, height).unwrap();
        picture.fill(colour);
        self.save(name, &picture)
    }

    fn save(&self, name: &str, picture: &Pixbuf) -> PathBuf {
        let path = self.root.join(format!("{name}.png"));
        picture.savev(&path, "png", &[]).unwrap();
        path
    }

    /// Returns the stored asset.
    fn assign(&mut self, layer: &str, number: u8, source: &Path) -> PathBuf {
        self.artwork
            .assign_in_layer(layer, ArtworkTarget::Keypad(number), source)
            .unwrap()
    }

    /// What an import or a reload does: the artwork is opened again from its files.
    fn reopen_artwork(&mut self) {
        self.artwork = ArtworkStore::open_at_for_layer_model(&self.root, None, self.model).unwrap();
    }

    fn bind(&mut self, layer: &str, trigger: Trigger) {
        self.layers
            .bind(layer, trigger, Action::Emit("x".into()))
            .unwrap();
    }

    fn update(&mut self) -> (BTreeSet<String>, bool) {
        let refresh = self
            .minis
            .update(&self.layers, Some(&self.artwork), self.model);
        (refresh.changed, refresh.pending)
    }

    fn cells(&self, layer: &str) -> &[MiniKey] {
        &self.minis.minis()[layer].keys
    }

    /// The cell of key `number`, counted from one.
    fn cell(&self, layer: &str, number: u8) -> MiniKey {
        self.cells(layer)[usize::from(number) - 1]
    }

    fn coloured(&self) -> usize {
        self.minis
            .minis()
            .values()
            .flat_map(|mini| &mini.keys)
            .filter(|cell| matches!(cell, MiniKey::Colour(_)))
            .count()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn assert_colour(cell: MiniKey, expected: u32) {
    let MiniKey::Colour(Rgb { red, green, blue }) = cell else {
        panic!("expected a colour, got {cell:?}");
    };
    let [r, g, b, _] = expected.to_be_bytes();
    let near = |a: u8, b: u8| a.abs_diff(b) <= 2;
    assert!(
        near(red, r) && near(green, g) && near(blue, b),
        "expected {expected:#010x}, got {red:02x}{green:02x}{blue:02x}"
    );
}

#[test]
fn every_model_gets_its_own_grid_with_a_picture_on_its_last_cell() {
    for (model, columns, rows) in [
        (&PLUS, 4, 2),
        (&PLUS_XL, 9, 4),
        (&CLASSIC, 5, 3),
        (&XL, 8, 4),
        (&MINI, 3, 2),
        (&NEO, 4, 2),
        (&VIRTUAL_CLASSIC, 5, 3),
    ] {
        let mut f = Fixture::new(model);
        let last = model.keys();
        let red = f.png("red", 72, 72, RED);
        f.assign("Base", last, &red);
        f.bind("Base", Trigger::KeyPress(1));

        let (changed, pending) = f.update();

        let mini = &f.minis.minis()["Base"];
        assert_eq!(
            (mini.columns, mini.rows, mini.keys.len()),
            (columns, rows, usize::from(columns) * usize::from(rows)),
            "{}",
            model.id
        );
        assert_eq!(f.cell("Base", 1), MiniKey::Filled, "{}", model.id);
        assert_colour(f.cell("Base", last), RED);
        let empty = mini.keys[1..mini.keys.len() - 1]
            .iter()
            .all(|cell| *cell == MiniKey::Empty);
        assert!(empty, "{}", model.id);
        assert_eq!(
            (changed, pending),
            (BTreeSet::from(["Base".to_owned()]), false),
            "{}",
            model.id
        );
    }
}

#[test]
fn a_cell_is_filled_by_a_press_a_hold_live_information_or_a_text() {
    let mut f = Fixture::new(&PLUS);
    f.bind("Base", Trigger::KeyPress(1));
    f.bind("Base", Trigger::KeyHold(2));
    f.layers
        .set_info("Base", &Trigger::KeyPress(3), Some(InfoSource::Clock))
        .unwrap();
    f.artwork
        .set_button_text_in_layer(
            "Base",
            ArtworkTarget::Keypad(4),
            ButtonText {
                text: "Mute".into(),
                ..ButtonText::default()
            },
        )
        .unwrap();
    f.layers
        .bind("Base", Trigger::KeyPress(5), Action::None)
        .unwrap();
    // Dials and the strip are not keys.
    f.bind("Base", Trigger::EncoderPress(1));
    f.bind("Base", Trigger::ZoneTap(1));

    f.update();

    use MiniKey::{Empty, Filled};
    assert_eq!(
        f.cells("Base"),
        [Filled, Filled, Filled, Filled, Empty, Empty, Empty, Empty]
    );
}

#[test]
fn what_is_not_on_a_cell_leaves_the_page_empty() {
    let mut neo = Fixture::new(&NEO);
    neo.bind("Base", Trigger::TouchButton(1));
    let mut classic = Fixture::new(&CLASSIC);
    let red = classic.png("red", 480, 272, RED);
    classic
        .artwork
        .assign_in_layer("Base", ArtworkTarget::TouchStripBackground, &red)
        .unwrap();

    for f in [&mut neo, &mut classic] {
        f.update();
        assert!(f.cells("Base").iter().all(|cell| *cell == MiniKey::Empty));
    }
}

#[test]
fn a_picture_gives_the_cell_the_colour_of_what_it_draws() {
    let mut f = Fixture::new(&PLUS);
    // Half transparent, half red: the transparent half has no say.
    let picture = Pixbuf::new(Colorspace::Rgb, true, 8, 64, 64).unwrap();
    picture.fill(0);
    picture.new_subpixbuf(0, 0, 32, 64).fill(RED);
    let half = f.save("half", &picture);
    f.assign("Base", 1, &half);
    f.bind("Base", Trigger::KeyPress(1));

    f.update();

    assert_colour(f.cell("Base", 1), RED);
}

#[test]
fn a_picture_without_a_visible_colour_reads_filled() {
    let mut f = Fixture::new(&PLUS);
    let clear = f.png("clear", 64, 64, 0xc81e_2800);
    let black = f.png("black", 64, 64, 0x1010_10ff);
    f.assign("Base", 1, &clear);
    f.assign("Base", 2, &black);

    let (_, pending) = f.update();

    assert_eq!(
        (f.cell("Base", 1), f.cell("Base", 2), pending),
        (MiniKey::Filled, MiniKey::Filled, false)
    );
}

#[test]
fn a_missing_or_broken_picture_reads_filled_and_is_not_waited_for() {
    let mut f = Fixture::new(&PLUS);
    let red = f.png("red", 64, 64, RED);
    let missing = f.assign("Base", 1, &red);
    let broken = f.assign("Base", 2, &red);
    fs::remove_file(missing).unwrap();
    fs::write(broken, b"not a picture").unwrap();

    let (_, pending) = f.update();

    assert_eq!(
        (f.cell("Base", 1), f.cell("Base", 2), pending),
        (MiniKey::Filled, MiniKey::Filled, false)
    );
}

#[test]
fn a_picture_too_large_to_sample_is_never_decoded() {
    let mut f = Fixture::new(&PLUS);
    let side = 2100;
    assert!(u64::from(2100_u32 * 2100) > PIXELS_PER_UPDATE);
    let wide = f.png("large", side, side, RED);
    f.assign("Base", 1, &wide);
    // A small picture in a large file: the padding follows the picture's end.
    let heavy = f.png("heavy", 64, 64, RED);
    let padding = vec![0; usize::try_from(MAX_PICTURE_BYTES).unwrap()];
    fs::OpenOptions::new()
        .append(true)
        .open(&heavy)
        .unwrap()
        .write_all(&padding)
        .unwrap();
    f.assign("Base", 2, &heavy);

    let (_, pending) = f.update();

    assert_eq!(
        (f.cell("Base", 1), f.cell("Base", 2), pending),
        (MiniKey::Filled, MiniKey::Filled, false)
    );
}

#[test]
fn one_update_looks_at_a_bounded_number_of_pictures_across_64_pages() {
    let mut f = Fixture::new(&PLUS);
    for page in 1..64 {
        f.layers.create(&format!("Page {page}")).unwrap();
    }
    let red = f.png("red", 72, 72, RED);
    for layer in f.layers.names() {
        for number in PLUS.key_numbers() {
            f.assign(&layer, number, &red);
        }
    }

    let (changed, mut pending) = f.update();

    // Every page is there at once; the colours follow.
    assert_eq!((changed.len(), f.coloured()), (64, PICTURES_PER_UPDATE));
    let mut updates = 1;
    let mut coloured = f.coloured();
    while pending {
        (_, pending) = f.update();
        updates += 1;
        assert!(f.coloured() - coloured <= PICTURES_PER_UPDATE);
        coloured = f.coloured();
        assert!(updates <= 512, "the colours never finish");
    }
    assert_eq!((coloured, updates), (512, 512 / PICTURES_PER_UPDATE));
}

#[test]
fn one_update_decodes_a_bounded_number_of_pixels() {
    let mut f = Fixture::new(&PLUS);
    // Two of these are over the budget of one update.
    let large = f.png("large", 1600, 1600, RED);
    assert!(u64::from(2 * 1600_u32 * 1600) > PIXELS_PER_UPDATE);
    for number in 1..=3 {
        f.assign("Base", number, &large);
    }

    let mut seen = Vec::new();
    loop {
        let (_, pending) = f.update();
        seen.push((f.coloured(), pending));
        if !pending || seen.len() > 8 {
            break;
        }
    }

    assert_eq!(seen, [(1, true), (2, true), (3, false)]);
}

#[test]
fn an_update_reports_only_the_pages_that_changed() {
    let mut f = Fixture::new(&PLUS);
    f.layers.create("Second").unwrap();
    f.layers.create("Third").unwrap();
    let all = ["Base", "Second", "Third"].map(str::to_owned);
    let second = BTreeSet::from(["Second".to_owned()]);

    assert_eq!(f.update(), (BTreeSet::from(all), false));
    assert_eq!(f.update(), (BTreeSet::new(), false));

    f.bind("Second", Trigger::KeyPress(1));
    assert_eq!(f.update(), (second.clone(), false));

    f.layers.remove("Second").unwrap();
    assert_eq!(f.update(), (second, false));
    assert_eq!(
        f.minis.minis().keys().collect::<Vec<_>>(),
        ["Base", "Third"]
    );
}

#[test]
fn a_changed_or_cleared_picture_changes_the_colour() {
    let mut f = Fixture::new(&PLUS);
    let red = f.png("red", 64, 64, RED);
    let blue = f.png("blue", 64, 64, BLUE);
    let page = BTreeSet::from(["Base".to_owned()]);
    f.assign("Base", 1, &red);
    f.update();
    assert_colour(f.cell("Base", 1), RED);

    f.assign("Base", 1, &blue);
    assert_eq!(f.update(), (page.clone(), false));
    assert_colour(f.cell("Base", 1), BLUE);

    f.artwork
        .clear_in_layer("Base", ArtworkTarget::Keypad(1))
        .unwrap();
    assert_eq!(f.update(), (page, false));
    assert_eq!(f.cell("Base", 1), MiniKey::Empty);
}

#[test]
fn a_colour_is_kept_by_asset_name_until_it_is_forgotten() {
    let mut f = Fixture::new(&PLUS);
    let red = f.png("red", 64, 64, RED);
    let asset = f.assign("Base", 1, &red);
    f.update();
    // The file is not read again while its name stands for the picture.
    fs::remove_file(asset).unwrap();
    assert_eq!(f.update(), (BTreeSet::new(), false));
    assert_colour(f.cell("Base", 1), RED);

    f.minis.forget_colours();
    f.update();

    assert_eq!(f.cell("Base", 1), MiniKey::Filled);
}

#[test]
fn after_an_import_forgetting_colours_shows_a_portable_pictures_new_one() {
    let mut f = Fixture::new(&PLUS);
    // A portable row names its file by itself, so an import can bring other bytes under the
    // same name. "42617365" is "Base".
    let folder = f.root.join("imagenes");
    fs::create_dir(&folder).unwrap();
    fs::write(
        f.root.join("artwork.conf"),
        "streamdeck-artwork-v3\n42617365\tkeypad-1\t./imagenes/icon.png\n",
    )
    .unwrap();
    let red = f.png("red", 64, 64, RED);
    let blue = f.png("blue", 64, 64, BLUE);
    fs::copy(&red, folder.join("icon.png")).unwrap();
    f.reopen_artwork();
    f.update();
    assert_colour(f.cell("Base", 1), RED);

    fs::copy(&blue, folder.join("icon.png")).unwrap();
    f.reopen_artwork();
    f.update();
    // The name is the same, so the kept colour is stale.
    assert_colour(f.cell("Base", 1), RED);

    f.minis.forget_colours();
    f.update();

    assert_colour(f.cell("Base", 1), BLUE);
}
