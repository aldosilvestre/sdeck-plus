//! Merged touch sections at run time and on the device
//! (odd/tasks/plugin-presets.md S4, S6, S12), through the public library API:
//! which binding a touch runs, what a merged section shows, where the page
//! indicators go, and the pictures sent for it.

use gtk::gdk_pixbuf::{Colorspace, Pixbuf};
use sdeck_plus::{
    binding_icons::{self, BindingIcon},
    device_model::{DeviceModel, PLUS, PLUS_XL},
    event_api::{
        test_support::{start_hub, SimBus, SimDevice},
        ArtworkCommand, ConnectionState, MonitorEvent,
    },
    image_output,
    info::{Glyph, InfoSource, InfoValue},
    info_render,
    layers::{Action, LayerStore, SectionSpan, Trigger},
    local_artwork::{ArtworkStore, ArtworkTarget},
    organization::Organization,
    protocol::Event,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    sync::mpsc::channel,
    time::{Duration, Instant},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "sdeck-merged-runtime-{}-{name}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    /// A `width`x`height` PNG painted by `color(x, y)`.
    fn picture(&self, name: &str, (width, height): (i32, i32), color: fn(i32) -> u32) -> PathBuf {
        let image = Pixbuf::new(Colorspace::Rgb, false, 8, width, height).unwrap();
        for x in 0..width {
            let [_, red, green, blue] = color(x * 4 / width).to_be_bytes();
            for y in 0..height {
                image.put_pixel(x as u32, y as u32, red, green, blue, 255);
            }
        }
        let path = self.0.join(name);
        image.savev(&path, "png", &[]).unwrap();
        path
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Red, green, blue and white quarters, left to right.
fn quarters(quarter: i32) -> u32 {
    [0xff0000, 0x00ff00, 0x0000ff, 0xffffff][quarter as usize]
}

/// Red on the left half, blue on the right half.
fn halves(quarter: i32) -> u32 {
    if quarter < 2 {
        0xff0000
    } else {
        0x0000ff
    }
}

/// Stores of `model` at `root` with initialized touch pages.
fn stores(root: &Path, model: &'static DeviceModel) -> (LayerStore, Organization, ArtworkStore) {
    let mut layers = LayerStore::open_at_model(root, model).unwrap();
    let organization = Organization::open_at(root, &layers).unwrap();
    let mut artwork =
        ArtworkStore::open_at_for_layer_model(root, Some(layers.active()), model).unwrap();
    layers
        .initialize_touchscreens(&organization, &mut artwork)
        .unwrap();
    (layers, organization, artwork)
}

fn emit(text: &str) -> Action {
    Action::Emit(text.into())
}

/// A touch at the middle of section `zone` of `model`.
fn middle_of(model: &DeviceModel, zone: u8) -> u16 {
    (model.zone_x(zone) + model.zone_px().0 / 2) as u16
}

fn pixel(image: &Pixbuf, x: i32, y: i32) -> [u8; 4] {
    let bytes = image.read_pixel_bytes();
    let offset = (y * image.rowstride() + x * image.n_channels()) as usize;
    let alpha = if image.has_alpha() {
        bytes[offset + 3]
    } else {
        255
    };
    [bytes[offset], bytes[offset + 1], bytes[offset + 2], alpha]
}

fn decode(jpeg: &[u8]) -> Pixbuf {
    Pixbuf::from_read(std::io::Cursor::new(jpeg.to_vec())).unwrap()
}

/// Whether a decoded device picture is about `rgb` at `(x, y)`.
fn near(image: &Pixbuf, (x, y): (i32, i32), rgb: u32) -> bool {
    let [_, red, green, blue] = rgb.to_be_bytes();
    let [r, g, b, _] = pixel(image, x, y);
    r.abs_diff(red) < 40 && g.abs_diff(green) < 40 && b.abs_diff(blue) < 40
}

// --- T2: input and live data -------------------------------------------------

#[test]
fn a_tap_or_press_anywhere_in_a_merge_runs_the_merged_sections_binding() {
    for model in [&PLUS, &PLUS_XL] {
        let fixture = Fixture::new("input");
        let (mut layers, ..) = stores(&fixture.0, model);
        layers
            .bind("Base", Trigger::ZoneTap(2), emit("merged tap"))
            .unwrap();
        layers
            .bind("Base", Trigger::ZonePress(2), emit("merged hold"))
            .unwrap();
        layers
            .bind("Base", Trigger::ZoneTap(1), emit("first"))
            .unwrap();
        layers
            .bind("Base", Trigger::TouchTap, emit("whole strip"))
            .unwrap();
        layers
            .bind("Base", Trigger::EncoderPress(3), emit("dial 3"))
            .unwrap();
        layers
            .bind("Base", Trigger::EncoderClockwise(4), emit("dial 4"))
            .unwrap();
        let tap = |x: u16| Event::TouchTap { x, y: 50 };
        let press = |x: u16| Event::TouchPress { x, y: 50 };
        // Before the merge each section runs its own binding.
        assert_eq!(
            layers.matching_binding(&tap(middle_of(model, 3))),
            Some((Trigger::TouchTap, emit("whole strip"))),
            "{}",
            model.id
        );
        layers.merge_sections("Base", 2, 4).unwrap();
        for zone in 2..=4 {
            for x in [
                model.zone_x(zone) as u16,
                middle_of(model, zone),
                (model.zone_x(zone) + model.zone_px().0 - 1) as u16,
            ] {
                assert_eq!(
                    layers.matching_binding(&tap(x)),
                    Some((Trigger::ZoneTap(2), emit("merged tap"))),
                    "{} tap at {x}",
                    model.id
                );
                assert_eq!(
                    layers.matching_binding(&press(x)),
                    Some((Trigger::ZonePress(2), emit("merged hold"))),
                    "{} press at {x}",
                    model.id
                );
            }
        }
        // Outside the merge nothing changes.
        assert_eq!(
            layers.matching_binding(&tap(middle_of(model, 1))),
            Some((Trigger::ZoneTap(1), emit("first")))
        );
        let after = middle_of(model, 5.min(model.zones()));
        if model.zones() > 4 {
            assert_eq!(
                layers.matching_binding(&tap(after)),
                Some((Trigger::TouchTap, emit("whole strip")))
            );
        }
        // The dials under the merge still turn and press.
        assert_eq!(
            layers.matching_binding(&Event::EncoderButton {
                index: 2,
                pressed: true
            }),
            Some((Trigger::EncoderPress(3), emit("dial 3")))
        );
        assert_eq!(
            layers.matching_binding(&Event::Rotation { index: 3, ticks: 1 }),
            Some((Trigger::EncoderClockwise(4), emit("dial 4")))
        );
        // Swipes keep changing touch pages.
        assert!(matches!(
            layers.matching_binding(&Event::TouchFlick {
                start_x: 600,
                start_y: 50,
                end_x: 100,
                end_y: 50
            }),
            Some((Trigger::TouchSwipe(_), _))
        ));
    }
}

#[test]
fn an_unbound_merge_falls_back_to_the_whole_strip_and_other_pages_are_untouched() {
    let fixture = Fixture::new("fallback");
    let (mut layers, ..) = stores(&fixture.0, &PLUS);
    layers
        .bind("Base", Trigger::TouchPress, emit("strip hold"))
        .unwrap();
    layers.merge_sections("Base", 3, 4).unwrap();
    assert_eq!(
        layers.matching_binding(&Event::TouchPress { x: 650, y: 10 }),
        Some((Trigger::TouchPress, emit("strip hold")))
    );
    // A second touch page without the merge keeps four sections.
    let page = layers.create_touchscreen_page("Base").unwrap();
    layers
        .bind(&page, Trigger::ZonePress(4), emit("four"))
        .unwrap();
    assert_eq!(
        layers.matching_binding(&Event::TouchPress { x: 650, y: 10 }),
        Some((Trigger::ZonePress(4), emit("four")))
    );
    assert_eq!(layers.merged_sections("Base"), &[] as &[SectionSpan]);
}

#[test]
fn a_merged_section_shows_only_its_own_live_information_not_the_dials_under_it() {
    let fixture = Fixture::new("info");
    let (mut layers, ..) = stores(&fixture.0, &PLUS);
    for dial in 1..=3 {
        layers
            .bind("Base", Trigger::EncoderPress(dial), emit("dial"))
            .unwrap();
        layers
            .set_info(
                "Base",
                &Trigger::EncoderPress(dial),
                Some(InfoSource::Clock),
            )
            .unwrap();
    }
    layers.merge_sections("Base", 2, 3).unwrap();
    // The dials keep their information, but the merge does not draw it.
    assert_eq!(
        layers.info_source("Base", &Trigger::EncoderPress(3)),
        Some(InfoSource::Clock)
    );
    assert_eq!(layers.zone_info_source("Base", 1), Some(InfoSource::Clock));
    assert_eq!(layers.zone_info_source("Base", 2), None);
    assert_eq!(layers.zone_info_source("Base", 3), None);
    assert_eq!(
        layers.section_triggers("Base", 2),
        vec![Trigger::ZoneTap(2), Trigger::ZonePress(2)]
    );
    assert_eq!(layers.section_triggers("Base", 3), Vec::<Trigger>::new());
    assert_eq!(
        layers.section_triggers("Base", 1),
        vec![
            Trigger::EncoderPress(1),
            Trigger::EncoderClockwise(1),
            Trigger::EncoderCounterClockwise(1),
            Trigger::ZoneTap(1),
            Trigger::ZonePress(1),
        ]
    );
    // Its own hold's information shows.
    layers
        .bind("Base", Trigger::ZonePress(2), emit("hold"))
        .unwrap();
    layers
        .set_info("Base", &Trigger::ZonePress(2), Some(InfoSource::Cpu))
        .unwrap();
    assert_eq!(layers.zone_info_source("Base", 2), Some(InfoSource::Cpu));
    assert_eq!(layers.zone_info_source("Base", 3), None);
    // Split, the dial shows again on its own section.
    layers.split_section("Base", 2).unwrap();
    assert_eq!(layers.zone_info_source("Base", 3), Some(InfoSource::Clock));
}

#[test]
fn page_indicators_move_to_the_edges_of_a_merge() {
    let fixture = Fixture::new("indicators");
    let (mut layers, ..) = stores(&fixture.0, &PLUS);
    // Three touch pages with the middle one shown: both directions exist.
    let first = layers.touchscreen_owner("Base").unwrap().to_owned();
    let middle = layers.create_touchscreen_page("Base").unwrap();
    layers.create_touchscreen_page("Base").unwrap();
    assert!(layers.select_touchscreen_page("Base", &middle));
    assert_eq!(layers.touchscreen_navigation("Base"), (true, true));
    let edges = |layers: &LayerStore| -> Vec<(bool, bool)> {
        (1..=4)
            .map(|zone| layers.section_indicators("Base", zone))
            .collect()
    };
    assert_eq!(
        edges(&layers),
        [(true, false), (false, false), (false, false), (false, true)]
    );
    layers.merge_sections("Base", 3, 4).unwrap();
    assert_eq!(
        layers.section_span("Base", 4),
        SectionSpan { first: 3, last: 4 }
    );
    assert_eq!(
        layers.section_span("Base", 1),
        SectionSpan { first: 1, last: 1 }
    );
    assert_eq!(
        edges(&layers),
        [(true, false), (false, false), (false, true), (false, false)]
    );
    layers.merge_sections("Base", 1, 2).unwrap();
    assert_eq!(
        edges(&layers),
        [(true, false), (false, false), (false, true), (false, false)]
    );
    layers.merge_sections("Base", 1, 4).unwrap();
    assert_eq!(
        edges(&layers),
        [(true, true), (false, false), (false, false), (false, false)]
    );
    // The first page has no previous one.
    assert!(layers.select_touchscreen_page("Base", &first));
    assert_eq!(
        edges(&layers),
        [
            (false, false),
            (false, false),
            (false, false),
            (false, true)
        ]
    );
}

// --- T3: pictures --------------------------------------------------------------

#[test]
fn span_sizes_cover_the_merged_sections() {
    assert_eq!(PLUS.span_px(2, 3), (400, 100));
    assert_eq!(PLUS.span_px(1, 4), (800, 100));
    assert_eq!(PLUS_XL.span_px(4, 6), (600, 100));
    assert_eq!(PLUS.span_px(3, 3), PLUS.zone_px());
    assert_eq!(PLUS.span_px(3, 5), (0, 0), "a section the model lacks");
    assert_eq!(PLUS.span_px(3, 2), (0, 0));
}

#[test]
fn a_merged_picture_is_drawn_at_the_merged_width_and_sent_as_section_crops() {
    let fixture = Fixture::new("crops");
    let art = fixture.picture("art.png", (400, 100), halves);
    let span = SectionSpan { first: 2, last: 3 };
    let images = image_output::prepare_span_jpegs_for(&PLUS, span, &art).unwrap();
    let targets: Vec<_> = images.iter().map(|(target, _)| *target).collect();
    assert_eq!(
        targets,
        [ArtworkTarget::EncoderZone(2), ArtworkTarget::EncoderZone(3)]
    );
    let left = decode(&images[0].1);
    let right = decode(&images[1].1);
    assert_eq!((left.width(), left.height()), (200, 100));
    assert_eq!((right.width(), right.height()), (200, 100));
    for x in [4, 100, 195] {
        assert!(near(&left, (x, 50), 0xff0000), "left crop is red at {x}");
        assert!(near(&right, (x, 50), 0x0000ff), "right crop is blue at {x}");
    }
    // Each crop goes to its own section window, never a wider one.
    for ((target, jpeg), x) in images.iter().zip([200u16, 400]) {
        let reports = image_output::encode_reports_for(&PLUS, *target, jpeg).unwrap();
        for report in reports {
            let header = &report.0;
            assert_eq!(header[..2], [2, 0x0c]);
            assert_eq!(u16::from_le_bytes([header[2], header[3]]), x);
            assert_eq!(u16::from_le_bytes([header[6], header[7]]), 200);
            assert_eq!(u16::from_le_bytes([header[8], header[9]]), 100);
        }
    }
    // Unmerged, the same picture is cropped to one section (half red, half blue).
    let single = decode(
        &image_output::prepare_jpeg_for(&PLUS, ArtworkTarget::EncoderZone(2), &art).unwrap(),
    );
    assert!(near(&single, (4, 50), 0xff0000) && near(&single, (195, 50), 0x0000ff));
    assert!(
        image_output::prepare_span_jpegs_for(&PLUS, SectionSpan { first: 4, last: 5 }, &art)
            .is_err()
    );
}

#[test]
fn a_merged_section_draws_over_its_span_of_the_strip_and_keeps_its_own_content() {
    let fixture = Fixture::new("strip");
    let strip = fixture.picture("strip.png", (800, 100), quarters);
    let span = SectionSpan { first: 3, last: 4 };
    let value = InfoValue::text(Glyph::None, "On air");
    let images = image_output::prepare_info_span_jpegs_for(
        &PLUS,
        span,
        &value,
        (None, Some(strip.as_path())),
        Duration::ZERO,
    )
    .unwrap();
    assert_eq!(images.len(), 2);
    assert!(
        near(&decode(&images[0].1), (2, 98), 0x0000ff),
        "section 3 shows its quarter"
    );
    assert!(
        near(&decode(&images[1].1), (197, 98), 0xffffff),
        "section 4 shows its quarter"
    );
    // The reading is drawn once across the merge: its text straddles the seam.
    let picture = info_render::compose_span_image_for(
        &PLUS,
        span,
        &value,
        None,
        (false, false),
        Duration::ZERO,
    )
    .unwrap();
    assert_eq!((picture.width(), picture.height()), (400, 100));
    let ink = |range: std::ops::Range<i32>| {
        range
            .flat_map(|x| (20..80).map(move |y| (x, y)))
            .filter(|&(x, y)| {
                let [r, g, b, a] = pixel(&picture, x, y);
                a > 200 && r > 200 && g > 200 && b > 200
            })
            .count()
    };
    assert!(
        ink(140..200) > 20 && ink(200..260) > 20,
        "the text is centered on the merge"
    );
    // Nothing is drawn behind the reading across the merge (it had a tile
    // spanning it): the strip shows everywhere the text is not.
    for (x, y) in [(390, 50), (10, 50), (200, 8), (200, 92)] {
        assert_eq!(pixel(&picture, x, y)[3], 0, "({x}, {y}) is clear");
    }

    let icon = image_output::prepare_icon_span_jpegs_for(
        &PLUS,
        span,
        BindingIcon::Timer,
        "Run",
        Some(strip.as_path()),
        (false, false),
    )
    .unwrap();
    assert_eq!(icon.len(), 2);
    let wide =
        binding_icons::compose_span_image_for(&PLUS, span, BindingIcon::Timer, "Run", false, false)
            .unwrap();
    assert_eq!((wide.width(), wide.height()), (400, 100));
    let clear = image_output::prepare_clear_span_jpegs_for(&PLUS, span).unwrap();
    assert!(clear
        .iter()
        .all(|(_, jpeg)| near(&decode(jpeg), (100, 50), 0x000000)));
}

#[test]
fn page_indicators_paint_at_the_outer_edges_of_a_merge() {
    let picture = |first, last| {
        image_output::compose_touchscreen_span_for(
            &PLUS,
            SectionSpan { first, last },
            None,
            None,
            (true, true),
            Duration::ZERO,
        )
        .unwrap()
    };
    let end = picture(3, 4);
    assert_eq!((end.width(), end.height()), (400, 100));
    assert_eq!(
        pixel(&end, 392, 50)[3],
        255,
        "next at the merge's right edge"
    );
    assert_eq!(pixel(&end, 192, 50)[3], 0, "not at the seam");
    assert_eq!(
        pixel(&end, 8, 50)[3],
        0,
        "no previous: the merge starts at 3"
    );
    let start = picture(1, 2);
    assert_eq!(
        pixel(&start, 8, 50)[3],
        255,
        "previous at the merge's left edge"
    );
    assert_eq!(pixel(&start, 392, 50)[3], 0);
    let whole = picture(1, 4);
    assert_eq!((whole.width(), whole.height()), (800, 100));
    assert_eq!(pixel(&whole, 8, 50)[3], 255);
    assert_eq!(pixel(&whole, 792, 50)[3], 255);
    // Sent as crops, the chevron arrives on the last section.
    let images = image_output::prepare_touchscreen_span_jpegs_for(
        &PLUS,
        SectionSpan { first: 3, last: 4 },
        (None, None),
        None,
        (true, true),
        Duration::ZERO,
    )
    .unwrap();
    assert!(near(&decode(&images[1].1), (192, 50), 0xffffff));
    assert!(near(&decode(&images[0].1), (192, 50), 0x000000));
    // A long title scrolls in the merged width.
    let title = InfoValue {
        detail: "Queen".into(),
        ..InfoValue::text(Glyph::Play, "Bohemian Rhapsody (Remastered 2011) and more")
    };
    let (_, single) = info_render::marquee_extent_for(&PLUS, &title, Some((false, false))).unwrap();
    let (_, merged) = info_render::marquee_extent_span_for(
        &PLUS,
        &title,
        SectionSpan { first: 1, last: 2 },
        (false, false),
    )
    .unwrap();
    assert_eq!(merged, single + 200.0);
}

/// A merged path with a one-section span is the plain section's picture,
/// byte for byte, so pages without merges look exactly as before.
#[test]
fn a_one_section_span_is_exactly_the_plain_section_picture() {
    let fixture = Fixture::new("same");
    let art = fixture.picture("art.png", (300, 120), quarters);
    let strip = fixture.picture("strip.png", (1200, 100), halves);
    let title = InfoValue {
        detail: "Queen".into(),
        ..InfoValue::text(Glyph::Play, "Bohemian Rhapsody (Remastered 2011)")
    };
    let gauge = InfoValue::gauge(Glyph::Speaker, 45, "45%".into());
    for model in [&PLUS, &PLUS_XL] {
        for zone in model.zone_numbers() {
            let span = SectionSpan {
                first: zone,
                last: zone,
            };
            let target = ArtworkTarget::EncoderZone(zone);
            let one = |bytes: Vec<u8>| vec![(target, bytes)];
            assert_eq!(
                image_output::prepare_span_jpegs_for(model, span, &art).unwrap(),
                one(image_output::prepare_jpeg_for(model, target, &art).unwrap())
            );
            assert_eq!(
                image_output::prepare_clear_span_jpegs_for(model, span).unwrap(),
                one(image_output::prepare_clear_jpeg_for(model, target).unwrap())
            );
            for images in [(None, None), (Some(art.as_path()), Some(strip.as_path()))] {
                for edges in [(false, false), (true, true)] {
                    for value in [None, Some(&title), Some(&gauge)] {
                        let elapsed = Duration::from_secs(3);
                        assert_eq!(
                            image_output::prepare_touchscreen_span_jpegs_for(
                                model, span, images, value, edges, elapsed
                            )
                            .unwrap(),
                            one(image_output::prepare_touchscreen_zone_jpeg_for(
                                model, zone, images, value, edges, elapsed
                            )
                            .unwrap())
                        );
                    }
                    assert_eq!(
                        image_output::prepare_icon_span_jpegs_for(
                            model,
                            span,
                            BindingIcon::Command,
                            "Run it",
                            images.1,
                            edges
                        )
                        .unwrap(),
                        one(image_output::prepare_icon_jpeg_over_for(
                            model,
                            target,
                            BindingIcon::Command,
                            "Run it",
                            None,
                            (None, images.1),
                            edges
                        )
                        .unwrap())
                    );
                }
                assert_eq!(
                    image_output::prepare_info_span_jpegs_for(
                        model,
                        span,
                        &gauge,
                        images,
                        Duration::ZERO
                    )
                    .unwrap(),
                    one(image_output::prepare_info_jpeg_for(
                        model,
                        target,
                        &gauge,
                        images,
                        Duration::ZERO
                    )
                    .unwrap())
                );
            }
            let span_image = info_render::compose_span_image_for(
                model,
                span,
                &title,
                Some(art.as_path()),
                (true, false),
                Duration::ZERO,
            )
            .unwrap();
            let zone_image = info_render::compose_zone_image_at(
                &title,
                Some(art.as_path()),
                true,
                false,
                Duration::ZERO,
            )
            .unwrap();
            assert_eq!(span_image.read_pixel_bytes(), zone_image.read_pixel_bytes());
            let icon = binding_icons::compose_span_image_for(
                model,
                span,
                BindingIcon::Timer,
                "Go",
                true,
                true,
            )
            .unwrap();
            let plain =
                binding_icons::compose_zone_image(BindingIcon::Timer, "Go", true, true).unwrap();
            assert_eq!(icon.read_pixel_bytes(), plain.read_pixel_bytes());
        }
    }
}

// --- T3: on a simulated device ----------------------------------------------

#[test]
fn the_hub_sends_a_merged_section_to_each_section_window() {
    let fixture = Fixture::new("hub");
    let art = fixture.picture("art.png", (600, 100), quarters);
    let device = SimDevice::new(&PLUS_XL);
    let bus = SimBus::default();
    bus.plug("sim-xl", &device);
    let (sender, events) = channel();
    let hub = start_hub(&bus, sender);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if let MonitorEvent::Connection(ConnectionState::Connected { .. }) = events
            .recv_timeout(left)
            .expect("the simulated device connects")
        {
            break;
        }
    }
    hub.send_artwork(
        &PLUS_XL,
        ArtworkCommand::Merged {
            last: 6,
            command: Box::new(ArtworkCommand::Assign {
                target: ArtworkTarget::EncoderZone(4),
                path: art.clone(),
            }),
        },
    )
    .unwrap();
    device.wait_until(|device| device.image_count() >= 3);
    let images = device.images();
    let windows: Vec<_> = images
        .iter()
        .map(|image| (image.command, image.window))
        .collect();
    assert_eq!(
        windows,
        [
            (0x0c, Some((600, 0, 200, 100))),
            (0x0c, Some((800, 0, 200, 100))),
            (0x0c, Some((1000, 0, 200, 100))),
        ]
    );
    // The picture continues across the three sections.
    assert!(near(&images[0].decode(), (100, 50), 0xff0000));
    assert!(near(&images[2].decode(), (100, 50), 0xffffff));
    // One result, for the merged section.
    let deadline = Instant::now() + Duration::from_secs(10);
    let result = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if let MonitorEvent::ArtworkResult { target, result, .. } =
            events.recv_timeout(left).expect("the artwork result")
        {
            break (target, result);
        }
    };
    assert_eq!(result, (ArtworkTarget::EncoderZone(4), Ok(())));
    // A section without a merge still sends one picture.
    hub.send_artwork(
        &PLUS_XL,
        ArtworkCommand::Assign {
            target: ArtworkTarget::EncoderZone(2),
            path: art,
        },
    )
    .unwrap();
    device.wait_until(|device| device.image_count() >= 4);
    assert_eq!(device.images()[3].window, Some((200, 0, 200, 100)));
    assert_eq!(device.image_count(), 4);
    drop(hub);
}
