use super::*;
use crate::desktop_actions::{DesktopAction, MediaCommand, ScrollDirection};
use crate::device_control::DeviceAction;
use crate::features::{FeatureAction, TouchscreenAction};
use crate::layers::SectionSpan;
use crate::obs::ObsAction;
use crate::organization::NavigationAction;
use std::path::PathBuf;
use std::time::Duration;

fn feature(action: FeatureAction) -> Action {
    Action::Feature(action)
}

fn desktop(action: DesktopAction) -> Action {
    feature(FeatureAction::Desktop(action))
}

#[test]
fn every_action_family_maps_to_a_named_icon() {
    let cases = [
        (Action::None, "none"),
        (Action::SwitchLayer("Studio".into()), "go-to-page"),
        (Action::Command("make".into()), "command"),
        (
            Action::Launch {
                executable: PathBuf::from("/usr/bin/firefox"),
                args: Vec::new(),
            },
            "application",
        ),
        (Action::KeyPress { key: "a".into() }, "shortcut"),
        (
            Action::Shortcut {
                modifiers: vec!["CTRL".into()],
                key: "c".into(),
            },
            "shortcut",
        ),
        (Action::Emit("lights".into()), "named-event"),
        (
            desktop(DesktopAction::PlayAudio {
                path: PathBuf::from("/tmp/a.wav"),
            }),
            "play-sound",
        ),
        (desktop(DesktopAction::StopAudio), "stop"),
        (
            desktop(DesktopAction::Media(MediaCommand::PlayPause)),
            "play-pause",
        ),
        (desktop(DesktopAction::Media(MediaCommand::Stop)), "stop"),
        (
            desktop(DesktopAction::Media(MediaCommand::Next)),
            "next-track",
        ),
        (
            desktop(DesktopAction::Media(MediaCommand::Previous)),
            "previous-track",
        ),
        (
            desktop(DesktopAction::Media(MediaCommand::VolumeUp)),
            "volume-up",
        ),
        (
            desktop(DesktopAction::Media(MediaCommand::VolumeDown)),
            "volume-down",
        ),
        (
            desktop(DesktopAction::volume(
                crate::desktop_actions::VolumeDirection::Up,
                10,
            )),
            "volume-up",
        ),
        (
            desktop(DesktopAction::volume(
                crate::desktop_actions::VolumeDirection::Down,
                10,
            )),
            "volume-down",
        ),
        (desktop(DesktopAction::Media(MediaCommand::Mute)), "mute"),
        (desktop(DesktopAction::CycleAudioOutput), "audio-output"),
        (
            desktop(DesktopAction::SetAudioOutput {
                name: "hdmi".into(),
            }),
            "audio-output",
        ),
        (
            desktop(DesktopAction::MouseScroll {
                direction: ScrollDirection::Down,
                ticks: 3,
            }),
            "scroll",
        ),
        (
            desktop(DesktopAction::Text {
                value: "hi".into(),
                enter: false,
            }),
            "text",
        ),
        (
            desktop(DesktopAction::Open {
                target: "/tmp".into(),
            }),
            "open-file",
        ),
        (
            desktop(DesktopAction::Website {
                url: "https://example.com".into(),
            }),
            "website",
        ),
        (
            desktop(DesktopAction::CloseApplication {
                executable: "firefox".into(),
            }),
            "close-application",
        ),
        (
            desktop(DesktopAction::ShortcutToggle {
                first: "a".into(),
                second: "b".into(),
            }),
            "toggle",
        ),
        (
            feature(FeatureAction::Navigation(NavigationAction::NextPage)),
            "next-page",
        ),
        (
            feature(FeatureAction::Navigation(NavigationAction::PreviousPage)),
            "previous-page",
        ),
        (
            feature(FeatureAction::Navigation(NavigationAction::GoToPage(2))),
            "go-to-page",
        ),
        (
            feature(FeatureAction::Navigation(NavigationAction::OpenFolder(
                "x".into(),
            ))),
            "folder",
        ),
        (
            feature(FeatureAction::Navigation(NavigationAction::ParentFolder)),
            "parent-folder",
        ),
        (
            feature(FeatureAction::Touchscreen(TouchscreenAction::NextPage)),
            "next-page",
        ),
        (
            feature(FeatureAction::Touchscreen(TouchscreenAction::PreviousPage)),
            "previous-page",
        ),
        (
            feature(FeatureAction::Device(DeviceAction::Brightness(50))),
            "brightness",
        ),
        (
            feature(FeatureAction::Device(DeviceAction::AdjustBrightness(-10))),
            "brightness",
        ),
        (
            feature(FeatureAction::Device(DeviceAction::Wake)),
            "brightness",
        ),
        (feature(FeatureAction::Device(DeviceAction::Sleep)), "sleep"),
        (feature(FeatureAction::Timer { seconds: 5 }), "timer"),
        (feature(FeatureAction::CancelTimer), "cancel-timer"),
        (
            feature(FeatureAction::Multi {
                steps: vec![crate::features::MultiStep::Action(Action::Command(
                    "make".into(),
                ))],
            }),
            "multi",
        ),
        (
            feature(FeatureAction::Obs(ObsAction::Scene("Cam".into()))),
            "obs-scene",
        ),
        (
            feature(FeatureAction::Obs(ObsAction::ToggleRecording)),
            "record",
        ),
        (
            feature(FeatureAction::Obs(ObsAction::StartRecording)),
            "record",
        ),
        (
            feature(FeatureAction::Obs(ObsAction::ResumeRecording)),
            "record",
        ),
        (
            feature(FeatureAction::Obs(ObsAction::StopRecording)),
            "stop",
        ),
        (
            feature(FeatureAction::Obs(ObsAction::PauseRecording)),
            "pause",
        ),
        (
            feature(FeatureAction::Obs(ObsAction::ToggleStreaming)),
            "stream",
        ),
        (
            feature(FeatureAction::Obs(ObsAction::StartStreaming)),
            "stream",
        ),
        (
            feature(FeatureAction::Obs(ObsAction::StopStreaming)),
            "stop",
        ),
        (
            feature(FeatureAction::Obs(ObsAction::ToggleMute("Mic".into()))),
            "microphone-mute",
        ),
        (
            feature(FeatureAction::Obs(ObsAction::SourceVisibility {
                scene: "a".into(),
                source: "b".into(),
                visible: true,
            })),
            "visibility",
        ),
    ];
    for (action, id) in cases {
        assert_eq!(BindingIcon::for_action(&action).id(), id, "{action:?}");
    }
}

#[test]
fn action_type_menu_rows_have_icons_and_unknown_rows_fall_back() {
    let rows = [
        "go-to-page",
        "command",
        "application",
        "shortcut",
        "named-event",
        "more",
        "play-sound",
        "none",
    ];
    for (index, id) in rows.iter().enumerate() {
        assert_eq!(BindingIcon::for_action_type(index as u32).id(), *id);
    }
    assert_eq!(BindingIcon::for_action_type(99), BindingIcon::Generic);
    assert_eq!(BindingIcon::Generic.id(), "generic");
}

#[test]
fn icon_ids_are_unique_and_every_icon_draws_visible_ink() {
    let mut seen = std::collections::BTreeSet::new();
    for icon in BindingIcon::ALL {
        assert!(seen.insert(icon.id()), "duplicate id {}", icon.id());
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 48, 48).unwrap();
        {
            let context = cairo::Context::new(&surface).unwrap();
            paint(&context, icon, (24.0, 24.0), 40.0, (1.0, 1.0, 1.0, 1.0)).unwrap();
        }
        let mut surface = surface;
        let data = surface.data().unwrap();
        let inked = data
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| u32::from_ne_bytes(**pixel) >> 24 > 0x80)
            .count();
        assert!(inked > 20, "{} draws almost nothing ({inked})", icon.id());
        // The line glyph it falls back to below 24 px draws too.
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 48, 48).unwrap();
        {
            let context = cairo::Context::new(&surface).unwrap();
            paint(&context, icon, (24.0, 24.0), 16.0, (1.0, 1.0, 1.0, 1.0)).unwrap();
        }
        let mut surface = surface;
        let line = surface
            .data()
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| u32::from_ne_bytes(**pixel) >> 24 > 0x80)
            .count();
        assert!(
            line > 8,
            "{} line glyph draws almost nothing ({line})",
            icon.id()
        );
    }
}

#[test]
fn only_actions_with_a_purpose_are_shown_on_hardware() {
    assert!(!BindingIcon::for_action(&Action::None).shown_on_controls());
    assert!(BindingIcon::for_action(&Action::Command("x".into())).shown_on_controls());
}

fn bright(image: &gtk::gdk_pixbuf::Pixbuf, rows: std::ops::Range<i32>) -> usize {
    let bytes = image.read_pixel_bytes();
    let stride = image.rowstride() as usize;
    let channels = image.n_channels() as usize;
    let mut count = 0;
    for y in rows {
        for x in 0..image.width() {
            let offset = y as usize * stride + x as usize * channels;
            let alpha = if image.has_alpha() {
                bytes[offset + 3]
            } else {
                255
            };
            // Lit in any accent color (icons) or white (captions).
            let lit = bytes[offset..offset + 3]
                .iter()
                .any(|channel| *channel > 180);
            if alpha > 200 && lit {
                count += 1;
            }
        }
    }
    count
}

#[test]
fn keys_without_text_show_the_icon_above_its_caption() {
    let image = compose_key_image(BindingIcon::Command, "Run make", None)
        .unwrap()
        .expect("an icon key");
    assert_eq!((image.width(), image.height()), (120, 120));
    assert!(
        bright(&image, 10..64) > 80,
        "icon in its chip, up in the key"
    );
    assert!(bright(&image, 72..112) > 20, "caption in the lower band");
    // Black around, like an empty key, with a margin under the caption.
    assert_eq!(bright(&image, 0..4), 0);
    assert_eq!(bright(&image, 112..120), 0);
}

#[test]
fn a_key_icon_over_artwork_keeps_the_artwork_around_the_icon() {
    let source =
        std::env::temp_dir().join(format!("key-icon-over-artwork-{}.png", std::process::id()));
    let artwork = Pixbuf::new(Colorspace::Rgb, false, 8, 2, 2).unwrap();
    artwork.fill(0x4488ffff);
    artwork.savev(&source, "png", &[]).unwrap();
    let image = compose_key_image_over_for(&PLUS, BindingIcon::Timer, "Timer", None, Some(&source));
    std::fs::remove_file(&source).unwrap();
    let image = image.unwrap().expect("an icon key");
    assert_eq!((image.width(), image.height()), (120, 120));
    assert_eq!(
        image.read_pixel_bytes()[..3],
        [0x44, 0x88, 0xff],
        "the artwork shows where nothing is drawn"
    );
    let bytes = image.read_pixel_bytes();
    let stride = image.rowstride() as usize;
    let amber = (14..64)
        .flat_map(|y| (0..120).map(move |x| y * stride + x * 3))
        .filter(|at| {
            bytes[*at] > 140 && bytes[at + 1] > 95 && bytes[*at] > bytes[at + 2].saturating_add(50)
        })
        .count();
    assert!(amber > 100, "the timer icon is drawn over it: {amber}");
}

#[test]
fn user_text_keeps_its_placement_and_the_icon_uses_the_free_band() {
    use crate::button_text::{ButtonText, VerticalAlignment};
    let text = ButtonText {
        text: "Play".into(),
        vertical_alignment: VerticalAlignment::Bottom,
        ..ButtonText::default()
    };
    let plain = crate::image_output::compose_button_image(None, &text).unwrap();
    let image = compose_key_image(BindingIcon::PlayPause, "Media PlayPause", Some(&text))
        .unwrap()
        .expect("room above bottom text");
    assert!(bright(&image, 10..60) > 80);
    // The user's text pixels are untouched.
    let rows = 84..120;
    let crop = |image: &gtk::gdk_pixbuf::Pixbuf| {
        let bytes = image.read_pixel_bytes();
        let stride = image.rowstride() as usize;
        rows.clone()
            .flat_map(|y| bytes[y * stride..y * stride + 360].to_vec())
            .collect::<Vec<u8>>()
    };
    assert_eq!(crop(&image), crop(&plain));
    let centered = ButtonText {
        text: "Play".into(),
        ..ButtonText::default()
    };
    assert!(
        compose_key_image(BindingIcon::PlayPause, "x", Some(&centered))
            .unwrap()
            .is_none(),
        "centered user text leaves no room, so the key stays as before"
    );
}

#[test]
fn touch_sections_lay_the_icon_beside_its_caption_on_a_strip_tile() {
    let image =
        compose_zone_image(BindingIcon::ObsScene, "OBS scene: Camera", false, false).unwrap();
    assert_eq!((image.width(), image.height()), (200, 100));
    assert!(image.has_alpha());
    let bytes = image.read_pixel_bytes();
    let stride = image.rowstride() as usize;
    let pixel = |x: usize, y: usize| &bytes[y * stride + x * 4..y * stride + x * 4 + 4];
    let bright_in = |columns: std::ops::Range<usize>| {
        (12..88)
            .flat_map(|y| columns.clone().map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let p = pixel(x, y);
                p[3] > 200 && p[..3].iter().any(|channel| *channel > 180)
            })
            .count()
    };
    assert!(
        bright_in(10..72) > 150,
        "a large icon in its chip on the left: {}",
        bright_in(10..72)
    );
    assert!(bright_in(82..194) > 60, "the caption to its right");
    // A translucent graphite tile, not transparent and not black, with
    // rounded transparent corners so the strip shows around it.
    let tile = pixel(80, 92);
    assert!(tile[3] > 8 && tile[3] < 60, "see-through tile: {tile:?}");
    assert!(tile[0] > 20, "graphite, not black: {tile:?}");
    assert_eq!(pixel(0, 0)[3], 0);
    assert_eq!(pixel(199, 99)[3], 0);
}

#[test]
fn edge_page_indicators_keep_their_room_beside_the_section_icon() {
    let bright_columns = |image: &gtk::gdk_pixbuf::Pixbuf, columns: std::ops::Range<usize>| {
        let bytes = image.read_pixel_bytes();
        let stride = image.rowstride() as usize;
        (30..70)
            .flat_map(|y| columns.clone().map(move |x| y * stride + x * 4))
            .filter(|&o| bytes[o + 3] > 200 && bytes[o..o + 3].iter().any(|c| *c > 180))
            .count()
    };
    let plain = compose_zone_image(BindingIcon::NextPage, "Next page", false, false).unwrap();
    let previous = compose_zone_image(BindingIcon::NextPage, "Next page", true, false).unwrap();
    let next = compose_zone_image(BindingIcon::Mute, "Media Mute Mute Mute", false, true).unwrap();
    assert!(bright_columns(&plain, 0..34) > 0 || bright_columns(&plain, 34..80) > 0);
    assert_eq!(
        bright_columns(&previous, 0..32),
        0,
        "left chevron area stays clear"
    );
    assert_eq!(
        bright_columns(&next, 168..200),
        0,
        "right chevron area stays clear"
    );
}

#[test]
fn target_markers_fill_exactly_their_control_on_a_mini_map() {
    use crate::local_artwork::ArtworkTarget;
    let filled = |target: ArtworkTarget, x: i32, y: i32| {
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 48, 48).unwrap();
        {
            let context = cairo::Context::new(&surface).unwrap();
            paint_target(&context, target, (24.0, 24.0), 48.0, (1.0, 1.0, 1.0, 1.0)).unwrap();
        }
        let stride = surface.stride() as usize;
        let data = surface.data().unwrap();
        let offset = y as usize * stride + x as usize * 4;
        u32::from_ne_bytes(data[offset..offset + 4].try_into().unwrap()) >> 24 > 0xc0
    };
    // Centers on the 48px map: key 1 top-left, key 8 bottom-right, zone 3, strip.
    assert!(filled(ArtworkTarget::Keypad(1), 6, 12));
    assert!(!filled(ArtworkTarget::Keypad(2), 6, 12));
    assert!(filled(ArtworkTarget::Keypad(8), 42, 20));
    assert!(filled(ArtworkTarget::EncoderZone(3), 30, 40));
    assert!(!filled(ArtworkTarget::EncoderZone(3), 18, 40));
    assert!(filled(ArtworkTarget::TouchStripBackground, 18, 40));
    assert_eq!(
        target_marker_id(ArtworkTarget::EncoderZone(3)),
        "target-zone-3"
    );
    assert_eq!(
        target_marker_id(ArtworkTarget::TouchStripBackground),
        "target-strip"
    );
    assert_eq!(target_marker_id(ArtworkTarget::Keypad(5)), "target-key-5");
}

#[test]
fn target_markers_draw_the_shape_of_the_xl_model() {
    use crate::device_model::PLUS_XL;
    use crate::local_artwork::ArtworkTarget;
    let filled = |target: ArtworkTarget, x: i32, y: i32| {
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 48, 48).unwrap();
        {
            let context = cairo::Context::new(&surface).unwrap();
            paint_target_for(
                &PLUS_XL,
                &context,
                target,
                (24.0, 24.0),
                48.0,
                (1.0, 1.0, 1.0, 1.0),
            )
            .unwrap();
        }
        let stride = surface.stride() as usize;
        let data = surface.data().unwrap();
        let offset = y as usize * stride + x as usize * 4;
        u32::from_ne_bytes(data[offset..offset + 4].try_into().unwrap()) >> 24 > 0xc0
    };
    // The 9x4 grid keeps the + map's width: key 1 top-left, key 36 bottom-right.
    assert!(filled(ArtworkTarget::Keypad(1), 3, 6));
    assert!(filled(ArtworkTarget::Keypad(36), 45, 24));
    assert!(!filled(ArtworkTarget::Keypad(35), 45, 24));
    assert!(!filled(ArtworkTarget::Keypad(27), 45, 24));
    // Six sections: the last one sits at the right edge, the strip fills all.
    assert!(filled(ArtworkTarget::EncoderZone(6), 43, 38));
    assert!(!filled(ArtworkTarget::EncoderZone(5), 43, 38));
    assert!(filled(ArtworkTarget::TouchStripBackground, 43, 38));
    assert!(filled(ArtworkTarget::TouchStripBackground, 6, 38));
}

#[test]
fn target_markers_draw_a_merged_section_as_one_cell() {
    use crate::local_artwork::ArtworkTarget;
    let merged = [SectionSpan { first: 2, last: 3 }];
    let filled = |spans: &[SectionSpan], target: ArtworkTarget, x: i32, y: i32| {
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 48, 48).unwrap();
        {
            let context = cairo::Context::new(&surface).unwrap();
            paint_target_merged(
                &PLUS,
                spans,
                &context,
                target,
                (24.0, 24.0),
                48.0,
                (1.0, 1.0, 1.0, 1.0),
            )
            .unwrap();
        }
        let stride = surface.stride() as usize;
        let data = surface.data().unwrap();
        let offset = y as usize * stride + x as usize * 4;
        u32::from_ne_bytes(data[offset..offset + 4].try_into().unwrap()) >> 24 > 0xc0
    };
    // Sections 2 and 3 are one cell: the gap between them (x 23) is part of
    // it, filled whole when the merge is the target.
    for x in [18, 23, 30] {
        assert!(filled(&merged, ArtworkTarget::EncoderZone(2), x, 40), "{x}");
    }
    assert!(!filled(&merged, ArtworkTarget::EncoderZone(2), 6, 40));
    assert!(!filled(&merged, ArtworkTarget::EncoderZone(2), 42, 40));
    assert!(filled(&merged, ArtworkTarget::EncoderZone(4), 42, 40));
    assert!(!filled(&merged, ArtworkTarget::EncoderZone(4), 23, 40));
    // Unmerged sections keep their gap, and their own cells.
    assert!(!filled(&[], ArtworkTarget::EncoderZone(2), 23, 40));
    assert!(filled(&[], ArtworkTarget::EncoderZone(2), 18, 40));
    assert!(!filled(&[], ArtworkTarget::EncoderZone(2), 30, 40));
    // A section a merge takes in points at the merge.
    assert!(filled(&merged, ArtworkTarget::EncoderZone(3), 23, 40));
    // Without merges it is the map it always was, pixel for pixel.
    for target in [
        ArtworkTarget::Keypad(1),
        ArtworkTarget::EncoderZone(3),
        ArtworkTarget::TouchStripBackground,
    ] {
        let mut plain = cairo::ImageSurface::create(cairo::Format::ARgb32, 48, 48).unwrap();
        let mut none = cairo::ImageSurface::create(cairo::Format::ARgb32, 48, 48).unwrap();
        {
            let context = cairo::Context::new(&plain).unwrap();
            paint_target_for(
                &PLUS,
                &context,
                target,
                (24.0, 24.0),
                48.0,
                (1.0, 1.0, 1.0, 1.0),
            )
            .unwrap();
            let context = cairo::Context::new(&none).unwrap();
            paint_target_merged(
                &PLUS,
                &[],
                &context,
                target,
                (24.0, 24.0),
                48.0,
                (1.0, 1.0, 1.0, 1.0),
            )
            .unwrap();
        }
        assert_eq!(
            plain.data().unwrap().to_vec(),
            none.data().unwrap().to_vec(),
            "{target:?}"
        );
    }
}

#[test]
fn live_information_glyphs_come_from_the_binding_vocabulary() {
    use crate::info::Glyph;
    // Shared meanings reuse the binding icon; the rest are new vocabulary icons.
    for (glyph, icon) in [
        (Glyph::None, None),
        (Glyph::Sun, Some(BindingIcon::Brightness)),
        (Glyph::SpeakerMuted, Some(BindingIcon::Mute)),
        (Glyph::Headphones, Some(BindingIcon::AudioOutput)),
        (Glyph::Record, Some(BindingIcon::Record)),
        (Glyph::Live, Some(BindingIcon::Stream)),
        (Glyph::ObsIdle, Some(BindingIcon::ObsScene)),
        (Glyph::Speaker, Some(BindingIcon::Volume)),
        (Glyph::Microphone, Some(BindingIcon::AudioInput)),
        (Glyph::MicrophoneMuted, Some(BindingIcon::MicrophoneMute)),
        (Glyph::Cloud, Some(BindingIcon::Cloud)),
        (Glyph::PartlyCloudy, Some(BindingIcon::PartlyCloudy)),
        (Glyph::Rain, Some(BindingIcon::Rain)),
        (Glyph::Snow, Some(BindingIcon::Snow)),
        (Glyph::Storm, Some(BindingIcon::Storm)),
        (Glyph::Fog, Some(BindingIcon::Fog)),
        (Glyph::Chip, Some(BindingIcon::Cpu)),
        (Glyph::Memory, Some(BindingIcon::Memory)),
        (Glyph::Thermometer, Some(BindingIcon::Temperature)),
        (Glyph::Play, Some(BindingIcon::Play)),
        (Glyph::Pause, Some(BindingIcon::Pause)),
        (Glyph::MediaIdle, Some(BindingIcon::MediaIdle)),
    ] {
        assert_eq!(BindingIcon::for_glyph(glyph), icon, "{glyph:?}");
        if let Some(icon) = icon {
            assert!(BindingIcon::ALL.contains(&icon), "{icon:?} is in ALL");
        }
    }
}

#[test]
fn long_captions_wrap_between_words_and_ellipsize_instead_of_breaking_words() {
    let input = "Website https://example.com/a/very/long/path and more words beyond";
    let words: Vec<&str> = input.split_whitespace().collect();
    for (size, width, lines) in [(14.0, 112, 2), (17.0, 100, 2), (17.0, 60, 1)] {
        let shown = caption_lines(input, size, width, lines);
        assert!(!shown.is_empty() && shown.len() <= lines);
        // Every line holds whole words, in order; nothing is cut mid-word.
        let joined: Vec<&str> = shown.iter().flat_map(|line| line.split(' ')).collect();
        assert_eq!(joined, words[..joined.len()], "{shown:?}");
        let layout = caption_layout(input, size, width, lines as i32);
        assert_eq!(
            layout.line_count() as usize,
            shown.len(),
            "no extra wrapping"
        );
        assert!(
            layout.pixel_size().0 <= width,
            "too wide lines are ellipsized"
        );
    }
    // Words that fit stay whole on the first line.
    assert_eq!(caption_lines("Media Next", 14.0, 112, 2), ["Media Next"]);
    assert_eq!(
        caption_lines("OBS scene: Camera", 17.0, 100, 2),
        ["OBS scene:", "Camera"]
    );
}

fn tile_alpha(alpha: f64, x: usize, y: usize) -> u8 {
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 200, 100).unwrap();
    {
        let context = cairo::Context::new(&surface).unwrap();
        draw_zone_tile(&context, alpha, (200, 100)).unwrap();
    }
    let stride = surface.stride() as usize;
    let data = surface.data().unwrap();
    let offset = y * stride + x * 4;
    (u32::from_ne_bytes(data[offset..offset + 4].try_into().unwrap()) >> 24) as u8
}

#[test]
fn section_tiles_are_clearly_see_through() {
    // About 0.15 over the plain strip and 0.10 over section artwork, fading
    // softly downwards; never zero, so the section still reads as a tile.
    for (alpha, most) in [(ZONE_TILE_ALPHA, 46), (ZONE_TILE_ARTWORK_ALPHA, 31)] {
        for y in [12, 50, 88] {
            let shown = tile_alpha(alpha, 100, y);
            assert!(shown > 5 && shown <= most, "{alpha} at y={y}: {shown}");
        }
        assert!(
            tile_alpha(alpha, 100, 88) < tile_alpha(alpha, 100, 12),
            "the fill fades towards the bottom"
        );
    }
    const { assert!(ZONE_TILE_ARTWORK_ALPHA < ZONE_TILE_ALPHA) };
    // The fine light edge stays subtle.
    assert!(tile_alpha(ZONE_TILE_ALPHA, 100, 4) < 50);
}

fn alphas(icon: BindingIcon) -> Vec<u8> {
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 48, 48).unwrap();
    {
        let context = cairo::Context::new(&surface).unwrap();
        paint_line(&context, icon, (24.0, 24.0), 48.0, (1.0, 1.0, 1.0, 1.0)).unwrap();
    }
    let data = surface.data().unwrap();
    data.as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| (u32::from_ne_bytes(*pixel) >> 24) as u8)
        .collect()
}

#[test]
fn every_line_glyph_is_a_duotone_of_a_soft_fill_under_a_crisp_stroke() {
    // The soft layer is SOFT_ALPHA of the ink (89/255 for a white ink).
    let soft = (SOFT_ALPHA * 255.0).round() as u8;
    for icon in BindingIcon::ALL {
        let alphas = alphas(icon);
        let soft_layer = alphas.iter().filter(|a| a.abs_diff(soft) <= 2).count();
        let primary = alphas.iter().filter(|a| **a > 230).count();
        assert!(soft_layer > 40, "{}: soft layer {soft_layer}", icon.id());
        assert!(primary > 40, "{}: primary layer {primary}", icon.id());
    }
}

#[test]
fn line_glyphs_sit_on_a_soft_drop_shadow_not_a_hard_outline() {
    // (From 24 px up a picture is a realistic object with its own shadow.)
    let draw = |shadowed: bool| {
        let mut surface = cairo::ImageSurface::create(cairo::Format::Rgb24, 64, 64).unwrap();
        {
            let context = cairo::Context::new(&surface).unwrap();
            context.set_source_rgb(1.0, 1.0, 1.0);
            context.paint().unwrap();
            let white = (1.0, 1.0, 1.0, 1.0);
            if shadowed {
                paint_outlined(&context, BindingIcon::Record, (32.0, 32.0), 23.0, white)
            } else {
                paint(&context, BindingIcon::Record, (32.0, 32.0), 23.0, white)
            }
            .unwrap();
        }
        let data = surface.data().unwrap();
        data.as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| (u32::from_ne_bytes(*pixel) & 0xff) as u8)
            .collect::<Vec<u8>>()
    };
    // Over plain white the glyph itself is invisible; what darkens is shadow.
    let (shadowed, plain) = (draw(true), draw(false));
    assert!(plain.iter().all(|value| *value == 255));
    let dark = shadowed.iter().filter(|value| **value < 60).count();
    let soft = shadowed
        .iter()
        .filter(|value| (90..235).contains(*value))
        .count();
    assert!(soft > 150, "a visible halo: {soft}");
    assert!(soft > dark * 2, "fades softly ({soft} soft, {dark} dark)");
    // It drops slightly downwards.
    let darkness = |rows: std::ops::Range<usize>| -> u32 {
        rows.flat_map(|y| (0..64).map(move |x| y * 64 + x))
            .map(|offset| u32::from(255 - shadowed[offset]))
            .sum()
    };
    assert!(darkness(32..64) > darkness(0..32));
}

#[test]
fn hardware_accents_follow_the_icon_family() {
    use IconCategory as C;
    for (icon, category) in [
        (BindingIcon::PlayPause, C::Media),
        (BindingIcon::NextTrack, C::Media),
        (BindingIcon::PlaySound, C::Media),
        (BindingIcon::Play, C::Media),
        (BindingIcon::MediaIdle, C::Media),
        (BindingIcon::VolumeUp, C::Audio),
        (BindingIcon::Mute, C::Audio),
        (BindingIcon::AudioOutput, C::Audio),
        (BindingIcon::Record, C::Obs),
        (BindingIcon::Stream, C::Obs),
        (BindingIcon::ObsScene, C::Obs),
        (BindingIcon::NextPage, C::Navigation),
        (BindingIcon::Folder, C::Navigation),
        (BindingIcon::GoToPage, C::Navigation),
        (BindingIcon::Command, C::System),
        (BindingIcon::Application, C::System),
        (BindingIcon::Brightness, C::System),
        (BindingIcon::Website, C::Web),
        (BindingIcon::Rain, C::Weather),
        (BindingIcon::Cpu, C::Monitor),
    ] {
        assert_eq!(icon.category(), category, "{}", icon.id());
        assert_eq!(icon.accent(), category.accent());
    }
    // Navigation stays neutral white; the families are told apart by hue.
    let (r, g, b, _) = C::Navigation.accent();
    assert!(r > 0.9 && g > 0.9 && b > 0.9);
    let accents: Vec<_> = [C::Media, C::Audio, C::Obs, C::System, C::Web]
        .iter()
        .map(|c| c.accent())
        .collect();
    for (index, a) in accents.iter().enumerate() {
        for b in &accents[index + 1..] {
            let distance = (a.0 - b.0).abs() + (a.1 - b.1).abs() + (a.2 - b.2).abs();
            assert!(distance > 0.25, "{a:?} vs {b:?}");
        }
    }
    // Keys carry the accent: a red record icon, a white page icon.
    let reddish = |icon: BindingIcon| {
        let image = compose_key_image(icon, "", None).unwrap().unwrap();
        let bytes = image.read_pixel_bytes();
        bytes
            .chunks(3)
            .filter(|p| p[0] > 200 && u16::from(p[1]) + 70 < u16::from(p[0]))
            .count()
    };
    assert!(reddish(BindingIcon::Record) > 100);
    assert_eq!(reddish(BindingIcon::NextPage), 0);
}

/// Opt-in visual review: `STREAMDECK_ICON_SHEET=/path/sheet.png` writes every
/// icon as a dark key, a colored key, a key over light artwork and a section
/// over strip artwork at device size, then key and section at preview size
/// and the themed menu icon on dark and light rows. Unset, nothing is written.
#[test]
fn icon_contact_sheet_when_explicitly_requested() {
    let Some(path) = std::env::var_os("STREAMDECK_ICON_SHEET") else {
        return;
    };
    const GROUP: f64 = 860.0;
    const ROW: f64 = 128.0;
    let per_row = 2;
    let rows = BindingIcon::ALL.len().div_ceil(per_row);
    let (width, height) = (
        GROUP as i32 * per_row as i32,
        (rows as f64 * ROW) as i32 + 8,
    );
    let sheet = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height).unwrap();
    let cairo = cairo::Context::new(&sheet).unwrap();
    cairo.set_source_rgb(0.08, 0.10, 0.12);
    cairo.paint().unwrap();
    let place = |image: &gtk::gdk_pixbuf::Pixbuf, x: f64, y: f64, scale: f64| {
        let surface = pixbuf_surface(image);
        cairo.save().unwrap();
        cairo.translate(x, y);
        cairo.scale(scale, scale);
        cairo.set_source_surface(&surface, 0.0, 0.0).unwrap();
        cairo.source().set_filter(cairo::Filter::Good);
        cairo.paint().unwrap();
        cairo.restore().unwrap();
    };
    let backdrop = |x: f64, y: f64, w: f64, h: f64, stops: &[(f64, f64, f64)]| {
        let fill = cairo::LinearGradient::new(x, y, x + w, y + h);
        for (index, (r, g, b)) in stops.iter().enumerate() {
            fill.add_color_stop_rgb(index as f64 / (stops.len() - 1) as f64, *r, *g, *b);
        }
        cairo.rectangle(x, y, w, h);
        cairo.set_source(&fill).unwrap();
        cairo.fill().unwrap();
    };
    let colored = [(0.20, 0.25, 0.62), (0.42, 0.17, 0.56)];
    let light = [(0.99, 0.93, 0.75), (0.80, 0.90, 0.98), (1.0, 1.0, 1.0)];
    let strip = [(0.95, 0.55, 0.25), (0.80, 0.30, 0.55), (0.20, 0.65, 0.70)];
    for (index, icon) in BindingIcon::ALL.into_iter().enumerate() {
        let x = (index % per_row) as f64 * GROUP + 8.0;
        let y = (index / per_row) as f64 * ROW + 8.0;
        let caption = icon.id().replace('-', " ");
        let key = compose_key_image(icon, &caption, None).unwrap().unwrap();
        place(&key, x, y, 1.0);
        for (column, stops) in [(1.0, &colored[..]), (2.0, &light[..])] {
            let left = x + column * 124.0;
            backdrop(left, y, 120.0, 120.0, stops);
            // The clip keeps the shadow's groups key-sized.
            cairo.save().unwrap();
            cairo.rectangle(left, y, 120.0, 120.0);
            cairo.clip();
            cairo.translate(left, y);
            draw_key_picture(&cairo, icon, KEY_CHIP_UPPER, Some(&caption)).unwrap();
            cairo.restore().unwrap();
        }
        let zone = compose_zone_image(icon, &caption, false, index % 3 == 0).unwrap();
        backdrop(x + 372.0, y + 10.0, 200.0, 100.0, &strip);
        place(&zone, x + 372.0, y + 10.0, 1.0);
        // A native 72 px key of the smaller models, then the section at half size.
        let small = compose_key_image_for(&crate::device_model::CLASSIC, icon, &caption, None)
            .unwrap()
            .unwrap();
        place(&small, x + 576.0, y + 24.0, 1.0);
        cairo.rectangle(x + 652.0, y + 35.0, 100.0, 50.0);
        cairo.set_source_rgb(0.0, 0.0, 0.0);
        cairo.fill().unwrap();
        place(&zone, x + 652.0, y + 35.0, 0.5);
        for (row, background, ink) in [
            (0.0, (0.13, 0.15, 0.18), (0.95, 0.96, 0.97, 1.0)),
            (1.0, (0.96, 0.97, 0.98), (0.13, 0.15, 0.18, 1.0)),
        ] {
            let top = y + 22.0 + row * 40.0;
            cairo.rectangle(x + 760.0, top, 88.0, 36.0);
            cairo.set_source_rgb(background.0, background.1, background.2);
            cairo.fill().unwrap();
            paint(&cairo, icon, (x + 778.0, top + 18.0), 16.0, ink).unwrap();
            paint(&cairo, icon, (x + 818.0, top + 18.0), 20.0, ink).unwrap();
        }
    }
    drop(cairo);
    let path = std::path::PathBuf::from(path);
    surface_pixbuf(sheet).savev(&path, "png", &[]).unwrap();
    // Readable crops of eight rows each, next to the sheet.
    let image = gtk::gdk_pixbuf::Pixbuf::from_file(&path).unwrap();
    for (part, first) in (0..rows).step_by(8).enumerate() {
        let top = (first as f64 * ROW) as i32;
        let tall = ((8.0 * ROW) as i32 + 8).min(height - top);
        let crop = image.new_subpixbuf(0, top, width, tall);
        let name = format!("{}-part{}.png", path.with_extension("").display(), part + 1);
        crop.savev(name, "png", &[]).unwrap();
    }
    // The chips at twice their size, redrawn as vectors, ten to a row.
    const CELL: f64 = 124.0;
    let zoom_rows = BindingIcon::ALL.len().div_ceil(10);
    let zoom = cairo::ImageSurface::create(
        cairo::Format::ARgb32,
        (CELL * 10.0) as i32,
        (CELL * zoom_rows as f64) as i32,
    )
    .unwrap();
    {
        let cairo = cairo::Context::new(&zoom).unwrap();
        cairo.set_source_rgb(0.0, 0.0, 0.0);
        cairo.paint().unwrap();
        for (index, icon) in BindingIcon::ALL.into_iter().enumerate() {
            let (column, row) = ((index % 10) as f64, (index / 10) as f64);
            cairo.save().unwrap();
            cairo.rectangle(column * CELL, row * CELL, CELL, CELL);
            cairo.clip();
            cairo.translate(column * CELL + CELL / 2.0, row * CELL + CELL / 2.0);
            cairo.scale(2.0, 2.0);
            let chip = KEY_CHIP_UPPER;
            cairo.translate(-chip.centre().0, -chip.centre().1);
            draw_key_picture(&cairo, icon, chip, None).unwrap();
            cairo.restore().unwrap();
        }
    }
    let name = format!("{}-zoom.png", path.with_extension("").display());
    surface_pixbuf(zoom).savev(name, "png", &[]).unwrap();
}

fn pixbuf_surface(image: &gtk::gdk_pixbuf::Pixbuf) -> cairo::ImageSurface {
    let (width, height) = (image.width(), image.height());
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height).unwrap();
    let stride = surface.stride() as usize;
    let bytes = image.read_pixel_bytes();
    let (source, channels) = (image.rowstride() as usize, image.n_channels() as usize);
    {
        let mut data = surface.data().unwrap();
        for y in 0..height as usize {
            for x in 0..width as usize {
                let p = &bytes[y * source + x * channels..];
                let alpha = if channels == 4 { u32::from(p[3]) } else { 255 };
                let pre = |c: u8| u32::from(c) * alpha / 255;
                let pixel = alpha << 24 | pre(p[0]) << 16 | pre(p[1]) << 8 | pre(p[2]);
                data[y * stride + x * 4..y * stride + x * 4 + 4]
                    .copy_from_slice(&pixel.to_ne_bytes());
            }
        }
    }
    surface
}

fn surface_pixbuf(mut surface: cairo::ImageSurface) -> gtk::gdk_pixbuf::Pixbuf {
    let (width, height) = (surface.width(), surface.height());
    let stride = surface.stride() as usize;
    let data = surface.data().unwrap();
    let mut rgb = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height as usize {
        for x in 0..width as usize {
            let offset = y * stride + x * 4;
            let pixel = u32::from_ne_bytes(data[offset..offset + 4].try_into().unwrap());
            rgb.extend_from_slice(&pixel.to_be_bytes()[1..]);
        }
    }
    gtk::gdk_pixbuf::Pixbuf::from_bytes(
        &gtk::glib::Bytes::from_owned(rgb),
        gtk::gdk_pixbuf::Colorspace::Rgb,
        false,
        8,
        width,
        height,
        width * 3,
    )
}

#[test]
fn the_missing_file_icon_is_a_red_cross_of_its_own() {
    let icon = BindingIcon::MissingFile;
    assert_eq!(icon.id(), "missing-file");
    assert!(icon.shown_on_controls());
    assert!(BindingIcon::ALL.contains(&icon));
    let (red, green, blue, alpha) = icon.accent();
    assert!(
        red > 0.85 && green < 0.45 && blue < 0.45 && alpha > 0.99,
        "red, unlike every other family: {:?}",
        icon.accent()
    );
    for other in BindingIcon::ALL.into_iter().filter(|other| *other != icon) {
        assert_ne!(other.accent(), icon.accent(), "{}", other.id());
    }
}

fn red_pixels(image: &gtk::gdk_pixbuf::Pixbuf) -> usize {
    let bytes = image.read_pixel_bytes();
    let (stride, channels) = (image.rowstride() as usize, image.n_channels() as usize);
    let mut count = 0;
    for y in 0..image.height() as usize {
        for x in 0..image.width() as usize {
            let pixel = &bytes[y * stride + x * channels..];
            if pixel[0] > 170 && pixel[1] < 110 && pixel[2] < 110 {
                count += 1;
            }
        }
    }
    count
}

#[test]
fn a_missing_file_key_keeps_its_red_cross_whatever_the_text_placement() {
    use crate::button_text::{TextOrientation, VerticalAlignment};
    let plain = compose_key_image(BindingIcon::MissingFile, "Missing file", None)
        .unwrap()
        .expect("the cross without text");
    assert!(red_pixels(&plain) > 300, "{}", red_pixels(&plain));
    let centered = ButtonText {
        text: "Fart".into(),
        ..ButtonText::default()
    };
    let vertical = ButtonText {
        text: "Fart".into(),
        orientation: TextOrientation::Vertical,
        ..ButtonText::default()
    };
    let top = ButtonText {
        text: "Fart".into(),
        vertical_alignment: VerticalAlignment::Top,
        ..ButtonText::default()
    };
    for text in [&centered, &vertical, &top] {
        let image = compose_key_image(BindingIcon::MissingFile, "Missing file", Some(text))
            .unwrap()
            .unwrap_or_else(|| panic!("the cross stays behind text {text:?}"));
        assert!(red_pixels(&image) > 300, "{text:?}: {}", red_pixels(&image));
        let text_only = crate::image_output::compose_button_image(None, text).unwrap();
        assert_ne!(
            image.read_pixel_bytes().as_ref(),
            text_only.read_pixel_bytes().as_ref(),
            "{text:?} is not just the text picture"
        );
    }
}

/// The whole-canvas shadow `with_soft_shadow` drew before it clipped its
/// stamps to the ink, kept to prove the clipped one is pixel-identical.
fn unclipped_soft_shadow(
    cairo: &cairo::Context,
    unit: f64,
    draw: impl FnOnce(&cairo::Context) -> Result<(), cairo::Error>,
) -> Result<(), cairo::Error> {
    cairo.push_group();
    let drawn = draw(cairo);
    let picture = cairo.pop_group()?;
    drawn?;
    let unit = unit.max(0.75);
    for (reach, alpha) in SHADOW_RINGS {
        for index in 0..12 {
            let angle = f64::from(index) * TAU / 12.0;
            cairo.save()?;
            cairo.translate(
                angle.cos() * reach * unit,
                (angle.sin() * reach + 0.6) * unit,
            );
            cairo.set_source_rgba(0.0, 0.0, 0.0, alpha);
            let stamped = cairo.mask(&picture);
            cairo.restore()?;
            stamped?;
        }
    }
    cairo.set_source(&picture)?;
    cairo.paint()
}

#[test]
fn clipped_soft_shadow_matches_the_whole_canvas_shadow() {
    type Shadow = fn(
        &cairo::Context,
        f64,
        Box<dyn FnOnce(&cairo::Context) -> Result<(), cairo::Error>>,
    ) -> Result<(), cairo::Error>;
    let render = |shadow: Shadow, setup: u8| {
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 200, 100).unwrap();
        {
            let context = cairo::Context::new(&surface).unwrap();
            context.set_source_rgba(0.2, 0.4, 0.6, 0.5);
            context.paint().unwrap();
            match setup {
                // A clip already in place offsets the group surface.
                1 => {
                    context.rectangle(30.5, 10.0, 120.0, 70.0);
                    context.clip();
                }
                // A transformed context takes the whole-canvas fallback.
                2 => {
                    context.translate(12.3, -4.7);
                    context.scale(1.4, 0.9);
                }
                _ => {}
            }
            for (center, size) in [((40.0, 50.0), 36.0), ((187.0, 8.0), 30.0)] {
                shadow(
                    &context,
                    size / 24.0,
                    Box::new(move |cairo| {
                        paint(
                            cairo,
                            BindingIcon::Record,
                            center,
                            size,
                            (1.0, 1.0, 1.0, 0.9),
                        )
                    }),
                )
                .unwrap();
            }
            // Nothing drawn still leaves its (empty) group as the source.
            shadow(&context, 1.0, Box::new(|_| Ok(()))).unwrap();
            assert!(context.source().type_() == cairo::PatternType::Surface);
        }
        let pixels = surface.data().unwrap().to_vec();
        pixels
    };
    for setup in 0..3 {
        assert!(
            render(|c, u, d| with_soft_shadow(c, u, d), setup)
                == render(|c, u, d| unclipped_soft_shadow(c, u, d), setup),
            "setup {setup} differs from the whole-canvas shadow"
        );
    }
}

#[test]
fn microphone_actions_use_microphone_icons_and_outputs_keep_speakers() {
    use crate::desktop_actions::VolumeDirection;
    let input_up = desktop(DesktopAction::InputVolumeStep {
        direction: VolumeDirection::Up,
        percent: 5,
    });
    let input_down = desktop(DesktopAction::InputVolumeStep {
        direction: VolumeDirection::Down,
        percent: 5,
    });
    let output_up = desktop(DesktopAction::VolumeStep {
        direction: VolumeDirection::Up,
        percent: 5,
    });
    let output_down = desktop(DesktopAction::VolumeStep {
        direction: VolumeDirection::Down,
        percent: 5,
    });
    assert_eq!(
        BindingIcon::for_action(&input_up),
        BindingIcon::InputVolumeUp
    );
    assert_eq!(
        BindingIcon::for_action(&input_down),
        BindingIcon::InputVolumeDown
    );
    assert_eq!(
        BindingIcon::for_action(&desktop(DesktopAction::ToggleInputMute)),
        BindingIcon::InputMute
    );
    assert_eq!(BindingIcon::for_action(&output_up), BindingIcon::VolumeUp);
    assert_eq!(
        BindingIcon::for_action(&output_down),
        BindingIcon::VolumeDown
    );
    assert_eq!(
        BindingIcon::for_action(&desktop(DesktopAction::Media(MediaCommand::Mute))),
        BindingIcon::Mute
    );
    for icon in [
        BindingIcon::InputVolumeUp,
        BindingIcon::InputVolumeDown,
        BindingIcon::InputMute,
    ] {
        assert!(BindingIcon::ALL.contains(&icon), "{icon:?} is in ALL");
        assert_eq!(icon.category(), BindingIcon::AudioInput.category());
    }
}

/// The box around the pixels of an image that match something.
#[derive(Clone, Copy, Debug)]
struct Found {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    count: usize,
}

impl Found {
    fn width(&self) -> i32 {
        self.right - self.left + 1
    }

    fn height(&self) -> i32 {
        self.bottom - self.top + 1
    }

    /// The middle of the box, in pixel edges.
    fn middle(&self) -> (f64, f64) {
        (
            f64::from(self.left + self.right + 1) / 2.0,
            f64::from(self.top + self.bottom + 1) / 2.0,
        )
    }
}

fn rgba_at(image: &gtk::gdk_pixbuf::Pixbuf, x: i32, y: i32) -> [u8; 4] {
    let bytes = image.read_pixel_bytes();
    let channels = image.n_channels() as usize;
    let at = y as usize * image.rowstride() as usize + x as usize * channels;
    let alpha = if channels == 4 { bytes[at + 3] } else { 255 };
    [bytes[at], bytes[at + 1], bytes[at + 2], alpha]
}

/// Where the pixels of `image` for which `matches` holds are.
fn find(image: &gtk::gdk_pixbuf::Pixbuf, matches: impl Fn([u8; 4]) -> bool) -> Option<Found> {
    find_where(image, |_, _, pixel| matches(pixel))
}

/// [`find`] for a test that also looks at where the pixel is.
fn find_where(
    image: &gtk::gdk_pixbuf::Pixbuf,
    matches: impl Fn(i32, i32, [u8; 4]) -> bool,
) -> Option<Found> {
    let mut found: Option<Found> = None;
    for y in 0..image.height() {
        for x in 0..image.width() {
            if matches(x, y, rgba_at(image, x, y)) {
                found = Some(match found {
                    None => Found {
                        left: x,
                        top: y,
                        right: x,
                        bottom: y,
                        count: 1,
                    },
                    Some(found) => Found {
                        left: found.left.min(x),
                        top: found.top.min(y),
                        right: found.right.max(x),
                        bottom: found.bottom.max(y),
                        count: found.count + 1,
                    },
                });
            }
        }
    }
    found
}

/// A pixel tinted with the red family accent (the quiet plate of a record
/// icon, faint at its bottom): neither black, nor the white of captions, nor
/// the bluish graphite tile.
fn red_tint([red, green, blue, alpha]: [u8; 4]) -> bool {
    alpha > 0 && red > green.saturating_add(4) && red > blue.saturating_add(4)
}

/// Caption ink: near white and opaque.
fn caption_ink([red, green, blue, alpha]: [u8; 4]) -> bool {
    alpha > 200 && red > 200 && green > 200 && blue > 200
}

/// A part of a realistic object over its plate: the plate is translucent
/// (its alpha stays under 170), the object, even its faintest ripple, is not.
fn object_ink([_, _, _, alpha]: [u8; 4]) -> bool {
    alpha >= 185
}

/// The chip of `image`: a filled, square tile tinted with the red accent
/// whose rounded corners hold tint too, so a tinted glyph alone is no chip.
fn chip_box(image: &gtk::gdk_pixbuf::Pixbuf) -> Found {
    let chip = find(image, red_tint).expect("a chip tinted with the family accent");
    assert!(
        chip.width().abs_diff(chip.height()) <= 1,
        "a square chip, not {}x{}",
        chip.width(),
        chip.height()
    );
    assert!(
        chip.count as f64 > 0.7 * f64::from(chip.width() * chip.height()),
        "a filled chip: {chip:?}"
    );
    for (x, y) in [
        (chip.left + 5, chip.top + 5),
        (chip.right - 5, chip.top + 5),
        (chip.left + 5, chip.bottom - 5),
        (chip.right - 5, chip.bottom - 5),
    ] {
        assert!(
            red_tint(rgba_at(image, x, y)),
            "the chip's corner ({x}, {y}) is tinted: {chip:?}"
        );
    }
    chip
}

#[test]
fn keys_put_the_icon_in_a_chip_tinted_with_the_family_accent() {
    let image = compose_key_image(BindingIcon::Record, "Record", None)
        .unwrap()
        .expect("an icon key");
    let chip = chip_box(&image);
    assert!((52..=60).contains(&chip.width()), "chip {chip:?}");
    assert!(
        (chip.middle().0 - 60.0).abs() <= 1.0,
        "centred on the key: {chip:?}"
    );
    assert!((6..=10).contains(&chip.top), "in the upper part: {chip:?}");
    // The caption is white and the rest of the key stays black, so the chip
    // is the only tinted thing and the caption sits under it.
    // (The objects in the chip have white highlights too: look under it.)
    let caption =
        find_where(&image, |_, y, pixel| y >= 66 && caption_ink(pixel)).expect("a caption");
    assert!(
        caption.top >= chip.bottom + 6,
        "the caption sits under the chip: {caption:?} vs {chip:?}"
    );
    // The family decides the tint: a page icon's chip is neutral, not red.
    let neutral = compose_key_image(BindingIcon::NextPage, "Next page", None)
        .unwrap()
        .unwrap();
    assert!(find(&neutral, red_tint).is_none());
}

#[test]
fn sections_put_the_icon_in_a_chip_at_the_left_of_their_tile() {
    let image = compose_zone_image(BindingIcon::Record, "Record", false, false).unwrap();
    let chip = chip_box(&image);
    assert!((52..=66).contains(&chip.width()), "chip {chip:?}");
    assert!((8..=14).contains(&chip.left), "at the left: {chip:?}");
    assert!(
        (chip.middle().1 - 50.0).abs() <= 1.0,
        "centred in the section: {chip:?}"
    );
    // The page indicators' room stays clear of the chip and the caption.
    let previous = compose_zone_image(BindingIcon::Record, "Record", true, false).unwrap();
    assert!(
        find(&previous, red_tint).is_some_and(|tint| tint.left >= 30),
        "the left indicator column stays clear"
    );
    let next = compose_zone_image(
        BindingIcon::Record,
        "Record me again and again",
        false,
        true,
    )
    .unwrap();
    chip_box(&next);
    assert!(
        find(&next, red_tint).is_some_and(|tint| tint.right < 170),
        "the right indicator column stays clear"
    );
    assert!(
        find_where(&next, |x, _, pixel| x >= 72 && caption_ink(pixel))
            .is_some_and(|caption| caption.right < 170),
        "the caption stays out of the right indicator column"
    );
}

#[test]
fn a_two_line_key_caption_keeps_a_bottom_margin_of_eight_pixels() {
    use crate::device_model::PLUS_XL;
    for model in [&PLUS, &PLUS_XL] {
        let side = model.key_px as i32;
        let scale = f64::from(side) / 120.0;
        let image = compose_key_image_for(
            model,
            BindingIcon::Command,
            "Open /usr/bin/firefox with a long name",
            None,
        )
        .unwrap()
        .expect("an icon key");
        let caption = find_where(&image, |_, y, pixel| {
            f64::from(y) >= 66.0 * scale && caption_ink(pixel)
        })
        .expect("a caption");
        let margin = f64::from(side - 1 - caption.bottom);
        assert!(
            margin + 0.5 >= 8.0 * scale,
            "{}: bottom margin {margin} px",
            model.id
        );
        assert!(
            f64::from(caption.height()) >= 22.0 * scale,
            "{}: two lines of caption: {caption:?}",
            model.id
        );
    }
}

#[test]
fn user_text_on_top_puts_the_chip_in_the_lower_part_of_the_key() {
    use crate::button_text::VerticalAlignment;
    let text = |alignment| ButtonText {
        text: "Hi".into(),
        vertical_alignment: alignment,
        ..ButtonText::default()
    };
    let top = compose_key_image(
        BindingIcon::Record,
        "Record",
        Some(&text(VerticalAlignment::Top)),
    )
    .unwrap()
    .expect("room under top text");
    let chip = chip_box(&top);
    assert!((chip.middle().0 - 60.0).abs() <= 1.0, "centred: {chip:?}");
    assert!(chip.bottom <= 120 - 8, "8 px from the bottom: {chip:?}");
    assert!(chip.top >= 50, "mirrors the upper chip: {chip:?}");
    let bottom = compose_key_image(
        BindingIcon::Record,
        "Record",
        Some(&text(VerticalAlignment::Bottom)),
    )
    .unwrap()
    .expect("room above bottom text");
    let chip = chip_box(&bottom);
    assert!(
        chip.top <= 10 && chip.bottom < 70,
        "the upper chip: {chip:?}"
    );
}

#[test]
fn a_section_caption_is_centred_vertically_on_its_chip() {
    for caption in ["Record", "OBS scene: Camera"] {
        let image = compose_zone_image(BindingIcon::Record, caption, false, false).unwrap();
        let chip = chip_box(&image);
        let text =
            find_where(&image, |x, _, pixel| x >= 72 && caption_ink(pixel)).expect("a caption");
        assert!(
            (chip.middle().1 - text.middle().1).abs() <= 3.0,
            "{caption}: chip {chip:?}, caption {text:?}"
        );
    }
}

#[test]
fn a_merged_section_centres_its_chip_and_caption_as_one_group() {
    let span = SectionSpan { first: 1, last: 2 };
    for (previous, next, middle) in [(false, false, 200.0), (true, false, 215.0)] {
        let image =
            compose_span_image_for(&PLUS, span, BindingIcon::Record, "Record", previous, next)
                .unwrap();
        assert_eq!((image.width(), image.height()), (400, 100));
        let chip = chip_box(&image);
        let caption = find_where(&image, |x, _, pixel| x > chip.right && caption_ink(pixel))
            .expect("a caption");
        let group = f64::from(chip.left + caption.right + 1) / 2.0;
        assert!(
            (group - middle).abs() <= 3.0,
            "chip {chip:?} and caption {caption:?} are centred on {middle}, not {group}"
        );
    }
}

fn decode_jpeg(jpeg: &[u8]) -> gtk::gdk_pixbuf::Pixbuf {
    use gtk::gdk_pixbuf::prelude::PixbufLoaderExt;
    let loader = gtk::gdk_pixbuf::PixbufLoader::new();
    loader.write(jpeg).unwrap();
    loader.close().unwrap();
    loader.pixbuf().expect("a decoded picture")
}

#[test]
fn the_device_image_carries_the_chip_the_preview_shows() {
    use crate::local_artwork::ArtworkTarget;
    let jpeg = crate::image_output::prepare_icon_jpeg_for(
        &PLUS,
        ArtworkTarget::Keypad(1),
        BindingIcon::Record,
        "Record",
        None,
        None,
        (false, false),
    )
    .unwrap();
    let device = decode_jpeg(&jpeg);
    let preview = compose_key_image(BindingIcon::Record, "Record", None)
        .unwrap()
        .unwrap();
    assert_eq!(
        (device.width(), device.height()),
        (preview.width(), preview.height())
    );
    // The same pixels, apart from what JPEG compression changes.
    let (device_bytes, preview_bytes) = (device.read_pixel_bytes(), preview.read_pixel_bytes());
    let total: u64 = device_bytes
        .iter()
        .zip(preview_bytes.iter())
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    let mean = total as f64 / device_bytes.len() as f64;
    assert!(mean < 3.0, "the device draws the preview's key: {mean}");
    // A touch section's picture on the device holds its chip too.
    let jpeg = crate::image_output::prepare_icon_jpeg_for(
        &PLUS,
        ArtworkTarget::EncoderZone(2),
        BindingIcon::Record,
        "Record",
        None,
        None,
        (false, false),
    )
    .unwrap();
    let section = find(&decode_jpeg(&jpeg), red_tint).expect("a chip on the device");
    assert!(section.count > 1500, "{section:?}");
}

/// The middle of the ink of `icon` painted `size` px square in white at the
/// middle of a 96 px canvas, relative to that middle; a realistic picture is
/// measured without its contact shadow, which is not part of the object.
fn glyph_box(icon: BindingIcon, size: f64) -> (f64, f64) {
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 96, 96).unwrap();
    {
        let context = cairo::Context::new(&surface).unwrap();
        realistic::without_shadows(|| {
            paint(&context, icon, (48.0, 48.0), size, (1.0, 1.0, 1.0, 1.0)).unwrap();
        });
    }
    let stride = surface.stride() as usize;
    let data = surface.data().unwrap();
    let (mut left, mut top, mut right, mut bottom) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for y in 0..96 {
        for x in 0..96 {
            let at = y as usize * stride + x as usize * 4;
            if u32::from_ne_bytes(data[at..at + 4].try_into().unwrap()) >> 24 >= 24 {
                (left, top) = (left.min(x), top.min(y));
                (right, bottom) = (right.max(x), bottom.max(y));
            }
        }
    }
    assert!(
        left > 0 && top > 0 && right < 95 && bottom < 95,
        "{} fits its canvas",
        icon.id()
    );
    (
        f64::from(left + right + 1) / 2.0 - 48.0,
        f64::from(top + bottom + 1) / 2.0 - 48.0,
    )
}

#[test]
fn every_glyph_is_centred_on_its_ink_box() {
    // The line glyphs of menus and dial knobs, and the realistic objects of
    // keys and sections.
    for icon in BindingIcon::ALL {
        for size in [16.0, 20.0, 36.0, 39.0, 47.0] {
            let (x, y) = glyph_box(icon, size);
            assert!(
                x.abs() <= 1.0 && y.abs() <= 1.0,
                "{} at {size} px is off centre by ({x}, {y})",
                icon.id()
            );
        }
    }
}

#[test]
fn every_icon_sits_in_the_middle_of_its_chip_within_a_pixel() {
    // The object as the chip draws it (without the contact shadow, which is
    // not part of it), on a transparent canvas the size of its picture.
    let grid = SectionGrid::new((200, 100), false, false);
    for icon in BindingIcon::ALL {
        for (chip, (width, height)) in [
            (KEY_CHIP_UPPER, (120, 120)),
            (grid.chip(grid.first), (200, 100)),
        ] {
            let mut surface =
                cairo::ImageSurface::create(cairo::Format::ARgb32, width, height).unwrap();
            {
                let cairo = cairo::Context::new(&surface).unwrap();
                realistic::without_shadows(|| {
                    // A missing file's disc takes the chip's place and size.
                    let size = if icon == BindingIcon::MissingFile {
                        chip.size
                    } else {
                        chip.glyph()
                    };
                    paint_outlined(&cairo, icon, chip.centre(), size, icon.accent()).unwrap();
                });
            }
            let stride = surface.stride() as usize;
            let data = surface.data().unwrap();
            let (mut left, mut top, mut right, mut bottom) =
                (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
            for y in 0..height {
                for x in 0..width {
                    let at = y as usize * stride + x as usize * 4;
                    if u32::from_ne_bytes(data[at..at + 4].try_into().unwrap()) >> 24 >= 24 {
                        (left, top) = (left.min(x), top.min(y));
                        (right, bottom) = (right.max(x), bottom.max(y));
                    }
                }
            }
            let (x, y) = (
                f64::from(left + right + 1) / 2.0,
                f64::from(top + bottom + 1) / 2.0,
            );
            let (centre_x, centre_y) = chip.centre();
            assert!(
                (x - centre_x).abs() <= 1.0 && (y - centre_y).abs() <= 1.0,
                "{} is at ({x}, {y}) in a chip centred at ({centre_x}, {centre_y})",
                icon.id()
            );
            // And it stays inside its chip, clear of the rounded corners.
            let margin = if icon == BindingIcon::MissingFile {
                0.0
            } else {
                3.0
            };
            assert!(
                f64::from(left) >= chip.x + margin
                    && f64::from(right + 1) <= chip.x + chip.size - margin,
                "{} fits the chip's width: {left}..{right}",
                icon.id()
            );
            assert!(
                f64::from(top) >= chip.y + margin
                    && f64::from(bottom + 1) <= chip.y + chip.size - margin,
                "{} fits the chip's height: {top}..{bottom}",
                icon.id()
            );
        }
    }
}

/// How a picture painted `size` px square in its family accent is shaded,
/// over the opaque pixels (alpha above 230) of the box around its ink.
struct Shading {
    /// Standard deviation of their luminance.
    spread: f64,
    /// How many of 32 luminance steps they use.
    levels: usize,
    /// Share of the box that is solid with solid pixels all around it (two
    /// pixels each way), so strokes thinner than five pixels do not count.
    interior: f64,
    /// Share of them clearly lighter than the family colour: highlights.
    lit: f64,
    /// Share of them clearly darker than the family colour: shade and rim.
    shaded: f64,
    /// The family colour's luminance.
    base: f64,
    /// Mean luminance of the upper third minus that of the lower third.
    top_minus_bottom: f64,
}

fn shading(icon: BindingIcon, size: f64) -> Shading {
    const SIDE: i32 = 80;
    let ink = icon.accent();
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, SIDE, SIDE).unwrap();
    {
        let context = cairo::Context::new(&surface).unwrap();
        paint(&context, icon, (40.0, 40.0), size, ink).unwrap();
    }
    let stride = surface.stride() as usize;
    let data = surface.data().unwrap();
    let pixel = |x: i32, y: i32| {
        u32::from_ne_bytes(
            data[y as usize * stride + x as usize * 4..][..4]
                .try_into()
                .unwrap(),
        )
    };
    let solid = |x: i32, y: i32| {
        (0..SIDE).contains(&x) && (0..SIDE).contains(&y) && pixel(x, y) >> 24 > 230
    };
    let luma = |pixel: u32| {
        let channel = |shift: u32| f64::from((pixel >> shift) & 255) / 255.0;
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    };
    let (mut left, mut top, mut right, mut bottom) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for y in 0..SIDE {
        for x in 0..SIDE {
            if pixel(x, y) >> 24 >= 16 {
                (left, top) = (left.min(x), top.min(y));
                (right, bottom) = (right.max(x), bottom.max(y));
            }
        }
    }
    let area = f64::from((right - left + 1) * (bottom - top + 1));
    let third = (bottom - top) / 3;
    let (mut lumas, mut interior, mut upper, mut lower) = (Vec::new(), 0, Vec::new(), Vec::new());
    for y in top..=bottom {
        for x in left..=right {
            if solid(x, y) {
                let value = luma(pixel(x, y));
                lumas.push(value);
                if y < top + third {
                    upper.push(value);
                } else if y > bottom - third {
                    lower.push(value);
                }
                if (-2..=2).all(|dy| (-2..=2).all(|dx| solid(x + dx, y + dy))) {
                    interior += 1;
                }
            }
        }
    }
    let count = lumas.len().max(1) as f64;
    let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len().max(1) as f64;
    let average = mean(&lumas);
    let base = 0.2126 * ink.0 + 0.7152 * ink.1 + 0.0722 * ink.2;
    Shading {
        spread: (lumas.iter().map(|v| (v - average).powi(2)).sum::<f64>() / count).sqrt(),
        levels: lumas
            .iter()
            .map(|value| (value * 32.0) as i32)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        interior: f64::from(interior) / area,
        lit: lumas.iter().filter(|value| **value > base + 0.10).count() as f64 / count,
        shaded: lumas.iter().filter(|value| **value < base - 0.15).count() as f64 / count,
        base,
        top_minus_bottom: mean(&upper) - mean(&lower),
    }
}

#[test]
fn large_pictures_are_shaded_objects_not_line_art() {
    // The two-tone line glyphs fail every one of these: one flat ink (a
    // spread under 0.02 and at most four luminance steps), strokes under
    // five pixels wide (an interior under 4%) and no highlight or shade.
    let mut lighter_on_top = 0.0;
    for icon in BindingIcon::ALL {
        let shading = shading(icon, 56.0);
        let id = icon.id();
        assert!(
            shading.spread >= 0.12,
            "{id}: luminance spread {}",
            shading.spread
        );
        assert!(
            shading.levels >= 16,
            "{id}: {} luminance steps",
            shading.levels
        );
        assert!(
            shading.interior >= 0.05,
            "{id}: interior {}",
            shading.interior
        );
        assert!(
            shading.shaded >= 0.15,
            "{id}: shaded share {}",
            shading.shaded
        );
        // A specular highlight, where the family colour leaves room above it
        // (the neutral family is already near white).
        if shading.base < 0.85 {
            assert!(
                shading.lit >= 0.005,
                "{id}: highlight share {}",
                shading.lit
            );
        }
        lighter_on_top += shading.top_minus_bottom;
    }
    // The light comes from above: across the vocabulary the upper third of
    // an object is clearly lighter than its lower third.
    let mean = lighter_on_top / BindingIcon::ALL.len() as f64;
    assert!(mean > 0.15, "light from above: upper minus lower {mean}");
}

#[test]
fn the_size_switch_follows_device_pixels_and_every_model_draws_realistic_icons() {
    // Menus, dial knobs and badges keep the line glyphs; keys and sections
    // of every model, even the 72 px key's glyph, are above the switch.
    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 8, 8).unwrap();
    let cairo = cairo::Context::new(&surface).unwrap();
    for (size, realistic) in [
        (11.0, false),
        (16.0, false),
        (20.0, false),
        (23.9, false),
        (24.0, true),
        (56.0, true),
    ] {
        assert_eq!(paints_realistic(&cairo, size), realistic, "{size} px");
    }
    // The same size on a context scaled down to the device's pixels.
    cairo.scale(0.6, 0.6);
    assert!(paints_realistic(&cairo, 40.0), "24 device px");
    assert!(!paints_realistic(&cairo, 39.0), "23.4 device px");
    for model in crate::device_model::DeviceModel::supported().filter(|model| model.key_px > 0) {
        let scale = f64::from(model.key_px) / f64::from(KEY);
        assert!(
            KEY_CHIP_UPPER.glyph() * scale >= REALISTIC_MIN_PX,
            "{}: the glyph on its keys is {} px",
            model.id,
            KEY_CHIP_UPPER.glyph() * scale
        );
        // The picture on its key really is shaded: its chip holds many
        // luminance steps, which a flat line glyph in a plate does not.
        let image = compose_key_image_for(model, BindingIcon::Record, "", None)
            .unwrap()
            .unwrap();
        let chip = |value: f64| (value * scale) as i32;
        let steps: std::collections::BTreeSet<u8> = (chip(32.0) + 4..chip(88.0) - 4)
            .flat_map(|x| (chip(8.0) + 4..chip(64.0) - 4).map(move |y| (x, y)))
            .map(|(x, y)| {
                (rgba_at(&image, x, y)
                    .iter()
                    .take(3)
                    .map(|c| u32::from(*c))
                    .sum::<u32>()
                    / 24) as u8
            })
            .collect();
        assert!(
            steps.len() >= 12,
            "{}: {} luminance steps in the chip",
            model.id,
            steps.len()
        );
    }
}

#[test]
fn muted_pictures_are_grey_objects_with_a_red_cross() {
    for icon in [
        BindingIcon::Mute,
        BindingIcon::InputMute,
        BindingIcon::MicrophoneMute,
    ] {
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 72, 72).unwrap();
        {
            let context = cairo::Context::new(&surface).unwrap();
            // Whatever colour the family gives it (here cyan, which red
            // crosses and greys cannot be mistaken for), the object is grey.
            paint(&context, icon, (36.0, 36.0), 56.0, (0.52, 0.87, 0.92, 1.0)).unwrap();
        }
        let data = surface.data().unwrap();
        let (mut red, mut tinted, mut opaque) = (0, 0, 0);
        for pixel in data.as_chunks::<4>().0 {
            let value = u32::from_ne_bytes(*pixel);
            if value >> 24 < 250 {
                continue;
            }
            let channel = |shift: u32| i32::from(((value >> shift) & 255) as u8);
            let (r, g, b) = (channel(16), channel(8), channel(0));
            opaque += 1;
            if r > 130 && r > g + 70 && r > b + 60 {
                red += 1;
            } else if (g - r).max(b - r) > 30 {
                tinted += 1;
            }
        }
        assert!(red > 120, "{}: a clear red cross ({red} px)", icon.id());
        assert!(
            f64::from(tinted) < 0.02 * f64::from(opaque),
            "{}: the object itself is desaturated ({tinted} of {opaque} px tinted)",
            icon.id()
        );
    }
}

#[test]
fn a_realistic_picture_brings_its_own_shadow_not_the_soft_halo() {
    let draw = |outlined: bool| {
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 72, 72).unwrap();
        {
            let context = cairo::Context::new(&surface).unwrap();
            let ink = BindingIcon::Record.accent();
            if outlined {
                paint_outlined(&context, BindingIcon::Record, (36.0, 36.0), 56.0, ink)
            } else {
                paint(&context, BindingIcon::Record, (36.0, 36.0), 56.0, ink)
            }
            .unwrap();
        }
        let bytes = surface.data().unwrap().to_vec();
        bytes
    };
    assert_eq!(draw(true), draw(false));
    // The contact shadow is on its canvas: dark pixels under the object.
    let shadowed = draw(false);
    let under = |row: usize| -> u32 {
        (0..72)
            .map(|x| {
                u32::from_ne_bytes(shadowed[row * 72 * 4 + x * 4..][..4].try_into().unwrap()) >> 24
            })
            .sum()
    };
    assert!(under(62) > 0, "a contact shadow under the lens");
}

#[test]
fn the_chip_is_a_quiet_dark_plate() {
    // The object carries the colour: the plate's own tint is faint.
    let image = compose_key_image(BindingIcon::Record, "", None)
        .unwrap()
        .unwrap();
    let [red, green, blue, _] = rgba_at(&image, 36, 36);
    assert!(
        red.max(green).max(blue) <= 44 && red > green && red > blue,
        "a dark plate with a faint red tint: {red},{green},{blue}"
    );
    let plate = chip_box(&image);
    assert!(
        (52..=60).contains(&plate.width()),
        "the chip keeps its size: {plate:?}"
    );
}
fn stroke_widths(icon: BindingIcon, size: f64) -> Vec<f64> {
    // Measuring where the glyph sits draws it once; keep that out of the count.
    glyph_shift(icon);
    STROKES.with(|widths| widths.borrow_mut().clear());
    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 64, 64).unwrap();
    let context = cairo::Context::new(&surface).unwrap();
    paint_line(&context, icon, (32.0, 32.0), size, (1.0, 1.0, 1.0, 1.0)).unwrap();
    STROKES.with(|widths| widths.borrow().clone())
}

#[test]
fn line_glyphs_use_one_base_stroke_and_one_emphasis_weight() {
    const { assert!(EMPHASIS > STROKE) };
    let thousandths = |width: f64| (width * 1000.0).round() as i64;
    let mut seen = std::collections::BTreeSet::new();
    for icon in BindingIcon::ALL {
        for width in stroke_widths(icon, 48.0) {
            assert!(
                [STROKE, EMPHASIS]
                    .into_iter()
                    .any(|weight| thousandths(weight) == thousandths(width)),
                "{} strokes {width} units wide",
                icon.id()
            );
            seen.insert(thousandths(width));
        }
    }
    assert_eq!(seen.len(), 2, "both weights are in use: {seen:?}");
}

#[test]
fn small_glyphs_never_stroke_thinner_than_a_pixel_and_a_quarter() {
    for size in [16.0, 12.0, 11.0] {
        let unit = size / 24.0;
        for icon in BindingIcon::ALL {
            for width in stroke_widths(icon, size) {
                assert!(
                    width * unit >= 1.25 - 1e-6,
                    "{} at {size} px strokes {} px",
                    icon.id(),
                    width * unit
                );
            }
        }
    }
    // From 24 px up the grid weights apply unchanged.
    for width in stroke_widths(BindingIcon::Command, 24.0) {
        assert!((width - STROKE).abs() < 1e-9);
    }
}

#[test]
fn plugin_bindings_get_a_plug_and_other_more_actions_keep_the_dots() {
    let binding = feature(FeatureAction::Plugin(crate::plugins::PluginBinding::new(
        "demo",
        "toggle",
        crate::plugins::Settings::new(),
    )));
    let icon = BindingIcon::for_action(&binding);
    assert_eq!(icon, BindingIcon::Plugin);
    assert_eq!(icon.id(), "plugin");
    assert!(BindingIcon::ALL.contains(&icon));
    assert!(icon.shown_on_controls());
    // The "More actions" row of the Action menu keeps the dots.
    assert_eq!(BindingIcon::for_action_type(5), BindingIcon::More);
    assert_eq!(BindingIcon::More.id(), "more");
    assert_eq!(BindingIcon::for_saved_action(&binding), icon);
}

// --- live information: the same chip as actions ---------------------------------

/// A chip's box: left, top and side, in pixels of its picture.
type ChipBox = (i32, i32, i32);

/// The chips of an action key, and of an action section without and with a
/// page indicator beside it.
const KEY_CHIP: ChipBox = (32, 8, 56);
const SECTION_CHIP: ChipBox = (10, 20, 60);
const INDICATED_CHIP: ChipBox = (40, 24, 52);

fn live_key(value: &crate::info::InfoValue) -> gtk::gdk_pixbuf::Pixbuf {
    crate::info_render::compose_info_image(value, None).unwrap()
}

fn live_section(
    value: &crate::info::InfoValue,
    (previous, next): (bool, bool),
) -> gtk::gdk_pixbuf::Pixbuf {
    crate::info_render::compose_zone_image(value, None, previous, next).unwrap()
}

/// The visible reading: bright, mostly opaque text and bar pixels (shadows
/// are black), at or beyond `from` on the axis the reading follows the chip.
fn reading_ink([red, green, blue, alpha]: [u8; 4]) -> bool {
    alpha > 128 && (u32::from(red) + u32::from(green) + u32::from(blue)) / 3 > 100
}

/// The chip's four inner corners, which no glyph reaches, are the tinted
/// scrim, and nothing but the tile is outside its left edge.
fn assert_chip_behind(
    image: &gtk::gdk_pixbuf::Pixbuf,
    (left, top, side): ChipBox,
    case: &str,
) -> Vec<[u8; 4]> {
    let corners: Vec<_> = [
        (left + 6, top + 6),
        (left + side - 7, top + 6),
        (left + 6, top + side - 7),
        (left + side - 7, top + side - 7),
    ]
    .into_iter()
    .map(|(x, y)| (x, y, rgba_at(image, x, y)))
    .collect();
    for (x, y, pixel) in &corners {
        assert!(pixel[3] >= 100, "{case}: no chip at ({x}, {y}): {pixel:?}");
    }
    let outside = rgba_at(image, left - 4, top + side / 2);
    assert!(
        outside[3] < 60,
        "{case}: something left of the chip: {outside:?}"
    );
    corners.into_iter().map(|(_, _, pixel)| pixel).collect()
}

#[test]
fn live_information_draws_its_glyph_in_the_chip_of_an_action() {
    use crate::info_render::fixtures::live_states;
    // Volume, microphone volume and both devices are cyan: the chip is too.
    let cyan = [0, 2, 4, 5];
    for (index, (name, value)) in live_states().into_iter().enumerate() {
        let mut shown = vec![
            ("key", assert_chip_behind(&live_key(&value), KEY_CHIP, name)),
            (
                "section",
                assert_chip_behind(&live_section(&value, (false, false)), SECTION_CHIP, name),
            ),
            (
                "indicated section",
                assert_chip_behind(&live_section(&value, (true, false)), INDICATED_CHIP, name),
            ),
        ];
        shown.push((
            "indicated on the right",
            assert_chip_behind(&live_section(&value, (false, true)), (10, 24, 52), name),
        ));
        if cyan.contains(&index) {
            for (what, corners) in shown {
                for [red, green, ..] in corners {
                    assert!(
                        green > red.saturating_add(3),
                        "{name}: the {what}'s chip is cyan, not {red},{green}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_live_chip_is_exactly_the_chip_of_an_action_on_that_control() {
    use crate::device_model::PLUS_XL;
    use crate::info::{Glyph, InfoValue};
    // Recording is red in both vocabularies, so the same tint finds both.
    let recording = InfoValue::text(Glyph::Record, "REC");
    let boxed = |found: Found| (found.left, found.top, found.right, found.bottom);
    for model in [&PLUS, &PLUS_XL] {
        let action = compose_key_image_for(model, BindingIcon::Record, "Record", None)
            .unwrap()
            .unwrap();
        let live =
            crate::info_render::compose_info_image_for(model, &recording, None, Duration::ZERO)
                .unwrap();
        assert_eq!(
            boxed(chip_box(&live)),
            boxed(chip_box(&action)),
            "{}'s key",
            model.id
        );
    }
    for edges in [(false, false), (true, false), (false, true)] {
        let action = compose_zone_image(BindingIcon::Record, "Record", edges.0, edges.1).unwrap();
        let live = live_section(&recording, edges);
        assert_eq!(
            boxed(chip_box(&live)),
            boxed(chip_box(&action)),
            "section {edges:?}"
        );
    }
}

/// The object inside a chip, away from the chip's own edge. Contact
/// shadows are left out of the picture it is measured in.
fn glyph_in(image: &gtk::gdk_pixbuf::Pixbuf, (left, top, side): ChipBox) -> Found {
    find_where(image, |x, y, pixel| {
        (left + 3..left + side - 3).contains(&x)
            && (top + 3..top + side - 3).contains(&y)
            && object_ink(pixel)
    })
    .expect("a glyph in the chip")
}

#[test]
fn a_live_glyph_is_centred_in_its_chip_within_a_pixel() {
    use crate::info_render::fixtures::live_states;
    for (name, value) in live_states()
        .into_iter()
        .filter(|(name, _)| !name.contains("muted"))
    {
        for (what, (left, top, side)) in [("key", KEY_CHIP), ("section", SECTION_CHIP)] {
            let image = realistic::without_shadows(|| {
                if what == "key" {
                    live_key(&value)
                } else {
                    live_section(&value, (false, false))
                }
            });
            let (x, y) = glyph_in(&image, (left, top, side)).middle();
            let centre = (
                f64::from(left) + f64::from(side) / 2.0,
                f64::from(top) + f64::from(side) / 2.0,
            );
            assert!(
                (x - centre.0).abs() <= 1.0 && (y - centre.1).abs() <= 1.0,
                "{name}'s {what} glyph is at ({x}, {y}), not {centre:?}"
            );
        }
    }
}

#[test]
fn a_muted_live_glyph_keeps_its_red_overlay_inside_the_chip() {
    use crate::info_render::fixtures::live_states;
    let red = |[red, green, _, alpha]: [u8; 4]| alpha > 200 && red > 200 && green < 150;
    for (name, value) in live_states()
        .into_iter()
        .filter(|(name, _)| name.contains("muted"))
    {
        for (what, image, (left, top, side)) in [
            ("key", live_key(&value), KEY_CHIP),
            (
                "section",
                live_section(&value, (false, false)),
                SECTION_CHIP,
            ),
        ] {
            let overlay = find(&image, red).expect("a red overlay");
            assert!(overlay.count > 30, "{name}'s {what}: {overlay:?}");
            assert!(
                overlay.left >= left
                    && overlay.top >= top
                    && overlay.right < left + side
                    && overlay.bottom < top + side,
                "{name}'s {what}: the overlay {overlay:?} leaves the chip"
            );
            // The tinted chip is under it.
            assert_chip_behind(&image, (left, top, side), name);
        }
    }
}

#[test]
fn a_section_reading_starts_where_an_action_caption_starts_and_centres_on_the_chip() {
    use crate::info_render::fixtures::live_states;
    for (edges, chip) in [
        ((false, false), SECTION_CHIP),
        ((true, false), INDICATED_CHIP),
        ((false, true), (10, 24, 52)),
    ] {
        let action = compose_zone_image(BindingIcon::Record, "Record", edges.0, edges.1).unwrap();
        let after_chip = chip.0 + chip.2 + 4;
        let caption = find_where(&action, |x, _, pixel| x >= after_chip && caption_ink(pixel))
            .expect("a caption");
        for (name, value) in live_states() {
            let image = live_section(&value, edges);
            let reading = find_where(&image, |x, _, pixel| x >= after_chip && reading_ink(pixel))
                .expect("a reading");
            assert!(
                (reading.left - caption.left).abs() <= 2,
                "{name} {edges:?}: the reading starts at x={}, the caption at {}",
                reading.left,
                caption.left
            );
            let centre = f64::from(chip.1) + f64::from(chip.2) / 2.0;
            assert!(
                (reading.middle().1 - centre).abs() <= 3.0,
                "{name} {edges:?}: the reading {reading:?} is not centred on the chip at {centre}"
            );
        }
    }
}

#[test]
fn a_key_reading_starts_under_the_chip_where_an_action_caption_starts() {
    use crate::info_render::fixtures::live_states;
    let action = compose_key_image(BindingIcon::Record, "Record", None)
        .unwrap()
        .unwrap();
    let caption =
        find_where(&action, |_, y, pixel| y >= 68 && caption_ink(pixel)).expect("a caption");
    for (name, value) in live_states() {
        let image = live_key(&value);
        let reading =
            find_where(&image, |_, y, pixel| y >= 68 && reading_ink(pixel)).expect("a reading");
        assert!(
            (reading.top - caption.top).abs() <= 6,
            "{name}: the reading starts at y={}, the caption at {}",
            reading.top,
            caption.top
        );
        assert!(
            reading.bottom <= 116,
            "{name}: {reading:?} reaches the edge"
        );
        // Text and the bar's track (translucent black) are centred across it.
        let block =
            find_where(&image, |_, y, pixel| y >= 68 && pixel[3] >= 100).expect("a reading block");
        assert!(
            (block.middle().0 - 60.0).abs() <= 3.0,
            "{name}: the reading {block:?} is centred across the key"
        );
    }
}

#[test]
fn a_merged_live_section_centres_its_chip_and_reading_as_one_group() {
    use crate::info_render::fixtures::live_states;
    let span = SectionSpan { first: 1, last: 2 };
    for (previous, next, middle) in [(false, false, 200.0), (true, false, 215.0)] {
        for (name, value) in live_states() {
            let image = crate::info_render::compose_span_image_for(
                &PLUS,
                span,
                &value,
                None,
                (previous, next),
                Duration::ZERO,
            )
            .unwrap();
            assert_eq!((image.width(), image.height()), (400, 100));
            // The chip and the reading are the only things as opaque as 100.
            let group = find_where(&image, |_, _, pixel| pixel[3] >= 100).expect("a group");
            let centre = f64::from(group.left + group.right + 1) / 2.0;
            assert!(
                (centre - middle).abs() <= 4.0,
                "{name} ({previous}, {next}): {group:?} is centred on {centre}, not {middle}"
            );
        }
    }
}

#[test]
fn a_live_reading_keeps_the_page_indicator_room_clear() {
    use crate::info_render::fixtures::live_states;
    for (name, value) in live_states() {
        let both = live_section(&value, (true, true));
        let group = find_where(&both, |_, _, pixel| pixel[3] >= 100).expect("a group");
        assert!(
            group.left >= 30 && group.right < 170,
            "{name}: {group:?} reaches an indicator's 30 px"
        );
    }
}

#[test]
fn the_device_image_of_a_reading_carries_the_chip_the_preview_shows() {
    use crate::info_render::fixtures::live_states;
    use crate::local_artwork::ArtworkTarget;
    let (_, volume) = &live_states()[0];
    for (target, chip) in [
        (ArtworkTarget::Keypad(1), KEY_CHIP),
        (ArtworkTarget::EncoderZone(2), SECTION_CHIP),
    ] {
        let jpeg = crate::image_output::prepare_info_jpeg_for(
            &PLUS,
            target,
            volume,
            (None, None),
            Duration::ZERO,
        )
        .unwrap();
        let device = decode_jpeg(&jpeg);
        // Over black the chip is a faint dark cyan, never the black of no chip.
        for (x, y) in [
            (chip.0 + 6, chip.1 + 6),
            (chip.0 + chip.2 - 7, chip.1 + chip.2 - 7),
        ] {
            let [red, green, blue, _] = rgba_at(&device, x, y);
            assert!(
                green >= 8 && green > red.saturating_add(2),
                "{target:?}: no chip at ({x}, {y}): {red},{green},{blue}"
            );
        }
    }
}

/// Opt-in visual review of the pictures keys and touch sections really show:
/// `STREAMDECK_BINDING_ICON_QA_DIR=<dir>` writes, for the Stream Deck + and
/// the + XL on black, light artwork and vivid artwork,
/// `keys-<model>-<backdrop>.png` (ten representative actions, bottom and top
/// user text, the missing-file key, live information) and
/// `sections-<model>-<backdrop>.png` (the same actions as 200x100 sections,
/// page indicators, merged sections, live information, the missing-file
/// section), plus `index.txt` with the order of the pictures. Unset, nothing
/// is written.
#[test]
fn binding_icon_qa_pictures_when_explicitly_requested() {
    use crate::button_text::VerticalAlignment;
    use crate::device_model::PLUS_XL;
    use crate::info::{InfoSource, InfoValue};
    use crate::plugins::{PluginBinding, Settings};

    let Some(dir) = std::env::var_os("STREAMDECK_BINDING_ICON_QA_DIR") else {
        return;
    };
    let dir = PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let scratch = std::env::temp_dir().join(format!("binding-icon-qa-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();

    let actions: Vec<(&str, Action)> = vec![
        (
            "media-next",
            desktop(DesktopAction::Media(MediaCommand::Next)),
        ),
        ("mute", desktop(DesktopAction::Media(MediaCommand::Mute))),
        (
            "obs-record",
            feature(FeatureAction::Obs(ObsAction::ToggleRecording)),
        ),
        (
            "obs-scene",
            feature(FeatureAction::Obs(ObsAction::Scene("Camera".into()))),
        ),
        (
            "website",
            desktop(DesktopAction::Website {
                url: "https://example.com/docs".into(),
            }),
        ),
        ("command", Action::Command("make build".into())),
        (
            "application",
            Action::Launch {
                executable: PathBuf::from("/usr/bin/firefox"),
                args: Vec::new(),
            },
        ),
        ("timer", feature(FeatureAction::Timer { seconds: 300 })),
        (
            "plugin",
            feature(FeatureAction::Plugin(PluginBinding::new(
                "demo",
                "toggle-light",
                Settings::new(),
            ))),
        ),
        ("go-to-page", Action::SwitchLayer("Studio".into())),
    ];
    type Stops = &'static [(f64, f64, f64)];
    let backdrops: [(&str, Option<Stops>); 3] = [
        ("black", None),
        (
            "light",
            Some(&[(0.99, 0.93, 0.75), (0.80, 0.90, 0.98), (1.0, 1.0, 1.0)]),
        ),
        (
            "vivid",
            Some(&[(0.95, 0.55, 0.25), (0.80, 0.30, 0.55), (0.20, 0.65, 0.70)]),
        ),
    ];
    let gradient = |width: i32, height: i32, stops: &[(f64, f64, f64)]| {
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height).unwrap();
        {
            let cairo = cairo::Context::new(&surface).unwrap();
            let fill = cairo::LinearGradient::new(0.0, 0.0, f64::from(width), f64::from(height));
            for (index, (r, g, b)) in stops.iter().enumerate() {
                let at = index as f64 / (stops.len() - 1) as f64;
                fill.add_color_stop_rgb(at, *r, *g, *b);
            }
            cairo.set_source(&fill).unwrap();
            cairo.paint().unwrap();
        }
        surface
    };
    let artwork = |name: String, width: i32, height: i32, stops: Option<&[(f64, f64, f64)]>| {
        stops.map(|stops| {
            let path = scratch.join(format!("{name}-{width}x{height}.png"));
            surface_pixbuf(gradient(width, height, stops))
                .savev(&path, "png", &[])
                .unwrap();
            path
        })
    };
    // One picture of a sheet: what lies under it, then its layers.
    struct Cell {
        width: i32,
        height: i32,
        backdrop: Option<Vec<(f64, f64, f64)>>,
        layers: Vec<Pixbuf>,
    }
    let write_sheet = |name: String, cells: &[Cell], columns_width: i32| {
        const GAP: i32 = 10;
        let (mut x, mut y, mut row) = (GAP, GAP, 0);
        let mut places = Vec::new();
        for cell in cells {
            if x + cell.width + GAP > columns_width && x > GAP {
                x = GAP;
                y += row + GAP;
                row = 0;
            }
            places.push((x, y));
            x += cell.width + GAP;
            row = row.max(cell.height);
        }
        let sheet =
            cairo::ImageSurface::create(cairo::Format::ARgb32, columns_width, y + row + GAP)
                .unwrap();
        {
            let cairo = cairo::Context::new(&sheet).unwrap();
            cairo.set_source_rgb(0.30, 0.32, 0.36);
            cairo.paint().unwrap();
            for (cell, (x, y)) in cells.iter().zip(places) {
                let (x, y) = (f64::from(x), f64::from(y));
                match &cell.backdrop {
                    Some(stops) => {
                        cairo
                            .set_source_surface(gradient(cell.width, cell.height, stops), x, y)
                            .unwrap();
                    }
                    None => cairo.set_source_rgb(0.0, 0.0, 0.0),
                }
                cairo.rectangle(x, y, f64::from(cell.width), f64::from(cell.height));
                cairo.fill().unwrap();
                for layer in &cell.layers {
                    cairo
                        .set_source_surface(pixbuf_surface(layer), x, y)
                        .unwrap();
                    cairo.paint().unwrap();
                }
            }
        }
        surface_pixbuf(sheet)
            .savev(dir.join(name), "png", &[])
            .unwrap();
    };

    let mut index = String::new();
    for (model_name, model) in [("plus", &PLUS), ("plus-xl", &PLUS_XL)] {
        let side = model.key_px as i32;
        let last_zone = model.zone_numbers().last().unwrap();
        for (backdrop_name, stops) in backdrops {
            let key_art = artwork(format!("key-{backdrop_name}"), side, side, stops);
            let key_art = key_art.as_deref();
            let backdrop = stops.map(<[_]>::to_vec);
            let mut cells = Vec::new();
            let mut names = Vec::new();
            let mut key = |name: String, image: Pixbuf| {
                names.push(name);
                cells.push(Cell {
                    width: side,
                    height: side,
                    backdrop: backdrop.clone(),
                    layers: vec![image],
                });
            };
            for (name, action) in &actions {
                let icon = BindingIcon::for_action(action);
                let caption = crate::binding_editor::action_caption(action);
                let image = compose_key_image_over_for(model, icon, &caption, None, key_art)
                    .unwrap()
                    .expect("an icon key");
                key((*name).to_owned(), image);
            }
            for (name, alignment) in [
                ("bottom-text", VerticalAlignment::Bottom),
                ("top-text", VerticalAlignment::Top),
            ] {
                let text = ButtonText {
                    text: "Play".into(),
                    vertical_alignment: alignment,
                    ..ButtonText::default()
                };
                let image = compose_key_image_over_for(
                    model,
                    BindingIcon::NextTrack,
                    "Media Next",
                    Some(&text),
                    key_art,
                )
                .unwrap()
                .expect("room beside the text");
                key(name.to_owned(), image);
            }
            let image = compose_key_image_over_for(
                model,
                BindingIcon::MissingFile,
                "Missing file",
                None,
                key_art,
            )
            .unwrap()
            .expect("the missing-file key");
            key("missing-file".into(), image);
            for (name, value) in [
                ("live-clock", InfoSource::Clock.placeholder()),
                (
                    "live-muted-volume",
                    InfoSource::Volume.parse("Volume: 0.50 [MUTED]").unwrap(),
                ),
            ] {
                let image = crate::info_render::compose_info_image_for(
                    model,
                    &value,
                    key_art,
                    Duration::ZERO,
                )
                .unwrap();
                key(name.to_owned(), image);
            }
            write_sheet(
                format!("keys-{model_name}-{backdrop_name}.png"),
                &cells,
                5 * (side + 10) + 10,
            );
            index.push_str(&format!(
                "keys-{model_name}-{backdrop_name}.png (5 per row): {}\n",
                names.join(", ")
            ));

            // Touch sections: 200x100 each, merged ones at their width.
            let single_art = artwork(format!("zone-{backdrop_name}"), 200, 100, stops);
            let single_art = single_art.as_deref();
            let mut cells = Vec::new();
            let mut names = Vec::new();
            let mut section = |name: String, width: i32, layers: Vec<Pixbuf>| {
                names.push(name);
                cells.push(Cell {
                    width,
                    height: 100,
                    backdrop: backdrop.clone(),
                    layers,
                });
            };
            let indicators = |zone: u8, edges: (bool, bool)| {
                crate::image_output::compose_touchscreen_span_for(
                    model,
                    SectionSpan::single(zone),
                    None,
                    None,
                    edges,
                    Duration::ZERO,
                )
                .unwrap()
            };
            for (name, action) in &actions {
                let icon = BindingIcon::for_action(action);
                let caption = crate::binding_editor::action_caption(action);
                let image = compose_span_image_for(
                    model,
                    SectionSpan::single(2),
                    icon,
                    &caption,
                    false,
                    false,
                )
                .unwrap();
                section((*name).to_owned(), 200, vec![image]);
            }
            let page = |previous: bool, zone: u8, icon, caption: &str| {
                let edges = (previous, !previous);
                let image = compose_span_image_for(
                    model,
                    SectionSpan::single(zone),
                    icon,
                    caption,
                    edges.0,
                    edges.1,
                )
                .unwrap();
                vec![image, indicators(zone, edges)]
            };
            section(
                "indicator-left".into(),
                200,
                page(true, 1, BindingIcon::GoToPage, "Go to page: Studio"),
            );
            section(
                "indicator-right".into(),
                200,
                page(false, last_zone, BindingIcon::Mute, "Media Mute Mute Mute"),
            );
            let merged = SectionSpan { first: 2, last: 3 };
            for (name, icon, caption) in [
                ("merged-timer", BindingIcon::Timer, "Timer 5 min"),
                (
                    "merged-long",
                    BindingIcon::ObsScene,
                    "OBS scene: Camera with a long name that needs two lines",
                ),
            ] {
                let image =
                    compose_span_image_for(model, merged, icon, caption, false, false).unwrap();
                section(name.into(), 400, vec![image]);
            }
            for (name, value) in [
                ("live-clock", InfoSource::Clock.placeholder()),
                (
                    "live-muted-volume",
                    InfoSource::Volume.parse("Volume: 0.50 [MUTED]").unwrap(),
                ),
                (
                    "live-volume",
                    InfoSource::Volume.parse("Volume: 0.50").unwrap(),
                ),
            ] {
                let image = crate::info_render::compose_span_image_for(
                    model,
                    SectionSpan::single(2),
                    &value,
                    single_art,
                    (false, false),
                    Duration::ZERO,
                )
                .unwrap();
                section(name.to_owned(), 200, vec![image]);
            }
            let image = compose_span_image_for(
                model,
                SectionSpan::single(2),
                BindingIcon::MissingFile,
                "Missing file",
                false,
                false,
            )
            .unwrap();
            section("missing-file".into(), 200, vec![image]);
            write_sheet(
                format!("sections-{model_name}-{backdrop_name}.png"),
                &cells,
                2 * 210 + 10,
            );
            index.push_str(&format!(
                "sections-{model_name}-{backdrop_name}.png (two 200x100 per row, merged alone): {}\n",
                names.join(", ")
            ));
        }
    }

    // Live information: the five sources in their states, as keys, as 200x100
    // sections (page indicators painted over two of them) and as merged
    // 400x100 sections, on black and over artwork.
    let states = crate::info_render::fixtures::live_states();
    for (model_name, model) in [("plus", &PLUS), ("plus-xl", &PLUS_XL)] {
        let side = model.key_px as i32;
        for (backdrop_name, stops) in backdrops {
            let backdrop = stops.map(<[_]>::to_vec);
            let key_art = artwork(format!("live-key-{backdrop_name}"), side, side, stops);
            let cells: Vec<Cell> = states
                .iter()
                .map(|(_, value)| Cell {
                    width: side,
                    height: side,
                    backdrop: backdrop.clone(),
                    layers: vec![crate::info_render::compose_info_image_for(
                        model,
                        value,
                        key_art.as_deref(),
                        Duration::ZERO,
                    )
                    .unwrap()],
                })
                .collect();
            write_sheet(
                format!("live-info-keys-{model_name}-{backdrop_name}.png"),
                &cells,
                4 * (side + 10) + 10,
            );
            index.push_str(&format!(
                "live-info-keys-{model_name}-{backdrop_name}.png (4 per row): {}\n",
                states
                    .iter()
                    .map(|(name, _)| *name)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    for (backdrop_name, stops) in backdrops {
        let backdrop = stops.map(<[_]>::to_vec);
        let single_art = artwork(format!("live-zone-{backdrop_name}"), 200, 100, stops);
        let merged_art = artwork(format!("live-merged-{backdrop_name}"), 400, 100, stops);
        let cell = |width: i32, layers: Vec<Pixbuf>| Cell {
            width,
            height: 100,
            backdrop: backdrop.clone(),
            layers,
        };
        let section = |span: SectionSpan,
                       value: &InfoValue,
                       art: Option<&std::path::Path>,
                       edges: (bool, bool)| {
            crate::info_render::compose_span_image_for(
                &PLUS,
                span,
                value,
                art,
                edges,
                Duration::ZERO,
            )
            .unwrap()
        };
        let mut cells = Vec::new();
        let mut names = Vec::new();
        for (name, value) in &states {
            names.push((*name).to_owned());
            cells.push(cell(
                200,
                vec![section(
                    SectionSpan::single(2),
                    value,
                    single_art.as_deref(),
                    (false, false),
                )],
            ));
        }
        for (name, value, edges) in [
            ("volume-50", &states[0].1, (true, false)),
            ("now-playing-long", &states[6].1, (false, true)),
        ] {
            let zone = if edges.0 { 1 } else { 4 };
            names.push(format!("{name} with an indicator"));
            cells.push(cell(
                200,
                vec![
                    section(
                        SectionSpan::single(zone),
                        value,
                        single_art.as_deref(),
                        edges,
                    ),
                    crate::image_output::compose_touchscreen_span_for(
                        &PLUS,
                        SectionSpan::single(zone),
                        None,
                        None,
                        edges,
                        Duration::ZERO,
                    )
                    .unwrap(),
                ],
            ));
        }
        for (name, value) in &states {
            names.push(format!("{name} merged"));
            cells.push(cell(
                400,
                vec![section(
                    SectionSpan { first: 2, last: 3 },
                    value,
                    merged_art.as_deref(),
                    (false, false),
                )],
            ));
        }
        write_sheet(
            format!("live-info-sections-plus-{backdrop_name}.png"),
            &cells,
            2 * 210 + 10,
        );
        index.push_str(&format!(
            "live-info-sections-plus-{backdrop_name}.png (two 200x100 per row, merged alone): {}\n",
            names.join(", ")
        ));
    }

    // The other readings with a glyph, as keys and sections, on black and
    // over vivid artwork.
    let others = crate::info_render::fixtures::other_states();
    for (backdrop_name, stops) in [backdrops[0], backdrops[2]] {
        let backdrop = stops.map(<[_]>::to_vec);
        let key_art = artwork(format!("other-key-{backdrop_name}"), 120, 120, stops);
        let zone_art = artwork(format!("other-zone-{backdrop_name}"), 200, 100, stops);
        let mut cells = Vec::new();
        for (_, value) in &others {
            let image = crate::info_render::compose_info_image_for(
                &PLUS,
                value,
                key_art.as_deref(),
                Duration::ZERO,
            )
            .unwrap();
            cells.push(Cell {
                width: 120,
                height: 120,
                backdrop: backdrop.clone(),
                layers: vec![image],
            });
        }
        for (_, value) in &others {
            let image = crate::info_render::compose_span_image_for(
                &PLUS,
                SectionSpan::single(2),
                value,
                zone_art.as_deref(),
                (false, false),
                Duration::ZERO,
            )
            .unwrap();
            cells.push(Cell {
                width: 200,
                height: 100,
                backdrop: backdrop.clone(),
                layers: vec![image],
            });
        }
        write_sheet(
            format!("live-info-other-plus-{backdrop_name}.png"),
            &cells,
            3 * 130 + 10,
        );
        index.push_str(&format!(
            "live-info-other-plus-{backdrop_name}.png (keys, then sections): {}\n",
            others
                .iter()
                .map(|(name, _)| *name)
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    std::fs::write(dir.join("index.txt"), index).unwrap();
    std::fs::remove_dir_all(&scratch).unwrap();
}

/// A fingerprint of a picture painted on a transparent 32 px canvas: every
/// byte of its premultiplied pixels.
fn small_render_hash(icon: BindingIcon, size: f64, outlined: bool) -> u64 {
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 32, 32).unwrap();
    {
        let context = cairo::Context::new(&surface).unwrap();
        let ink = (0.52, 0.87, 0.92, 1.0);
        if outlined {
            paint_outlined(&context, icon, (16.0, 16.0), size, ink).unwrap();
        } else {
            paint(&context, icon, (16.0, 16.0), size, ink).unwrap();
        }
    }
    let data = surface.data().unwrap();
    data.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// What every icon painted below 24 px looked like before the realistic
/// pictures came: its fingerprints at 16 px, 11 px, 20 px and, over its soft
/// shadow, 16 px again, taken from the line glyphs at that commit.
const LINE_ART_HASHES: [(&str, [u64; 4]); 60] = [
    (
        "none",
        [
            0x5353d94dec89afe9,
            0xe97406fb81410215,
            0xb88d0c2d21e461d8,
            0x862778c22b27dd91,
        ],
    ),
    (
        "go-to-page",
        [
            0xb37a34a071f9e175,
            0x026b1a09453e2310,
            0x33231c4a3737ea19,
            0x3f9b82b11efbc1cc,
        ],
    ),
    (
        "next-page",
        [
            0x01e483f67c5604fc,
            0x9e6e51f9a73b754f,
            0x750095972e52d5fd,
            0x30f0d43689008aad,
        ],
    ),
    (
        "previous-page",
        [
            0x1ea797a4523c7c3c,
            0x50c5fc2523a14916,
            0x6b605ae3a21c0d99,
            0xb3cf8e32385e147b,
        ],
    ),
    (
        "folder",
        [
            0x259a80ff9caab427,
            0x248e9053de253cbe,
            0xd654df774566c5cb,
            0x8d1f2be244733163,
        ],
    ),
    (
        "parent-folder",
        [
            0xe389006749f59d8d,
            0xe246d2282b574ab3,
            0x64c3d133f337ab67,
            0xfbb9ea3c1789c268,
        ],
    ),
    (
        "command",
        [
            0x651393aae3836f67,
            0xf6f1dac6687fdff0,
            0x6b8d21f0fcab07eb,
            0x2519f7e0c1fe3947,
        ],
    ),
    (
        "application",
        [
            0x84557aa1de387f53,
            0x3654843d6f49692e,
            0x75c0fec83bf66aad,
            0xc8a985175ffdce83,
        ],
    ),
    (
        "shortcut",
        [
            0xedb4afedde9ab39b,
            0x5ae9ff8302e98247,
            0x3ee4583b6cd926ae,
            0xfdac2d19b409f8a0,
        ],
    ),
    (
        "named-event",
        [
            0x351429fb42f5a1a4,
            0x6ee6b780dee6d80e,
            0xc8827e1cec186a41,
            0x428a86548db42a7f,
        ],
    ),
    (
        "play-sound",
        [
            0x7c80c19a411468f7,
            0xca1f37a651a75fc9,
            0x4549f0228140b59b,
            0xd59f1f5de219ab4c,
        ],
    ),
    (
        "play-pause",
        [
            0x2bfc982a2d1e2c3c,
            0x20cd152e1cb3c10c,
            0x054cb67d12ac6435,
            0x8903201697668485,
        ],
    ),
    (
        "pause",
        [
            0x992231c38fadcd95,
            0x363090cebbdad173,
            0xf451e531281abbdb,
            0x19f5770b5401ccb4,
        ],
    ),
    (
        "stop",
        [
            0x3c9a54210853ae54,
            0x7681f6493149539d,
            0x7b49dbb61d78d7e7,
            0xd32ef5b2936e6d60,
        ],
    ),
    (
        "next-track",
        [
            0x53fa744b3ce9596d,
            0x5b7f6fcb5867ec0d,
            0x6172015a05b66cd5,
            0xf0ad4b4aec7b8463,
        ],
    ),
    (
        "previous-track",
        [
            0x9bcc6b8a692fd169,
            0xaa7d9bd157330931,
            0xd652e9364913ded9,
            0x3789c082400b99d1,
        ],
    ),
    (
        "volume-up",
        [
            0xebd4420174c65e79,
            0xc8ffde6c38b99f35,
            0xd97df03a697d56c8,
            0x66e3182b5d7f89ed,
        ],
    ),
    (
        "volume-down",
        [
            0x7c31f3526667234d,
            0xf3f9a15669d8f5a1,
            0x691e08ef91c4aff8,
            0x751be77843f83f3d,
        ],
    ),
    (
        "mute",
        [
            0x85abb21d5cd74125,
            0x69a27cbe34cbfb51,
            0x6a62d0d27499eaea,
            0xae0f94ee72709a71,
        ],
    ),
    (
        "audio-output",
        [
            0xf45d9b2f07bbd23d,
            0xc82a30c7927872d9,
            0x5c9994e9df79fb69,
            0xd5ee1e07e4596435,
        ],
    ),
    (
        "audio-input",
        [
            0x63c34917ceae5015,
            0xe65a7848c5d2ce0f,
            0x50ff0375dc902771,
            0x432147647afd8a92,
        ],
    ),
    (
        "input-volume-up",
        [
            0x6ee0a2a5c44ee877,
            0xca792eaaa9026c3a,
            0x0dd4cf56f1f4a265,
            0xc7f4f2fce94db5d2,
        ],
    ),
    (
        "input-volume-down",
        [
            0x4751af2ba38050e7,
            0x53a4e6384c861bd7,
            0xf73e107dcdcbda35,
            0x024a12363c6ec645,
        ],
    ),
    (
        "input-mute",
        [
            0xc9271910019df084,
            0x7dff72987f7272d3,
            0x2acd97a67517a947,
            0x61d4ca8a41110787,
        ],
    ),
    (
        "scroll",
        [
            0xe4110842564622b2,
            0x37caffd2f49ec742,
            0x58714787351007e4,
            0x17dcb56bc8aa4526,
        ],
    ),
    (
        "text",
        [
            0x149628f79e9ae460,
            0x28c96ca820a1bb4d,
            0x163a99c1372ae4d9,
            0x46c720481a13d903,
        ],
    ),
    (
        "open-file",
        [
            0xc82bb8b03dc4832b,
            0x2c4607a815d8f120,
            0x6ef6c5b685e273d0,
            0x638f115e9850acab,
        ],
    ),
    (
        "website",
        [
            0x1dc63c3daefbf3b4,
            0xc8ba3eea60b38245,
            0x3f783650d96cc553,
            0xf76478cf5f72bceb,
        ],
    ),
    (
        "close-application",
        [
            0xf46f6ee81cd0cdfd,
            0x48e10873529298cd,
            0x046c4b97d774bd37,
            0x163c5dfcec8650cd,
        ],
    ),
    (
        "toggle",
        [
            0x0b9424aba36efab6,
            0x777a3a3c48658198,
            0x8cdd4497e970ec44,
            0x25e9f0dfa14ab489,
        ],
    ),
    (
        "timer",
        [
            0xb661a66ace02a0e1,
            0xe210eca324b1ef19,
            0xb8c709d0bc6fd0ee,
            0xb9c097f4ef5c723e,
        ],
    ),
    (
        "cancel-timer",
        [
            0xc127d454d7ea4731,
            0xfc8d6d99211e0584,
            0x6055a793765b2158,
            0xe85efc70153c05d5,
        ],
    ),
    (
        "brightness",
        [
            0xed095a5da2140205,
            0x61c2d4d8dbb0eaf9,
            0xdf6c869f65db532e,
            0x409c20dddb7c8f10,
        ],
    ),
    (
        "sleep",
        [
            0x58a7cf64c3851e1d,
            0xba82fa836acc3811,
            0x70a5a566a2cd588d,
            0x832f583351794018,
        ],
    ),
    (
        "obs-scene",
        [
            0x6cf4936b8b0596cb,
            0xf87d806d4267d991,
            0x39e9e2ee3bf75070,
            0x4d89841e51c02a14,
        ],
    ),
    (
        "record",
        [
            0x7348ad157c8baa2a,
            0x177d9f06f4fc3b6a,
            0x3223ed9bc48aead4,
            0xf31751e571a9ef22,
        ],
    ),
    (
        "stream",
        [
            0xd4494ce9c6dab4d1,
            0x14dc16d36dbffd23,
            0xfa37f83db9fb12ac,
            0x5f5fd4dbf9713800,
        ],
    ),
    (
        "microphone-mute",
        [
            0xadda23c619550eb7,
            0xdf538996849943bf,
            0x17392dcf6c9951b7,
            0x70fd4504fdafe6a9,
        ],
    ),
    (
        "visibility",
        [
            0x7e69b46155747b5b,
            0x7e0231e0eb9b3363,
            0x840bf7c7fbac882f,
            0x6e2debfd7fad72d4,
        ],
    ),
    (
        "swipe-left",
        [
            0x91d82a3024c35b3d,
            0x6c97dce207338fc7,
            0x31c30c3e39f39d44,
            0xa777606b17303d38,
        ],
    ),
    (
        "swipe-right",
        [
            0xa28d7e5cbd9cec07,
            0x720cfebd4a08e015,
            0xb73034facb1178f2,
            0x4e77667f5da37dfb,
        ],
    ),
    (
        "tap",
        [
            0xa89ac06b502f69a2,
            0xa65fc7c281450869,
            0x4cedd5a269a19246,
            0x6833a13659026998,
        ],
    ),
    (
        "hold",
        [
            0x64f7ed5ab2e63fde,
            0xe36032a8881f5a2e,
            0xb8a49080068c50ff,
            0xee65e6baab0df090,
        ],
    ),
    (
        "volume",
        [
            0x20f942a5711f5675,
            0x31ba93ff25d4043c,
            0x03dfa51db41ae42f,
            0x068cc88b87f9ed25,
        ],
    ),
    (
        "cloud",
        [
            0x9d0cb2185b32fb2f,
            0xbc74cfba18a818d1,
            0xc4d35b88af330e45,
            0x88284c24309fa5a0,
        ],
    ),
    (
        "partly-cloudy",
        [
            0x805eae5fc15be879,
            0x969c1e8fc6b76365,
            0x5c7bba89268b159a,
            0xc33c0163232b118d,
        ],
    ),
    (
        "rain",
        [
            0xd91d5ca49a5fd40d,
            0x8080399bfa3fe1d6,
            0x2994ceb8d8b2f006,
            0x1bfe723101d47b2f,
        ],
    ),
    (
        "snow",
        [
            0x50e95241eda1e1b1,
            0x19c736cbf65808dc,
            0xefb4d196f8d5d307,
            0xd9d56084e8e403b1,
        ],
    ),
    (
        "storm",
        [
            0xb58bebcb8b3fea82,
            0x8a215ad7cd71060f,
            0x09a2574798163abb,
            0x57859f501ca5d269,
        ],
    ),
    (
        "fog",
        [
            0x36e910c5a394f6ed,
            0xf9302be4d2b455fe,
            0xb9f207f496372ebb,
            0x5b5749bbef291fb2,
        ],
    ),
    (
        "cpu",
        [
            0xf2b9fae1a47ee2dc,
            0x96c3aa7bd85a16e0,
            0xe16b32bb378bfa91,
            0x45a3da47fbd4fa86,
        ],
    ),
    (
        "memory",
        [
            0xcabf4a9adb715b34,
            0xc4d8bb2d565b596b,
            0x59a6298039a732a4,
            0x1f4669b80459a606,
        ],
    ),
    (
        "temperature",
        [
            0x13074890dda5343a,
            0xef7c19be5a41cd74,
            0xe00e8bafb199102c,
            0x4629382b3d35cb09,
        ],
    ),
    (
        "play",
        [
            0xe9f79a51443b4914,
            0xfb555d82af745aff,
            0xbec8996057a0a852,
            0x48b3ac9468d487c3,
        ],
    ),
    (
        "media-idle",
        [
            0xaf5e729f55439062,
            0xc672e72aef21a1b6,
            0x2cf1bf4beeba835c,
            0xaa580947d42596f4,
        ],
    ),
    (
        "more",
        [
            0xc83f072619cd4dd2,
            0x0bf7226ba77858ee,
            0xb19ef0490fc7e084,
            0xef7fb9dbc0006266,
        ],
    ),
    (
        "multi",
        [
            0x4e732b9045c06384,
            0xe3543a3169a50ca2,
            0x8ba509fd21036054,
            0xb54d39571fe94246,
        ],
    ),
    (
        "plugin",
        [
            0x92e78b407f290edc,
            0x70fb12d79e5223c5,
            0x1e356da1590b895e,
            0xd08cde564d26de80,
        ],
    ),
    (
        "missing-file",
        [
            0x6ac1d9a2344094fe,
            0x95ba69f0b06a0af6,
            0x12ecde05d851da6d,
            0x2753773e0758b065,
        ],
    ),
    (
        "generic",
        [
            0xa5ab4d0f73ccd689,
            0xdf95cbbf9c1cfec7,
            0x39b63bebc4fc96a8,
            0xee9400c731432312,
        ],
    ),
];

#[test]
fn small_pictures_stay_the_two_tone_line_glyphs_byte_for_byte() {
    assert_eq!(LINE_ART_HASHES.len(), BindingIcon::ALL.len());
    for (icon, (id, expected)) in BindingIcon::ALL.into_iter().zip(LINE_ART_HASHES) {
        assert_eq!(icon.id(), id);
        let actual = [
            small_render_hash(icon, 16.0, false),
            small_render_hash(icon, 11.0, false),
            small_render_hash(icon, 20.0, false),
            small_render_hash(icon, 16.0, true),
        ];
        assert_eq!(
            actual, expected,
            "{id}: menus (16 px), badges (11 px) and dials (20 px) keep their line glyphs"
        );
    }
}
