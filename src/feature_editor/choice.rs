use sdeck_plus::{binding_icons::BindingIcon, features::FeatureAction, layers::Action};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    ShortcutToggle,
    Text,
    Open,
    Website,
    Close,
    Scroll,
    /// Several actions and waits in order; only for a key press or a key hold.
    Multi,
    PlayPause,
    Stop,
    Next,
    Previous,
    VolumeUp,
    VolumeDown,
    Mute,
    SetAudioOutput,
    InputVolumeUp,
    InputVolumeDown,
    InputMute,
    SetAudioInput,
    PlayAudio,
    StopAudio,
    NextPage,
    PreviousPage,
    NextTouchscreenPage,
    PreviousTouchscreenPage,
    GoToPage,
    OpenFolder,
    ParentFolder,
    Timer,
    CancelTimer,
    Brightness,
    AdjustBrightness,
    Sleep,
    Wake,
    Scene,
    Recording,
    Streaming,
    ObsMute,
    ObsInputVolumeUp,
    ObsInputVolumeDown,
    Visibility,
    StartRecording,
    StopRecording,
    PauseRecording,
    ResumeRecording,
    StartStreaming,
    StopStreaming,
    ObsToggleReplayBuffer,
    ObsStartReplayBuffer,
    ObsStopReplayBuffer,
    ObsSaveReplay,
    SceneCollection,
    ObsMedia,
    StudioMode,
    PreviewScene,
    TransitionToProgram,
    ObsFilter,
    ObsScreenshot,
    ObsTransition,
    ChapterMarker,
}

impl Choice {
    /// The vocabulary icon of this action: by construction the same picture
    /// keys, sections and dials show once it is saved.
    pub(crate) fn binding_icon(self) -> BindingIcon {
        BindingIcon::for_action(&Action::Feature(self.example()))
    }

    /// The icon of one category row: System, Multimedia, Organization,
    /// Device, OBS.
    pub(crate) fn category_icon(category: u32) -> BindingIcon {
        match category {
            0 => BindingIcon::Application,
            1 => BindingIcon::PlayPause,
            2 => BindingIcon::Folder,
            3 => BindingIcon::Brightness,
            4 => BindingIcon::ObsScene,
            _ => BindingIcon::Generic,
        }
    }

    /// A representative action of this choice; only its kind matters.
    fn example(self) -> FeatureAction {
        use sdeck_plus::{
            desktop_actions::{
                DesktopAction as D, MediaCommand as M, ScrollDirection, VolumeDirection,
            },
            device_control::DeviceAction,
            features::TouchscreenAction,
            obs::ObsAction as O,
            organization::NavigationAction as N,
        };
        let text = String::new;
        match self {
            Self::ShortcutToggle => FeatureAction::Desktop(D::ShortcutToggle {
                first: text(),
                second: text(),
            }),
            Self::Text => FeatureAction::Desktop(D::Text {
                value: text(),
                enter: false,
            }),
            Self::Open => FeatureAction::Desktop(D::Open { target: text() }),
            Self::Website => FeatureAction::Desktop(D::Website { url: text() }),
            Self::Close => FeatureAction::Desktop(D::CloseApplication { executable: text() }),
            Self::Scroll => FeatureAction::Desktop(D::MouseScroll {
                direction: ScrollDirection::Down,
                ticks: 1,
            }),
            Self::Multi => FeatureAction::Multi { steps: Vec::new() },
            Self::PlayPause => FeatureAction::Desktop(D::Media(M::PlayPause)),
            Self::Stop => FeatureAction::Desktop(D::Media(M::Stop)),
            Self::Next => FeatureAction::Desktop(D::Media(M::Next)),
            Self::Previous => FeatureAction::Desktop(D::Media(M::Previous)),
            Self::VolumeUp => FeatureAction::Desktop(D::Media(M::VolumeUp)),
            Self::VolumeDown => FeatureAction::Desktop(D::Media(M::VolumeDown)),
            Self::Mute => FeatureAction::Desktop(D::Media(M::Mute)),
            Self::SetAudioOutput => FeatureAction::Desktop(D::CycleAudioOutput),
            Self::InputVolumeUp => FeatureAction::Desktop(D::InputVolumeStep {
                direction: VolumeDirection::Up,
                percent: 5,
            }),
            Self::InputVolumeDown => FeatureAction::Desktop(D::InputVolumeStep {
                direction: VolumeDirection::Down,
                percent: 5,
            }),
            Self::InputMute => FeatureAction::Desktop(D::ToggleInputMute),
            Self::SetAudioInput => FeatureAction::Desktop(D::CycleAudioInput),
            Self::PlayAudio => FeatureAction::Desktop(D::PlayAudio {
                path: Default::default(),
            }),
            Self::StopAudio => FeatureAction::Desktop(D::StopAudio),
            Self::NextPage => FeatureAction::Navigation(N::NextPage),
            Self::PreviousPage => FeatureAction::Navigation(N::PreviousPage),
            Self::NextTouchscreenPage => FeatureAction::Touchscreen(TouchscreenAction::NextPage),
            Self::PreviousTouchscreenPage => {
                FeatureAction::Touchscreen(TouchscreenAction::PreviousPage)
            }
            Self::GoToPage => FeatureAction::Navigation(N::GoToPage(1)),
            Self::OpenFolder => FeatureAction::Navigation(N::OpenFolder(text())),
            Self::ParentFolder => FeatureAction::Navigation(N::ParentFolder),
            Self::Timer => FeatureAction::Timer { seconds: 1 },
            Self::CancelTimer => FeatureAction::CancelTimer,
            Self::Brightness => FeatureAction::Device(DeviceAction::Brightness(100)),
            Self::AdjustBrightness => FeatureAction::Device(DeviceAction::AdjustBrightness(10)),
            Self::Sleep => FeatureAction::Device(DeviceAction::Sleep),
            Self::Wake => FeatureAction::Device(DeviceAction::Wake),
            Self::Scene => FeatureAction::Obs(O::Scene(text())),
            Self::Recording => FeatureAction::Obs(O::ToggleRecording),
            Self::Streaming => FeatureAction::Obs(O::ToggleStreaming),
            Self::ObsMute => FeatureAction::Obs(O::ToggleMute(text())),
            Self::ObsInputVolumeUp => FeatureAction::Obs(O::InputVolume {
                input: text(),
                direction: VolumeDirection::Up,
                db: 2,
            }),
            Self::ObsInputVolumeDown => FeatureAction::Obs(O::InputVolume {
                input: text(),
                direction: VolumeDirection::Down,
                db: 2,
            }),
            Self::Visibility => FeatureAction::Obs(O::SourceVisibility {
                scene: text(),
                source: text(),
                visible: true,
            }),
            Self::StartRecording => FeatureAction::Obs(O::StartRecording),
            Self::StopRecording => FeatureAction::Obs(O::StopRecording),
            Self::PauseRecording => FeatureAction::Obs(O::PauseRecording),
            Self::ResumeRecording => FeatureAction::Obs(O::ResumeRecording),
            Self::StartStreaming => FeatureAction::Obs(O::StartStreaming),
            Self::StopStreaming => FeatureAction::Obs(O::StopStreaming),
            Self::ObsToggleReplayBuffer => FeatureAction::Obs(O::ToggleReplayBuffer),
            Self::ObsStartReplayBuffer => FeatureAction::Obs(O::StartReplayBuffer),
            Self::ObsStopReplayBuffer => FeatureAction::Obs(O::StopReplayBuffer),
            Self::ObsSaveReplay => FeatureAction::Obs(O::SaveReplayBuffer),
            Self::SceneCollection => FeatureAction::Obs(O::SceneCollection(text())),
            Self::ObsMedia => FeatureAction::Obs(O::Media {
                input: text(),
                command: sdeck_plus::obs::ObsMediaCommand::PlayPause,
            }),
            Self::StudioMode => FeatureAction::Obs(O::ToggleStudioMode),
            Self::PreviewScene => FeatureAction::Obs(O::PreviewScene(text())),
            Self::TransitionToProgram => FeatureAction::Obs(O::TransitionToProgram),
            Self::ObsFilter => FeatureAction::Obs(O::ToggleFilter {
                source: text(),
                filter: text(),
            }),
            Self::ObsScreenshot => FeatureAction::Obs(O::Screenshot),
            Self::ObsTransition => FeatureAction::Obs(O::Transition(text())),
            Self::ChapterMarker => FeatureAction::Obs(O::ChapterMarker),
        }
    }

    pub(super) fn description(self) -> &'static str {
        match self {
            Self::ShortcutToggle => "Alternate between these shortcuts on successive presses. Combine modifiers and a key with +.",
            Self::Text => "Type this text into the focused application. Line breaks and spaces are preserved.",
            Self::Open => "Open a local file or folder with its default application. Browse or enter an absolute path.",
            Self::Website => "Open this address in your default browser. Include https:// or http://.",
            Self::Close => "Close processes matching this executable name exactly. Use the basename, not a path or window title.",
            Self::Scroll => "Scroll the pointer in the selected direction by this many ticks.",
            Self::Multi => "Run several actions from this key, in order: each step starts after the one before it finishes. Add waits between steps if needed. Editing the steps never runs them.",
            Self::PlayPause => "Pause or resume playback in the active media player.",
            Self::Stop => "Stop playback in the active media player.",
            Self::Next => "Skip to the next track in the active media player.",
            Self::Previous => "Return to the previous track in the active media player.",
            Self::VolumeUp => "Increase the system output volume by a step (default 5%).",
            Self::VolumeDown => "Decrease the system output volume by a step (default 5%).",
            Self::Mute => "Toggle the system output mute state.",
            Self::SetAudioOutput => "Choose a fixed output or Rotate to advance through connected devices on each press. Choosing or saving does not change audio.",
            Self::InputVolumeUp => "Increase the system input (microphone) volume by a step (default 5%).",
            Self::InputVolumeDown => "Decrease the system input (microphone) volume by a step (default 5%).",
            Self::InputMute => "Toggle the mute state of the default microphone.",
            Self::SetAudioInput => "Choose a fixed input or Rotate to advance through connected microphones on each press. Choosing or saving does not change audio.",
            Self::PlayAudio => "Play WAV, MP3, FLAC, OGG, M4A or another audio format supported by mpv. Choose a local file or enter its absolute path. Choosing or saving does not play it.",
            Self::StopAudio => "Stop audio started by a Play audio file action.",
            Self::NextPage => "Show the next page in the current profile folder.",
            Self::PreviousPage => "Show the previous page in the current profile folder.",
            Self::NextTouchscreenPage => "Show the next touchscreen page in this profile without changing keypad pages or folders. Assign to Swipe left.",
            Self::PreviousTouchscreenPage => "Show the previous touchscreen page in this profile without changing keypad pages or folders. Assign to Swipe right.",
            Self::GoToPage => "Show this page in the current profile folder. The first page is 1.",
            Self::OpenFolder => "Open an existing profile folder by name. This is not a filesystem path.",
            Self::ParentFolder => "Return to the parent profile folder.",
            Self::Timer => "Start a countdown in seconds, from 1 to 86400. Completion sends a system notification and plays a theme alarm via optional canberra-gtk-play, even while the window is hidden. If unavailable, the GTK bell is attempted. While a timer is running, Start timer does nothing. Cancel it or wait for completion before starting another.",
            Self::CancelTimer => "Cancel the running countdown.",
            Self::Brightness => "Set the device brightness from 0% to 100%.",
            Self::AdjustBrightness => "Change brightness by a signed percentage, from -100 to 100. Negative values dim the device.",
            Self::Sleep => "Put the device display to sleep.",
            Self::Wake => "Wake the device display.",
            Self::Scene => "Switch OBS to an existing scene. Match its name exactly.",
            Self::Recording => "Start or stop OBS recording when this control is activated.",
            Self::Streaming => "Start or stop OBS streaming when this control is activated.",
            Self::ObsMute => "Mute or unmute an OBS audio source. Choose it from the sources OBS lists. On a dial, bind it to Press.",
            Self::ObsInputVolumeUp => "Raise the volume of an OBS audio source by a step in dB (default 2, 1 to 20). On a dial, bind it to Turn clockwise: it steps once for every tick of the turn. OBS tops out at +26 dB.",
            Self::ObsInputVolumeDown => "Lower the volume of an OBS audio source by a step in dB (default 2, 1 to 20). On a dial, bind it to Turn counterclockwise: it steps once for every tick of the turn. OBS bottoms out at -100 dB.",
            Self::Visibility => "Set a source's visibility in an OBS scene. Match both names exactly; clear Visible to hide it.",
            Self::StartRecording => "Start OBS recording. OBS must have a recording output configured.",
            Self::StopRecording => "Stop OBS recording and save the recording file.",
            Self::PauseRecording => "Pause the current OBS recording without ending it. The recording output must support pausing.",
            Self::ResumeRecording => "Resume the paused OBS recording.",
            Self::StartStreaming => "Start OBS streaming using the service and output settings configured in OBS.",
            Self::StopStreaming => "Stop the current OBS stream.",
            Self::ObsToggleReplayBuffer => "Start or stop the OBS replay buffer. Enable Replay Buffer in OBS output settings first.",
            Self::ObsStartReplayBuffer => "Start the OBS replay buffer. Enable Replay Buffer in OBS output settings first.",
            Self::ObsStopReplayBuffer => "Stop the OBS replay buffer.",
            Self::ObsSaveReplay => "Save the last seconds held by the active OBS replay buffer to a file.",
            Self::SceneCollection => "Switch OBS to an existing scene collection. Match its name exactly; OBS reloads its scenes.",
            Self::ObsMedia => "Control playback of an OBS media source. Match the source name exactly. Play / pause pauses a playing source and plays any other.",
            Self::StudioMode => "Turn OBS Studio Mode on or off.",
            Self::PreviewScene => "Show an existing scene in the Studio Mode preview. Studio Mode must be on. Match its name exactly.",
            Self::TransitionToProgram => "Push the Studio Mode preview scene live with the current transition. Studio Mode must be on.",
            Self::ObsFilter => "Show or hide a filter on an OBS source or scene. Match both names exactly.",
            Self::ObsScreenshot => "Take a screenshot of the OBS output, saved where OBS saves its screenshots (the recording folder).",
            Self::ObsTransition => "Make an existing OBS scene transition the current one. Match its name exactly.",
            Self::ChapterMarker => "Insert a chapter marker in the active OBS recording. Needs OBS 30.2 or later and a recording format that supports chapters (Hybrid MP4).",
        }
    }

    pub(crate) const ALL: [Self; 60] = [
        Self::ShortcutToggle,
        Self::Text,
        Self::Open,
        Self::Website,
        Self::Close,
        Self::Scroll,
        Self::Multi,
        Self::PlayPause,
        Self::Stop,
        Self::Next,
        Self::Previous,
        Self::VolumeUp,
        Self::VolumeDown,
        Self::Mute,
        Self::SetAudioOutput,
        Self::InputVolumeUp,
        Self::InputVolumeDown,
        Self::InputMute,
        Self::SetAudioInput,
        Self::PlayAudio,
        Self::StopAudio,
        Self::NextPage,
        Self::PreviousPage,
        Self::NextTouchscreenPage,
        Self::PreviousTouchscreenPage,
        Self::GoToPage,
        Self::OpenFolder,
        Self::ParentFolder,
        Self::Timer,
        Self::CancelTimer,
        Self::Brightness,
        Self::AdjustBrightness,
        Self::Sleep,
        Self::Wake,
        Self::Scene,
        Self::Recording,
        Self::Streaming,
        Self::ObsMute,
        Self::ObsInputVolumeUp,
        Self::ObsInputVolumeDown,
        Self::Visibility,
        Self::StartRecording,
        Self::StopRecording,
        Self::PauseRecording,
        Self::ResumeRecording,
        Self::StartStreaming,
        Self::StopStreaming,
        Self::ObsToggleReplayBuffer,
        Self::ObsStartReplayBuffer,
        Self::ObsStopReplayBuffer,
        Self::ObsSaveReplay,
        Self::SceneCollection,
        Self::ObsMedia,
        Self::StudioMode,
        Self::PreviewScene,
        Self::TransitionToProgram,
        Self::ObsFilter,
        Self::ObsScreenshot,
        Self::ObsTransition,
        Self::ChapterMarker,
    ];

    pub(crate) fn category(self) -> u32 {
        match self {
            Self::ShortcutToggle
            | Self::Text
            | Self::Open
            | Self::Website
            | Self::Close
            | Self::Scroll
            | Self::Multi => 0,
            Self::PlayPause
            | Self::Stop
            | Self::Next
            | Self::Previous
            | Self::VolumeUp
            | Self::VolumeDown
            | Self::Mute
            | Self::SetAudioOutput
            | Self::InputVolumeUp
            | Self::InputVolumeDown
            | Self::InputMute
            | Self::SetAudioInput
            | Self::PlayAudio
            | Self::StopAudio => 1,
            Self::NextPage
            | Self::NextTouchscreenPage
            | Self::PreviousTouchscreenPage
            | Self::PreviousPage
            | Self::GoToPage
            | Self::OpenFolder
            | Self::ParentFolder => 2,
            Self::Brightness
            | Self::AdjustBrightness
            | Self::Sleep
            | Self::Wake
            | Self::Timer
            | Self::CancelTimer => 3,
            Self::Scene
            | Self::Recording
            | Self::Streaming
            | Self::ObsMute
            | Self::ObsInputVolumeUp
            | Self::ObsInputVolumeDown
            | Self::Visibility
            | Self::StartRecording
            | Self::StopRecording
            | Self::PauseRecording
            | Self::ResumeRecording
            | Self::StartStreaming
            | Self::StopStreaming
            | Self::ObsToggleReplayBuffer
            | Self::ObsStartReplayBuffer
            | Self::ObsStopReplayBuffer
            | Self::ObsSaveReplay
            | Self::SceneCollection
            | Self::ObsMedia
            | Self::StudioMode
            | Self::PreviewScene
            | Self::TransitionToProgram
            | Self::ObsFilter
            | Self::ObsScreenshot
            | Self::ObsTransition
            | Self::ChapterMarker => 4,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::ShortcutToggle => "Alternate shortcuts",
            Self::Text => "Type text",
            Self::Open => "Open file or folder",
            Self::Website => "Open website",
            Self::Close => "Close application",
            Self::Scroll => "Scroll mouse",
            Self::Multi => "Multi action",
            Self::PlayPause => "Play / pause",
            Self::Stop => "Stop playback",
            Self::Next => "Next track",
            Self::Previous => "Previous track",
            Self::VolumeUp => "Volume up",
            Self::VolumeDown => "Volume down",
            Self::Mute => "Mute",
            Self::SetAudioOutput => "Change audio output",
            Self::InputVolumeUp => "Input volume up",
            Self::InputVolumeDown => "Input volume down",
            Self::InputMute => "Mute microphone",
            Self::SetAudioInput => "Change audio input",
            Self::PlayAudio => "Play audio file",
            Self::StopAudio => "Stop audio file",
            Self::NextPage => "Next page",
            Self::PreviousPage => "Previous page",
            Self::NextTouchscreenPage => "Next touchscreen page",
            Self::PreviousTouchscreenPage => "Previous touchscreen page",
            Self::GoToPage => "Go to page",
            Self::OpenFolder => "Open folder",
            Self::ParentFolder => "Parent folder",
            Self::Timer => "Start timer",
            Self::CancelTimer => "Cancel timer",
            Self::Brightness => "Set brightness",
            Self::AdjustBrightness => "Adjust brightness",
            Self::Sleep => "Sleep device",
            Self::Wake => "Wake device",
            Self::Scene => "Switch scene",
            Self::Recording => "Toggle recording",
            Self::Streaming => "Toggle streaming",
            Self::ObsMute => "Toggle input mute",
            Self::ObsInputVolumeUp => "OBS input volume up",
            Self::ObsInputVolumeDown => "OBS input volume down",
            Self::Visibility => "Set source visibility",
            Self::StartRecording => "Start recording",
            Self::StopRecording => "Stop recording",
            Self::PauseRecording => "Pause recording",
            Self::ResumeRecording => "Resume recording",
            Self::StartStreaming => "Start streaming",
            Self::StopStreaming => "Stop streaming",
            Self::ObsToggleReplayBuffer => "Toggle replay buffer",
            Self::ObsStartReplayBuffer => "Start replay buffer",
            Self::ObsStopReplayBuffer => "Stop replay buffer",
            Self::ObsSaveReplay => "Save replay",
            Self::SceneCollection => "Switch scene collection",
            Self::ObsMedia => "Control media source",
            Self::StudioMode => "Toggle studio mode",
            Self::PreviewScene => "Set preview scene",
            Self::TransitionToProgram => "Transition to program",
            Self::ObsFilter => "Toggle source filter",
            Self::ObsScreenshot => "Take screenshot",
            Self::ObsTransition => "Set scene transition",
            Self::ChapterMarker => "Add chapter marker",
        }
    }
}
