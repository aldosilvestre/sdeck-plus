# sdeck-plus

![Platform: Linux](https://img.shields.io/badge/Platform-Linux-FCC624?logo=linux&logoColor=black)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

sdeck-plus is an open-source Linux alternative to the official Elgato Stream Deck software: a native GTK4 control desk for six Elgato Stream Deck models (VID `0x0FD9`) on Linux, developed on Arch Linux with Hyprland. It configures the keys, dials, touch strip, touch buttons and displays each model has, shows live information on them and runs desktop, media, audio and OBS Studio actions.

| Model | USB product ids | Controls | Status |
|-------|-----------------|----------|--------|
| [Stream Deck +](https://aldosilvestre.github.io/sdeck-plus/models.html#device-plus) | `0084` | 8 keys, 4 dials, touch strip with 4 sections | Developed and tested on this hardware. |
| [Stream Deck + XL](https://aldosilvestre.github.io/sdeck-plus/models.html#device-plus-xl) | `00c6` | 36 keys, 6 dials, touch strip with 6 sections | Simulator only |
| [Stream Deck Classic](https://aldosilvestre.github.io/sdeck-plus/models.html#device-classic) | `006d` `0080` `00a5` `00b9` | 15 keys and a background picture behind them | Simulator only |
| [Stream Deck XL](https://aldosilvestre.github.io/sdeck-plus/models.html#device-xl) | `006c` `008f` `00ba` | 32 keys | Simulator only |
| [Stream Deck Mini](https://aldosilvestre.github.io/sdeck-plus/models.html#device-mini) | `0063` `0090` `00b3` `00b8` | 6 keys | Simulator only |
| [Stream Deck Neo](https://aldosilvestre.github.io/sdeck-plus/models.html#device-neo) | `009a` | 8 keys, 2 touch buttons, an info window | Simulator only |

*Simulator only*: implemented from [Elgato's HID documentation](https://docs.elgato.com/streamdeck/hid/intro)
(for the Mini's key numbering and picture orientation, from the open-source
drivers that run on real Minis) and validated with a simulated device;
real-hardware validation is pending. Each model's section of the documentation
lists its sizes, its preview and what is still unconfirmed.

The app detects the connected models and shows the preview of the one you are
configuring; each model keeps its own profiles. Several Stream Decks can be
connected at once and each runs its own configuration live. **Current**, at the
foot of the sidebar, becomes a list while two or more different models are
connected and chooses which one the window edits. Simultaneous operation has
been validated only with simulated devices, not on real hardware. Other Elgato
products (such as the original Stream Deck, PID `0x0060`) are not supported;
[DEVICES.md](DEVICES.md) explains how a model is added.

**Website and full documentation:** <https://aldosilvestre.github.io/sdeck-plus/>

![sdeck-plus main window: the sidebar of profiles and pages, the Stream Deck + preview and the three-step panel](docs/screenshots/main-window.png)

## Why

Elgato's own software does not run on Linux. sdeck-plus gives Linux desktop
users a native, local application for every control of six Stream Deck models,
with no account, cloud service or system-wide changes required. It runs in the
tray, keeps working with its window closed and never installs packages or changes
permissions on its own.

## Features

- **Guided workspace:** pick a page in the sidebar, click a control on the preview of your Stream
  Deck and follow three steps: **What it does**, **How it looks**, **When it runs**. Actions are
  searched in one list, and can be dragged onto a key or dial.
- **No Save button:** changes save themselves (typed text after a short pause), an unfinished
  form keeps the previous binding, and **Undo** or Ctrl+Z takes a change back. Nothing runs until
  you press **Test action** or use the device.
- **Every control:** the keys, the dials with press and clockwise/counterclockwise
  bindings, touch sections with tap, hold, flick and swipes on the touch strip (neighbouring
  sections can be merged into one wider section and split again), the Neo's touch
  buttons and info window, and the Classic's background picture.
- **Profiles, pages and folders:** one sidebar tree with a miniature of every page; profiles
  switch automatically with the focused application (Hyprland), with an optional return to the
  previous profile when focus leaves. Pages go by their own name everywhere, as *Base / Power
  Menu*, with a number when two share a name. Touchscreen pages are navigated by swiping.
- **Artwork, button text and action icons** on keys, the touch strip and its touch sections; text
  position, alignment, orientation, font and size are set beside a live preview.
- **Live information:** volume, audio output, microphone volume and input
  device (with a microphone icon), time, weather, CPU, memory,
  temperature, device brightness, OBS state and now playing, updated on the
  device; choose plugin display values (which a plugin can have refreshed every few seconds) or
  OBS signal meters as information-only bindings, with per-control settings or mixer input names.
- **Actions:** commands, applications, keyboard shortcuts, media and volume
  control (configurable volume step, default 5%), audio-output switching, the same
  for the microphone (input volume, mute, rotate input devices, a dial preset), sounds, closing an application, brightness, timers, page
  returns, an optional two-second key hold for a secondary action and multi actions that run up to
  16 steps and waits in order from one key.
- **OBS Studio:** switch scenes, toggle or explicitly start, stop, pause and resume
  recording and streaming, mute inputs, raise or lower an input's volume in dB
  and show or hide sources over the local WebSocket server. It also toggles, starts, stops and
  saves the replay buffer, switches scene collections, controls a media source (play / pause,
  restart, stop, next, previous), toggles Studio Mode, sets the preview scene and transitions it
  to program, toggles a source filter, takes a screenshot (saved where OBS saves screenshots),
  sets the scene transition and adds a chapter marker (needs OBS 30.2 or later).
  For an action-bound mixer meter, bind **Toggle input mute** or **OBS input volume up/down** to a key and choose its source from the same **OBS audio source** dropdown. For a read-only information-only display, turn on **Show live information on the key** in step 2 and choose **OBS audio signal meter** (the source's live signal peak and mute state) or **OBS source volume** (the level of its fader as a percentage with a bar, grey with a cross while muted, following every move in OBS); pick the source from the **OBS audio source** dropdown, which lists the audio inputs OBS reports (no typing; it stays disabled with "Connect OBS to list its audio sources" until OBS is connected, and a saved source OBS does not list stays selected, marked "(not in OBS now)"). Use a separate key per source, e.g. Desktop Audio, Music and Mic, or both types for the same source; pressing it changes no OBS state. A dial (Stream Deck + and + XL) can drive an OBS source: from the **OBS** actions of step 1, bind **OBS input volume up** to the dial's **Turn right** event, **OBS input volume down** to **Turn left** and **Toggle input mute** to **Press**, choosing the same source in each. Every tick of the turn moves the source's volume by the step (**Step (dB, 1–20)**, 2 dB by default), never below -100 dB or above +26 dB, and a fast spin reaches OBS as a few requests over one connection, not one per tick; a touch section on that dial can show the same source with **OBS source volume**, which follows the fader live.
- **External plugins:** extra actions from separate programs you enable explicitly; add one from the
  app (**+** beside **Plugins** at the foot of the sidebar) by folder path or public HTTPS repository address, checked before anything is installed; declared plugin values can be selected as live information independently of actions, with validated settings per control, and a value that asks for it (`refresh_seconds`) is refreshed while it is visible; plugin actions can also show their live value on keys,
  dials and touch sections and a default picture on keys and touch sections without artwork of their own,
  and a plugin can offer presets (layouts of its own actions) that you apply
  to a new page after confirming (see
  [docs/plugins.md](docs/plugins.md)); to write one, follow the
  [plugin SDK guide](docs/plugin-sdk.html) and the starter in `examples/plugin-template` (an AI agent
  can follow [docs/SKILL.md](docs/SKILL.md)).
- **Virtual Deck:** **Menu > Virtual Deck** serves a 15-key deck in a
  web page that phones and browsers on your local network open (landscape on phones, a QR code of
  the address) after typing a password you set in the app for the session: it is kept only in
  memory, never saved, and asked for again after sdeck-plus restarts, while the port and the deck's
  own profiles are remembered. It runs the same actions as a plugged-in Stream Deck and lists who is
  connected so you can disconnect them. It is
  served over plain HTTP on your local network, so no certificate warning appears, but browsers
  mark the page "Not secure": the password itself never crosses the network (the page proves it
  knows it), while the key pictures, the presses and the login cookie can be read by others on the
  network, so use a long passphrase. It is off at every launch, and anyone on your network with
  the password can run that deck's actions, including commands. Validated with automated tests
  and headless browsers only, not yet on real phones; see the
  [Virtual Deck documentation](https://aldosilvestre.github.io/sdeck-plus/virtual-deck.html#virtual-deck).
- **System tray** with optional start at login.
- **Light and dark GTK themes** following the desktop.
- **Configuration backup and restore** through a single readable metadata-only export file (no base64);
  images, sounds and other files use relative references and stay local.

## Installation

Requirements: the Rust stable toolchain, a C toolchain, `pkg-config`,
`glib-compile-resources`, GTK 4.8 or newer, libudev development files and a
StatusNotifierItem tray. On Arch Linux:

```sh
sudo pacman -S gtk4 base-devel
```

Install for the current user (no root; files go under `~/.local`):

```sh
curl -fsSL https://raw.githubusercontent.com/aldosilvestre/sdeck-plus/main/install.sh | bash
```

A published GitHub release tagged `vX.Y.Z` is required, and the `version` in that release's `Cargo.toml` must equal `X.Y.Z` (otherwise the installer stops before building). With `curl` and GNU
`tar` available, the installer downloads the latest release and builds it with
`Cargo.lock`. Sources, build output and the temporary Cargo cache are removed
on success, failure or interruption; only the binary, launcher, icon and license
are installed. Existing Cargo caches and checkouts are not removed.
To pin a release, append `-s -- --tag vX.Y.Z` to `bash` in the command above
(or use `--tag=vX.Y.Z`); this option is rejected in checkout mode.

For the default `~/.local/bin/sdeck-plus` installation, **Menu > Updates**
offers **Update** after finding a newer stable release. Only pressing it runs
that release's installer from GitHub, pinned to the detected tag. After success,
choose **Restart now** when ready; the old instance releases the device before
its replacement starts. Packages under `/usr` (including pacman/AUR installs)
must be updated with their package manager (remove the other copy before
switching between `install.sh` and a package; **Start at login** follows the
remaining executable); checkouts and custom prefixes show
manual-install guidance instead. See the [update documentation](https://aldosilvestre.github.io/sdeck-plus/install.html#updates)
for execution limits and failure handling.

Uninstall using the same prefix/data settings; your configuration is kept:

```sh
curl -fsSL https://raw.githubusercontent.com/aldosilvestre/sdeck-plus/main/install.sh | bash -s -- --uninstall
```

Alternatively, clone the repository and run `./install.sh` to build that checkout
(without requiring a published release), or `./install.sh --uninstall` to remove
it. To try it without installing, run `cargo run` from the checkout.

### Device access (udev rule)

Your user needs permission to open the device's HID node. If access is denied, an
administrator has to install the repository's rule file,
[`udev/70-sdeck.rules`](udev/70-sdeck.rules). It grants the logged-in user access
to the product ids of every supported model (one line each) with `TAG+="uaccess"`
and nothing else. It can be installed in either of two ways:

**With one command (downloads the file and writes it with `sudo`):**

```sh
curl -fsSL https://raw.githubusercontent.com/aldosilvestre/sdeck-plus/main/udev/70-sdeck.rules | sudo tee /etc/udev/rules.d/70-sdeck.rules >/dev/null
```

**Or copy it by hand:** read [`udev/70-sdeck.rules`](udev/70-sdeck.rules) first, then copy
it to `/etc/udev/rules.d/70-sdeck.rules`, for example from a checkout of the repository:

```sh
sudo install -Dm644 udev/70-sdeck.rules /etc/udev/rules.d/70-sdeck.rules
```

Either way, reload the rules and reconnect the device afterwards:

```sh
sudo udevadm control --reload-rules && sudo udevadm trigger
```

The installer prints these commands when it finds a device your user cannot open, and the
AUR packages ship the rule (no manual step). sdeck-plus itself never changes permissions.

Some actions need optional tools such as `mpv`, `wpctl`, `wtype` or `wl-copy`, and keyboard actions
need `/dev/uinput` access. See [Install](https://aldosilvestre.github.io/sdeck-plus/install.html#install)
for the full list and installer options.

## Documentation

- [Features](https://aldosilvestre.github.io/sdeck-plus/#features) and
  [Actions](https://aldosilvestre.github.io/sdeck-plus/#actions): what each part does.
- [Documentation](https://aldosilvestre.github.io/sdeck-plus/docs.html): pick a task, or search every page.
- [Install and upkeep](https://aldosilvestre.github.io/sdeck-plus/install.html): requirements, installer options, udev
  rule, updates, backup and restore, tray and startup.
- [Keys and dials](https://aldosilvestre.github.io/sdeck-plus/controls.html): actions, timers, live information, touch
  strip, profiles, pictures and text.
- [Your model](https://aldosilvestre.github.io/sdeck-plus/models.html): one section per model (controls, sizes, product
  ids, preview and validation status), several devices at once and the **Current**
  selector, and per-model data; [DEVICES.md](DEVICES.md) explains how models are added.
- [Virtual Deck](https://aldosilvestre.github.io/sdeck-plus/virtual-deck.html): a phone or browser as a deck, and its
  security.
- [OBS and plugins](https://aldosilvestre.github.io/sdeck-plus/obs-plugins.html): connect OBS Studio, add and remove
  plugins.
- [Fix a problem](https://aldosilvestre.github.io/sdeck-plus/troubleshooting.html): device not detected, shortcuts,
  missing files, configuration errors.
- [Develop](https://aldosilvestre.github.io/sdeck-plus/development.html): checks, documentation screenshots, real-device
  checks, data files and code organization.

The site is published from [`docs/`](docs/index.html); changes are tracked in
[CHANGELOG.md](CHANGELOG.md).

## License

sdeck-plus is distributed under the [MIT license](LICENSE).
Copyright (c) 2026 Aldo Silvestre. The license also appears in **About**.
