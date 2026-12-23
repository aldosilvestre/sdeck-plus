use super::*;
use gtk::glib::translate::IntoGlib;

impl FeatureEditor {
    /// Every action label the editor offers for its control, category by category.
    pub(crate) fn offered(&self) -> Vec<&'static str> {
        (0..5)
            .flat_map(|category| self.choices_in(category).map(Choice::label))
            .collect()
    }

    /// The labels of the OBS category, as its Action dropdown lists them.
    pub(crate) fn offered_in_obs(&self) -> Vec<&'static str> {
        self.choices_in(Choice::ObsMute.category())
            .map(Choice::label)
            .collect()
    }

    /// Picks `label` like the user: its category in the Category dropdown, then it in Action.
    pub(crate) fn choose_label(&self, label: &str) {
        let choice = Choice::ALL
            .into_iter()
            .find(|choice| choice.label() == label)
            .unwrap_or_else(|| panic!("no action labelled {label}"));
        self.category.set_selected(choice.category());
        let index = self
            .choices()
            .position(|offered| offered == choice)
            .unwrap_or_else(|| panic!("{label} is not offered here"));
        self.action.set_selected(index as u32);
    }

    /// Types `text` in the numeric field (the step of a volume action).
    pub(crate) fn set_step(&self, text: &str) {
        self.number.set_text(text);
    }

    pub(crate) fn step_text(&self) -> String {
        self.number.text().to_string()
    }

    pub(crate) fn step_visible(&self) -> bool {
        self.number_row.is_visible()
    }

    /// Whether the plain "name" entry is shown (the OBS actions pick their source instead).
    pub(crate) fn typed_name_visible(&self) -> bool {
        self.first_row.is_visible()
    }

    /// The Type text field's buffer.
    pub(crate) fn text_buffer(&self) -> gtk::TextBuffer {
        self.text.buffer()
    }

    /// The Insert key buttons under the Type text field, in order.
    pub(crate) fn text_key_buttons(&self) -> Vec<gtk::Button> {
        self.text_keys.clone()
    }

    /// The "Types: ..." line under the Type text field.
    pub(crate) fn text_preview(&self) -> Label {
        self.text_preview.clone()
    }

    /// Give the audio device picker on screen two devices to choose from, once the host's
    /// discovery it starts has answered.
    pub(crate) fn offer_audio_devices(&self) {
        use sdeck_plus::desktop_actions::audio_output::AudioOutput;
        for picker in [&self.audio_output, &self.audio_input] {
            if picker.root().is_mapped() {
                picker.wait_until_loaded();
                picker.set_outputs(
                    ["speakers", "headphones"]
                        .map(|name| AudioOutput {
                            name: name.into(),
                            description: name.into(),
                        })
                        .into(),
                );
            }
        }
    }

    /// Lists the output device `name` and picks it in the dropdown, as a user does.
    pub(crate) fn choose_audio_output(&self, name: &str) {
        use sdeck_plus::desktop_actions::audio_output::AudioOutput;
        self.audio_output.wait_until_loaded();
        self.audio_output.set_outputs(vec![AudioOutput {
            name: name.into(),
            description: name.into(),
        }]);
        self.audio_output.pick(1);
    }

    pub(crate) fn wait_for_audio_outputs(&self) {
        self.audio_output.wait_until_loaded();
    }

    pub(crate) fn select_audio_rotation(&self) {
        self.audio_output.select_rotation();
    }

    pub(crate) fn assert_audio_output_choices(&self) {
        use sdeck_plus::desktop_actions::audio_output::AudioOutput;
        let selected = FeatureAction::Desktop(DesktopAction::SetAudioOutput {
            name: "speakers".into(),
        });
        self.populate(&selected);
        self.audio_output.set_outputs(vec![
            AudioOutput {
                name: "headphones".into(),
                description: "USB headphones".into(),
            },
            AudioOutput {
                name: "speakers".into(),
                description: "Monitor speakers".into(),
            },
        ]);
        assert_eq!(self.parse().unwrap(), selected);
        // A disconnected saved device remains selected rather than silently changing targets.
        self.audio_output.set_outputs(Vec::new());
        assert_eq!(self.parse().unwrap(), selected);
        self.select_audio_rotation();
        let rotation = FeatureAction::Desktop(DesktopAction::CycleAudioOutput);
        assert_eq!(self.parse().unwrap(), rotation);
        self.audio_output.set_outputs(vec![AudioOutput {
            name: "headphones".into(),
            description: "USB headphones".into(),
        }]);
        assert_eq!(
            self.parse().unwrap(),
            rotation,
            "refresh must retain rotation"
        );
        self.audio_output.select(Some("headphones"));
        assert_eq!(
            self.parse().unwrap(),
            FeatureAction::Desktop(DesktopAction::SetAudioOutput {
                name: "headphones".into(),
            })
        );
    }

    /// Input device picker: same rules as the output picker, with its own device list.
    pub(crate) fn assert_audio_input_choices(&self) {
        use sdeck_plus::desktop_actions::audio_output::AudioOutput;
        let selected = FeatureAction::Desktop(DesktopAction::SetAudioInput {
            name: "usb_mic".into(),
        });
        self.populate(&selected);
        assert!(self.audio_input.root().is_visible());
        assert!(!self.audio_output.root().is_visible());
        self.audio_input.set_outputs(vec![
            AudioOutput {
                name: "builtin_mic".into(),
                description: "Built-in microphone".into(),
            },
            AudioOutput {
                name: "usb_mic".into(),
                description: "USB microphone".into(),
            },
        ]);
        assert_eq!(self.parse().unwrap(), selected);
        // A disconnected saved device stays selected.
        self.audio_input.set_outputs(Vec::new());
        assert_eq!(self.parse().unwrap(), selected);
        self.audio_input.select_rotation();
        let rotation = FeatureAction::Desktop(DesktopAction::CycleAudioInput);
        assert_eq!(self.parse().unwrap(), rotation);
        self.audio_input.select(Some("builtin_mic"));
        assert_eq!(
            self.parse().unwrap(),
            FeatureAction::Desktop(DesktopAction::SetAudioInput {
                name: "builtin_mic".into(),
            })
        );
        // The output picker is unaffected by input choices.
        self.populate(&FeatureAction::Desktop(DesktopAction::CycleAudioOutput));
        assert!(self.audio_output.root().is_visible());
        assert!(!self.audio_input.root().is_visible());
    }

    /// Input volume step: shown for both input volume actions, defaults to 5 and is
    /// always stored explicitly (there is no legacy shape for it).
    pub(crate) fn assert_input_volume_step_field(&self) {
        for choice in [Choice::InputVolumeUp, Choice::InputVolumeDown] {
            self.reset();
            self.category.set_selected(choice.category());
            self.refresh_choices();
            let index = self.choices().position(|value| value == choice).unwrap();
            self.action.set_selected(index as u32);
            assert!(self.number_row.is_visible(), "{choice:?}");
            assert_eq!(self.number_label.text(), "Step (percent, 1–100)");
            assert_eq!(self.number.text(), "5");
        }
        let step = |direction, percent| {
            FeatureAction::Desktop(DesktopAction::InputVolumeStep { direction, percent })
        };
        self.populate(&step(VolumeDirection::Up, 5));
        assert_eq!(self.parse().unwrap(), step(VolumeDirection::Up, 5));
        self.number.set_text("12");
        assert_eq!(self.parse().unwrap(), step(VolumeDirection::Up, 12));
        self.populate(&step(VolumeDirection::Down, 33));
        assert_eq!(self.number.text(), "33");
        assert_eq!(self.parse().unwrap(), step(VolumeDirection::Down, 33));
        for text in ["0", "101", "abc", ""] {
            self.number.set_text(text);
            assert!(self.parse().is_err(), "{text:?}");
        }
        self.populate(&FeatureAction::Desktop(DesktopAction::ToggleInputMute));
        assert!(!self.number_row.is_visible());
        self.reset();
        assert!(!self.number_row.is_visible());
    }

    /// OBS input volume: the audio source (chosen from OBS's, not typed) plus a dB step
    /// (default 2), validated by the action.
    pub(crate) fn assert_obs_input_volume_step_field(&self) {
        for choice in [Choice::ObsInputVolumeUp, Choice::ObsInputVolumeDown] {
            self.reset();
            self.category.set_selected(choice.category());
            self.refresh_choices();
            let index = self.choices().position(|value| value == choice).unwrap();
            self.action.set_selected(index as u32);
            assert!(self.obs_source.row().is_visible() && self.number_row.is_visible());
            assert!(!self.first_row.is_visible(), "the source is not typed");
            assert_eq!(self.number_label.text(), "Step (dB, 1–20)");
            assert_eq!(self.number.text(), "2", "{choice:?}");
            self.obs_source.choose("Mic");
            assert!(matches!(
                self.parse().unwrap(),
                FeatureAction::Obs(ObsAction::InputVolume { db: 2, .. })
            ));
        }
        self.number.set_text("20");
        assert!(self.parse().is_ok());
        for text in ["0", "21", "abc", ""] {
            self.number.set_text(text);
            assert!(self.parse().is_err(), "{text:?}");
        }
        self.obs_source.choose("");
        self.number.set_text("2");
        assert_eq!(
            self.parse().unwrap_err(),
            "Choose an OBS audio source.",
            "an input is required"
        );
        // Leaving a stepped action restores the shared entry's neutral default.
        self.populate(&FeatureAction::Obs(ObsAction::ToggleMute("Mic".into())));
        assert!(!self.number_row.is_visible());
        assert!(self.obs_source.row().is_visible());
        self.populate(&FeatureAction::Timer { seconds: 90 });
        assert!(!self.obs_source.row().is_visible());
        assert_eq!(self.number.text(), "90");
        self.reset();
        assert!(!self.number_row.is_visible());
    }

    /// OBS actions of Elgato's plugin: each is offered in the OBS category, shows only its own
    /// fields, builds exactly its action, and the playback dropdown follows `ObsMediaCommand::ALL`.
    pub(crate) fn assert_obs_parity_fields(&self) {
        let offered = self.offered();
        let labels = [
            (Choice::ObsToggleReplayBuffer, "Toggle replay buffer"),
            (Choice::ObsStartReplayBuffer, "Start replay buffer"),
            (Choice::ObsStopReplayBuffer, "Stop replay buffer"),
            (Choice::ObsSaveReplay, "Save replay"),
            (Choice::SceneCollection, "Switch scene collection"),
            (Choice::ObsMedia, "Control media source"),
            (Choice::StudioMode, "Toggle studio mode"),
            (Choice::PreviewScene, "Set preview scene"),
            (Choice::TransitionToProgram, "Transition to program"),
            (Choice::ObsFilter, "Toggle source filter"),
            (Choice::ObsScreenshot, "Take screenshot"),
            (Choice::ObsTransition, "Set scene transition"),
            (Choice::ChapterMarker, "Add chapter marker"),
        ];
        for (choice, label) in labels {
            assert_eq!(choice.label(), label);
            assert_eq!(choice.category(), 4, "{label} belongs to the OBS category");
            assert!(offered.contains(&label), "{label} is offered");
            assert!(!choice.description().is_empty(), "{label} is described");
        }
        // Given each choice and the fields it asks for, when parsed, then exactly its action.
        let media = |command| ObsAction::Media {
            input: "Intro video".into(),
            command,
        };
        let cases = [
            (Choice::ObsToggleReplayBuffer, ObsAction::ToggleReplayBuffer),
            (Choice::ObsStartReplayBuffer, ObsAction::StartReplayBuffer),
            (Choice::ObsStopReplayBuffer, ObsAction::StopReplayBuffer),
            (Choice::ObsSaveReplay, ObsAction::SaveReplayBuffer),
            (
                Choice::SceneCollection,
                ObsAction::SceneCollection("Gaming".into()),
            ),
            (
                Choice::ObsMedia,
                ObsAction::Media {
                    input: "Gaming".into(),
                    command: ObsMediaCommand::PlayPause,
                },
            ),
            (Choice::StudioMode, ObsAction::ToggleStudioMode),
            (
                Choice::PreviewScene,
                ObsAction::PreviewScene("Gaming".into()),
            ),
            (Choice::TransitionToProgram, ObsAction::TransitionToProgram),
            (
                Choice::ObsFilter,
                ObsAction::ToggleFilter {
                    source: "Gaming".into(),
                    filter: "Blur".into(),
                },
            ),
            (Choice::ObsScreenshot, ObsAction::Screenshot),
            (
                Choice::ObsTransition,
                ObsAction::Transition("Gaming".into()),
            ),
            (Choice::ChapterMarker, ObsAction::ChapterMarker),
        ];
        for (choice, action) in cases {
            self.select_catalog_choice(choice);
            assert_eq!(self.choice(), Ok(choice));
            self.first.set_text("Gaming");
            self.second.set_text("Blur");
            assert_eq!(
                self.parse().unwrap(),
                FeatureAction::Obs(action),
                "{choice:?}"
            );
            // The playback dropdown is shown for Control media source only.
            assert_eq!(
                self.media_row.is_visible(),
                choice == Choice::ObsMedia,
                "{choice:?}"
            );
            // Picking it from the editor's own dropdowns reaches the same choice.
            self.reset();
            self.category.set_selected(choice.category());
            self.refresh_choices();
            let index = self.choices().position(|value| value == choice).unwrap();
            self.action.set_selected(index as u32);
            assert_eq!(self.choice(), Ok(choice));
        }
        // The dropdown lists the commands in `ObsMediaCommand::ALL` order.
        let listed: Vec<_> = (0..ObsMediaCommand::ALL.len())
            .map(|index| {
                self.media
                    .model()
                    .and_then(|model| model.item(index as u32))
                    .and_then(|item| item.downcast::<gtk::StringObject>().ok())
                    .map(|item| item.string().to_string())
                    .unwrap()
            })
            .collect();
        assert_eq!(
            listed,
            ["Play / pause", "Restart", "Stop", "Next", "Previous"]
        );
        for (index, command) in ObsMediaCommand::ALL.into_iter().enumerate() {
            let saved = FeatureAction::Obs(media(command));
            // Opening a saved action selects its command and shows only name + playback...
            self.populate(&saved);
            assert_eq!(self.choice(), Ok(Choice::ObsMedia));
            assert_eq!(self.media.selected(), index as u32, "{command:?}");
            assert_eq!(self.first.text(), "Intro video");
            assert!(self.first_row.is_visible() && self.media_row.is_visible());
            assert!(!self.second_row.is_visible() && !self.flag_row.is_visible());
            assert_eq!(self.parse().unwrap(), saved);
            // ...and picking another command in the dropdown changes the parsed action.
            let other = ObsMediaCommand::ALL[(index + 1) % ObsMediaCommand::ALL.len()];
            self.media
                .set_selected(((index + 1) % ObsMediaCommand::ALL.len()) as u32);
            assert_eq!(self.parse().unwrap(), FeatureAction::Obs(media(other)));
        }
        // A new draft starts on the first command, and leaving the choice hides the row.
        self.populate(&FeatureAction::Obs(media(ObsMediaCommand::Previous)));
        self.reset();
        assert_eq!(self.media.selected(), 0);
        assert!(!self.media_row.is_visible());
        self.populate(&FeatureAction::Obs(media(ObsMediaCommand::Stop)));
        self.populate(&FeatureAction::Obs(ObsAction::Scene("Main scene".into())));
        assert!(!self.media_row.is_visible());
        // Required names: an empty one is refused.
        for (choice, first, second) in [
            (Choice::SceneCollection, "", ""),
            (Choice::ObsMedia, "", ""),
            (Choice::PreviewScene, "", ""),
            (Choice::ObsTransition, "", ""),
            (Choice::ObsFilter, "", "Blur"),
            (Choice::ObsFilter, "Camera", ""),
        ] {
            self.select_catalog_choice(choice);
            self.first.set_text(first);
            self.second.set_text(second);
            assert!(self.parse().is_err(), "{choice:?} {first:?} {second:?}");
        }
        self.reset();
    }

    pub(crate) fn select_category(&self, category: u32) {
        self.reset();
        self.category.set_selected(category);
        self.refresh_choices();
    }

    pub(crate) fn assert_roundtrips(&self) {
        assert!(
            self.root.is_visible(),
            "extended action editor must be visible before checking its fields"
        );
        for action in examples() {
            self.populate(&action);
            assert_eq!(self.parse().unwrap(), action);
            // Rows in order: first, second, text, number, direction, media, flag.
            let expected = match action {
                FeatureAction::Desktop(DesktopAction::Text { .. }) => {
                    vec![false, false, true, false, false, false, true]
                }
                FeatureAction::Desktop(DesktopAction::ShortcutToggle { .. }) => {
                    vec![true, true, false, false, false, false, false]
                }
                FeatureAction::Desktop(DesktopAction::MouseScroll { .. }) => {
                    vec![false, false, false, true, true, false, false]
                }
                FeatureAction::Obs(ObsAction::SourceVisibility { .. }) => {
                    vec![true, true, false, false, false, false, true]
                }
                FeatureAction::Obs(ObsAction::ToggleFilter { .. }) => {
                    vec![true, true, false, false, false, false, false]
                }
                FeatureAction::Obs(ObsAction::Media { .. }) => {
                    vec![true, false, false, false, false, true, false]
                }
                FeatureAction::Desktop(
                    DesktopAction::Open { .. }
                    | DesktopAction::Website { .. }
                    | DesktopAction::CloseApplication { .. }
                    | DesktopAction::PlayAudio { .. },
                )
                | FeatureAction::Navigation(NavigationAction::OpenFolder(_))
                | FeatureAction::Obs(
                    ObsAction::Scene(_)
                    | ObsAction::SceneCollection(_)
                    | ObsAction::PreviewScene(_)
                    | ObsAction::Transition(_),
                ) => {
                    vec![true, false, false, false, false, false, false]
                }
                // The source comes from the OBS dropdown, not a typed name.
                FeatureAction::Obs(ObsAction::InputVolume { .. }) => {
                    vec![false, false, false, true, false, false, false]
                }
                FeatureAction::Desktop(DesktopAction::VolumeStep { .. })
                | FeatureAction::Desktop(DesktopAction::InputVolumeStep { .. })
                | FeatureAction::Desktop(DesktopAction::Media(
                    MediaCommand::VolumeUp | MediaCommand::VolumeDown,
                ))
                | FeatureAction::Timer { .. }
                | FeatureAction::Navigation(NavigationAction::GoToPage(_))
                | FeatureAction::Device(
                    DeviceAction::Brightness(_) | DeviceAction::AdjustBrightness(_),
                ) => vec![false, false, false, true, false, false, false],
                _ => vec![false; 7],
            };
            let visible: Vec<_> = [
                &self.first_row,
                &self.second_row,
                &self.text_row,
                &self.number_row,
                &self.direction_row,
                &self.media_row,
                &self.flag_row,
            ]
            .into_iter()
            .map(|row| row.is_visible())
            .collect();
            assert_eq!(visible, expected, "visible fields for {action:?}");
            assert_eq!(
                self.obs_source.row().is_visible(),
                matches!(
                    action,
                    FeatureAction::Obs(ObsAction::ToggleMute(_) | ObsAction::InputVolume { .. })
                ),
                "the OBS source dropdown for {action:?}"
            );
            assert_eq!(
                self.audio_output.root().is_visible(),
                matches!(
                    action,
                    FeatureAction::Desktop(
                        DesktopAction::SetAudioOutput { .. } | DesktopAction::CycleAudioOutput
                    )
                ),
            );
            assert_eq!(
                self.audio_input.root().is_visible(),
                matches!(
                    action,
                    FeatureAction::Desktop(
                        DesktopAction::SetAudioInput { .. } | DesktopAction::CycleAudioInput
                    )
                ),
            );
            assert_eq!(
                self.browse_file.is_visible(),
                matches!(self.choice().unwrap(), Choice::Open | Choice::PlayAudio)
            );
            assert_eq!(
                self.browse_folder.is_visible(),
                self.choice() == Ok(Choice::Open)
            );
            for (entry, label, row) in [
                (&self.first, &self.first_label, &self.first_row),
                (&self.second, &self.second_label, &self.second_row),
                (&self.number, &self.number_label, &self.number_row),
            ] {
                if row.is_visible() {
                    assert_eq!(label.mnemonic_widget().as_ref(), Some(entry.upcast_ref()));
                    assert!(!entry.placeholder_text().unwrap().is_empty());
                }
            }
        }
        self.populate(&FeatureAction::Timer { seconds: 5 });
        self.number.set_text("0");
        assert!(self.parse().is_err());
        self.number.set_text("not a number");
        assert!(self.parse().is_err());
        self.populate(&FeatureAction::Device(DeviceAction::Brightness(50)));
        self.number.set_text("101");
        assert!(self.parse().is_err());
        self.populate(&FeatureAction::Desktop(DesktopAction::Website {
            url: "https://example.com".into(),
        }));
        self.first.set_text("not a website");
        assert!(self.parse().is_err());
        self.reset();
        assert!(self.first.text().is_empty());
        assert!(self.second.text().is_empty());
        assert!(!self.flag.is_active());
        self.assert_picker_ownership();
    }

    /// Volume step field: shown only for the two volume actions, defaults to 5,
    /// rejects bad input and writes the legacy shape for the default.
    pub(crate) fn assert_volume_step_field(&self) {
        let up = FeatureAction::Desktop(DesktopAction::Media(MediaCommand::VolumeUp));
        let step =
            |direction, percent| FeatureAction::Desktop(DesktopAction::volume(direction, percent));
        for choice in [Choice::VolumeUp, Choice::VolumeDown] {
            self.reset();
            self.category.set_selected(choice.category());
            self.refresh_choices();
            let index = self.choices().position(|value| value == choice).unwrap();
            self.action.set_selected(index as u32);
            assert!(self.number_row.is_visible(), "{choice:?}");
            assert_eq!(self.number_label.text(), "Step (percent, 1–100)");
            assert_eq!(self.number.text(), "5");
            assert_eq!(self.number.placeholder_text().unwrap(), "5");
            assert!(!self.first_row.is_visible() && !self.direction_row.is_visible());
        }
        // The default parses to the legacy action.
        self.populate(&up);
        assert_eq!(self.number.text(), "5");
        assert_eq!(self.parse().unwrap(), up);
        // Valid custom steps are stored and shown again when re-opened.
        self.number.set_text("10");
        assert_eq!(self.parse().unwrap(), step(VolumeDirection::Up, 10));
        for (direction, percent) in [(VolumeDirection::Down, 1), (VolumeDirection::Up, 100)] {
            let saved = step(direction, percent);
            self.populate(&saved);
            assert_eq!(self.number.text(), percent.to_string());
            assert_eq!(self.parse().unwrap(), saved);
        }
        // Invalid input is refused with the field's own label and message.
        for (text, expected) in [
            ("0", "between 1 and 100"),
            ("101", "between 1 and 100"),
            ("-3", "Step (percent, 1–100)"),
            ("abc", "Step (percent, 1–100)"),
            ("", "Step (percent, 1–100)"),
            ("256", "Step (percent, 1–100)"),
        ] {
            self.number.set_text(text);
            let error = self.parse().unwrap_err();
            assert!(error.contains(expected), "{text:?}: {error}");
        }
        // Moving to another action hides the field; reset restores the default.
        self.populate(&FeatureAction::Desktop(DesktopAction::Media(
            MediaCommand::Mute,
        )));
        assert!(!self.number_row.is_visible());
        self.populate(&FeatureAction::Timer { seconds: 90 });
        assert!(self.number_row.is_visible());
        assert_eq!(self.number.text(), "90");
        assert_eq!(self.number_label.text(), "Duration in seconds (1–86400)");
        self.populate(&step(VolumeDirection::Down, 33));
        self.reset();
        assert!(!self.number_row.is_visible());
        self.populate(&up);
        assert_eq!(self.number.text(), "5");
    }

    fn assert_picker_ownership(&self) {
        let open = FeatureAction::Desktop(DesktopAction::Open {
            target: "/tmp/original.txt".into(),
        });
        self.populate(&open);
        let picker = self.create_picker(gtk::FileChooserAction::Open);
        assert!(picker.is_modal());
        assert_eq!(picker.action(), gtk::FileChooserAction::Open);
        let generation = self.generation.get();
        self.apply_picker_path(generation, std::path::Path::new("/tmp/chosen file.txt"));
        assert_eq!(self.first.text(), "/tmp/chosen file.txt");
        self.apply_picker_path(generation, std::path::Path::new("relative.txt"));
        assert_eq!(self.first.text(), "/tmp/chosen file.txt");
        picker.emit_by_name::<()>("response", &[&gtk::ResponseType::Cancel.into_glib()]);
        assert!(self.picker.borrow().is_none());
        assert_eq!(self.first.text(), "/tmp/chosen file.txt");

        for transition in 0..4 {
            self.populate(&open);
            let picker = self.create_picker(gtk::FileChooserAction::Open);
            let generation = self.generation.get();
            match transition {
                0 => self.reset(),
                1 => self.populate(&open),
                2 => self.action.set_selected(3),
                3 => self.category.set_selected(1),
                _ => unreachable!(),
            }
            let value = self.first.text();
            assert!(self.picker.borrow().is_none());
            self.apply_picker_path(generation, std::path::Path::new("/tmp/stale.txt"));
            picker.emit_by_name::<()>("response", &[&gtk::ResponseType::Accept.into_glib()]);
            assert_eq!(self.first.text(), value);
        }

        self.populate(&open);
        let folder = self.create_picker(gtk::FileChooserAction::SelectFolder);
        assert_eq!(folder.action(), gtk::FileChooserAction::SelectFolder);
        let old_generation = self.generation.get();
        let replacement = self.create_picker(gtk::FileChooserAction::Open);
        folder.emit_by_name::<()>("response", &[&gtk::ResponseType::Cancel.into_glib()]);
        assert_eq!(self.picker.borrow().as_ref(), Some(&replacement));
        self.apply_picker_path(old_generation, std::path::Path::new("/tmp/stale"));
        assert_eq!(self.parse().unwrap(), open);
        replacement.emit_by_name::<()>("response", &[&gtk::ResponseType::Cancel.into_glib()]);

        self.populate(&FeatureAction::Desktop(DesktopAction::PlayAudio {
            path: "/tmp/track.ogg".into(),
        }));
        let audio = self.create_picker(gtk::FileChooserAction::Open);
        assert_eq!(audio.filters().n_items(), 2);
        audio.emit_by_name::<()>("response", &[&gtk::ResponseType::Cancel.into_glib()]);
        // Exercise the direct-sound cycle as dials do; a key hides the pickers anyway.
        let key_mode = self.pickers_hidden.get();
        self.set_pickers_hidden(false);
        self.show_direct_sound(true);
        assert!(!self.selectors.is_visible());
        assert!(self.browse_file.is_visible());
        let picker = self.create_picker(gtk::FileChooserAction::Open);
        let generation = self.generation.get();
        self.apply_picker_path(generation, std::path::Path::new("/tmp/recorded sound.MP3"));
        assert_eq!(
            self.parse().unwrap(),
            FeatureAction::Desktop(DesktopAction::PlayAudio {
                path: "/tmp/recorded sound.MP3".into()
            })
        );
        self.show_direct_sound(false);
        assert!(self.selectors.is_visible());
        self.set_pickers_hidden(key_mode);
        assert!(self.picker.borrow().is_none());
        self.apply_picker_path(generation, std::path::Path::new("/tmp/stale.wav"));
        assert_eq!(self.first.text(), "/tmp/recorded sound.MP3");
        picker.emit_by_name::<()>("response", &[&gtk::ResponseType::Cancel.into_glib()]);
        self.reset();

        let editor = FeatureEditor::new();
        let weak = Rc::downgrade(&editor.0);
        let root = editor.root.clone();
        let picker = editor.create_picker(gtk::FileChooserAction::Open);
        drop(editor);
        assert!(
            weak.upgrade().is_none(),
            "signals must not retain the editor"
        );
        picker.emit_by_name::<()>("response", &[&gtk::ResponseType::Accept.into_glib()]);
        assert!(root.first_child().is_some());
    }
}

pub(crate) fn examples() -> Vec<FeatureAction> {
    let mut actions = vec![
        FeatureAction::Desktop(DesktopAction::ShortcutToggle {
            first: "CTRL+A".into(),
            second: "SUPER+D".into(),
        }),
        FeatureAction::Desktop(DesktopAction::Text {
            value: "  Text\n日本語  ".into(),
            enter: true,
        }),
        FeatureAction::Desktop(DesktopAction::Text {
            value: String::new(),
            enter: false,
        }),
        FeatureAction::Desktop(DesktopAction::Open {
            target: "/tmp/a file.txt".into(),
        }),
        FeatureAction::Desktop(DesktopAction::Website {
            url: "https://example.com/docs".into(),
        }),
        FeatureAction::Desktop(DesktopAction::CloseApplication {
            executable: "example".into(),
        }),
        FeatureAction::Desktop(DesktopAction::PlayAudio {
            path: "/tmp/a track.ogg".into(),
        }),
        FeatureAction::Desktop(DesktopAction::StopAudio),
        FeatureAction::Desktop(DesktopAction::CycleAudioOutput),
        FeatureAction::Desktop(DesktopAction::SetAudioOutput {
            name: "alsa_output.pci-0000_06_00.6.analog-stereo".into(),
        }),
        FeatureAction::Desktop(DesktopAction::CycleAudioInput),
        FeatureAction::Desktop(DesktopAction::SetAudioInput {
            name: "alsa_input.usb-Mic.mono-fallback".into(),
        }),
        FeatureAction::Desktop(DesktopAction::ToggleInputMute),
        FeatureAction::Desktop(DesktopAction::InputVolumeStep {
            direction: VolumeDirection::Up,
            percent: 5,
        }),
        FeatureAction::Desktop(DesktopAction::InputVolumeStep {
            direction: VolumeDirection::Down,
            percent: 10,
        }),
        FeatureAction::Navigation(NavigationAction::NextPage),
        FeatureAction::Navigation(NavigationAction::PreviousPage),
        FeatureAction::Navigation(NavigationAction::GoToPage(2)),
        FeatureAction::Navigation(NavigationAction::OpenFolder("Studio".into())),
        FeatureAction::Navigation(NavigationAction::ParentFolder),
        FeatureAction::Timer { seconds: 90 },
        FeatureAction::CancelTimer,
        FeatureAction::Device(DeviceAction::Brightness(0)),
        FeatureAction::Device(DeviceAction::Brightness(100)),
        FeatureAction::Device(DeviceAction::AdjustBrightness(-5)),
        FeatureAction::Device(DeviceAction::AdjustBrightness(5)),
        FeatureAction::Device(DeviceAction::Sleep),
        FeatureAction::Device(DeviceAction::Wake),
        FeatureAction::Obs(ObsAction::Scene("Main scene".into())),
        FeatureAction::Obs(ObsAction::ToggleRecording),
        FeatureAction::Obs(ObsAction::ToggleStreaming),
        FeatureAction::Obs(ObsAction::StartRecording),
        FeatureAction::Obs(ObsAction::StopRecording),
        FeatureAction::Obs(ObsAction::PauseRecording),
        FeatureAction::Obs(ObsAction::ResumeRecording),
        FeatureAction::Obs(ObsAction::StartStreaming),
        FeatureAction::Obs(ObsAction::StopStreaming),
        FeatureAction::Obs(ObsAction::ToggleMute("Microphone".into())),
        FeatureAction::Obs(ObsAction::InputVolume {
            input: "Microphone".into(),
            direction: VolumeDirection::Up,
            db: 2,
        }),
        FeatureAction::Obs(ObsAction::InputVolume {
            input: "Desktop Audio".into(),
            direction: VolumeDirection::Down,
            db: 20,
        }),
        FeatureAction::Obs(ObsAction::SourceVisibility {
            scene: "Main scene".into(),
            source: "Camera".into(),
            visible: true,
        }),
        FeatureAction::Obs(ObsAction::SourceVisibility {
            scene: "Main scene".into(),
            source: "Camera".into(),
            visible: false,
        }),
        FeatureAction::Obs(ObsAction::ToggleReplayBuffer),
        FeatureAction::Obs(ObsAction::StartReplayBuffer),
        FeatureAction::Obs(ObsAction::StopReplayBuffer),
        FeatureAction::Obs(ObsAction::SaveReplayBuffer),
        FeatureAction::Obs(ObsAction::SceneCollection("Gaming".into())),
        FeatureAction::Obs(ObsAction::ToggleStudioMode),
        FeatureAction::Obs(ObsAction::PreviewScene("Main scene".into())),
        FeatureAction::Obs(ObsAction::TransitionToProgram),
        FeatureAction::Obs(ObsAction::ToggleFilter {
            source: "Camera".into(),
            filter: "Color correction".into(),
        }),
        FeatureAction::Obs(ObsAction::Screenshot),
        FeatureAction::Obs(ObsAction::Transition("Fade".into())),
        FeatureAction::Obs(ObsAction::ChapterMarker),
    ];
    for command in ObsMediaCommand::ALL {
        actions.push(FeatureAction::Obs(ObsAction::Media {
            input: "Intro video".into(),
            command,
        }));
    }
    for command in [
        MediaCommand::PlayPause,
        MediaCommand::Stop,
        MediaCommand::Next,
        MediaCommand::Previous,
        MediaCommand::VolumeUp,
        MediaCommand::VolumeDown,
        MediaCommand::Mute,
    ] {
        actions.push(FeatureAction::Desktop(DesktopAction::Media(command)));
    }
    for (direction, percent) in [
        (VolumeDirection::Up, 10),
        (VolumeDirection::Down, 1),
        (VolumeDirection::Up, 100),
    ] {
        actions.push(FeatureAction::Desktop(DesktopAction::volume(
            direction, percent,
        )));
    }
    for direction in [
        ScrollDirection::Up,
        ScrollDirection::Down,
        ScrollDirection::Left,
        ScrollDirection::Right,
    ] {
        actions.push(FeatureAction::Desktop(DesktopAction::MouseScroll {
            direction,
            ticks: 3,
        }));
    }
    // Keys in the text are kept as written, with the escape and an unknown brace.
    actions.push(FeatureAction::Desktop(DesktopAction::Text {
        value: "aldo{Tab}mi-clave{enter}{{x} {Foo}".into(),
        enter: false,
    }));
    actions
}

#[test]
fn the_type_text_preview_shows_text_as_written_and_keys_as_symbols() {
    for (value, enter, expected) in [
        (
            "aldo{Tab}mi-clave{Enter}",
            false,
            "Types: aldo ⇥ mi-clave ⏎",
        ),
        (
            "aldo{Tab}mi-clave{Enter}",
            true,
            "Types: aldo ⇥ mi-clave ⏎ ⏎",
        ),
        ("{Esc}{up}{Down}{Left}{RIGHT}", false, "Types: ⎋ ↑ ↓ ← →"),
        ("hello", false, "Types: hello"),
        ("a{{b {Foo}", false, "Types: a{b {Foo}"),
        ("", true, "Types: ⏎"),
        ("", false, ""),
    ] {
        assert_eq!(typed_preview(value, enter), expected, "{value:?} {enter}");
    }
}
