# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

## [2.2.0] - 2026-12-27

Version 2.2 rebuilds the main window as a guided workspace, where edits save themselves and
everything answers much faster.

- **Guided window:** pick a page in the sidebar, click a control on the preview of your Stream
  Deck and follow **What it does**, **How it looks** and **When it runs**. The profile tabs, the
  Action library and the Inspector are gone.
- **No Save button:** what you change on a control saves itself (typed text after a short pause),
  and **Undo** or Ctrl+Z takes back the last 50 changes of the session.
- **Much faster:** on a Stream Deck +, a page change went from 0.27 s to 0.03 s in the window and
  from 0.09 s to 0.04 s on the device, and opening from 0.9 s to 0.4 s (approximate, measured with
  simulated devices).
- **Documentation site:** seven topic pages with one search over all of them.
- **Your files open as they are:** there is nothing to convert from an earlier version. The file
  formats are the same as in 2.1.0, so 2.1.0 can still open what 2.2.0 writes.

### Added

- **Guided workspace:** a sidebar with profiles, pages and folders as a tree, with a miniature of
  every page and each profile's application rule; the path of the shown page above the deck; and
  a panel that walks the selected control through **What it does**, **How it looks** and
  **When it runs** beside a large live preview.
- **Search the actions where you assign them:** step 1 holds one searchable list of the built-in
  actions, plugin actions and dial presets, filtered by category, with suggested and recent ones
  first. An action that does not fit the selected control says why.
- **A guide on empty pages:** three short steps, worded for the connected model, with quick starts
  (**Play / pause**, **Mute**, **Switch scene**) on the first free key.
- **Undo history:** the last 50 changes of the session (action, options, button text, pictures and
  **Remove**), from the **Undo** button, the *Saved* message or **Ctrl+Z** outside a text field.
  Undo never writes over a later change.
- **Closing asks before anything is lost:** if the disk did not take an edit, closing the window
  or quitting asks **Close without saving?** and lists what is not in the file; **Cancel** keeps
  the window open and **Close anyway** loses it. A window that only hides to the tray asks
  nothing. After an import whose files cannot be read back, closing does not wait for saves that
  will not happen.

### Changed

- **Autosave replaces Save binding.** Choices and switches save at once; typed text saves after a
  short pause, on Enter and when you leave the field. An unfinished form keeps the previous
  binding and says what is missing. Saving never runs an action; **Test action** still does.
- **Whole-strip gestures belong to the strip:** a touch section offers **Tap** and **Hold**;
  Flick and the swipes are set on the whole strip.
- **Button text is in plain sight** in step 2: position, alignment, orientation, font and size,
  beside the live preview, with no separate Save.
- **The profile tabs, the Action library and the Inspector are gone.** Profiles, pages and folders
  are managed from the sidebar, whose foot holds plugins, OBS Studio and the current device; a
  folder's menu also links it to the selected key.
- **Connection and messages:** the header shows the connection badge, and clicking it says what it
  means with the USB ids. A line above the deck shows what an action did and the running timer;
  problems that need no decision are banners under the header, and a configuration that cannot be
  opened fills the window with the file to repair.
- **One look for popovers, dialogs and messages:** only deleting, replacing or losing something,
  and adding a plugin, open a window of their own; the rest are popovers or messages in place.
  Forms keep what you typed when you switch to another window. Multi action steps and the shortcut
  key reference are popovers, the reference with a search box. Notes no longer have a coloured
  stripe on one side.
- **Delete confirmations name what they delete and count what goes with it.**
- **One name for each control everywhere:** **Key**, **Dial**, **Touch section** and **Touch
  strip**, in tooltips, screen-reader names, the picture list, messages and errors; no more
  *Button*, *Encoder*, *Touch zone* or *Touchpad section*.
- **Pages are shown by their own name** wherever they are chosen or named (Go to profile or page,
  return destinations, summaries and messages), as *Base / Power Menu*, with the page number,
  *Power Menu (2)*, when pages of a profile share a name. A renamed page no longer appears there
  under the name it was created with.
- **Faster window and device.** The window answers page and profile changes much faster and
  opens faster, and every model gets its pictures sooner. On a Stream Deck +, a page change went
  from 0.27 s to 0.03 s in the window and from 0.09 s to 0.04 s on the device, and opening from
  0.9 s to 0.4 s. On a + XL, a page change went from 0.46 s to 0.09 s in the window and from
  0.31 s to 0.11 s on the device, and opening from 1.4 s to 0.7 s. Live information takes about
  a quarter (+) to over a third (+ XL) less processor time. Times are approximate, measured with
  release builds and simulated devices on the developer's computer; real devices and other
  computers will differ.
- **Documentation site reorganized** into seven topic pages with one search over all of them;
  old `docs.html` addresses still lead to their content.

### Fixed

- **A save that fails part-way no longer leaves half the change in place:** an edit is now all or
  nothing.
- **A write the disk refuses is no longer treated as saved:** the message says so and the control
  goes back to its previous settings, or the window shows what the file holds. While the disk
  keeps refusing, the message names what may not be in the file.
- **Undo of a weather location** puts the previous one back, or none, and stays on offer when it
  cannot be written. Exports work after it: a configuration with no location set is exported
  without one.
- **A save made during a configuration import or a key swap** could write over what they were
  changing; the edit now waits, and is applied only if the control did not change meanwhile.
- **An unsaved edit is no longer dropped silently** when you change event or page: what is
  complete is saved to the control it was typed for.
- **Editing a dial or touch control no longer drops a setting written by a newer version** of
  sdeck-plus for the same control on the keypad page.
- **Two writers of one configuration folder** (another copy of sdeck-plus, or an import) wait for
  each other instead of mixing writes, and a leftover temporary file never blocks a save.
- **A deck that connects gets each picture once**, and nothing is sent to one that was unplugged.
- **A control whose plugin or action is unavailable** shows **Choose a plugin** instead of
  another plugin's name, and choosing any plugin, the first listed too, replaces it. A change of
  the installed plugins never changes what a control is bound to. One bound to a plugin that is
  turned off says so, for an action and for live information. Showing such a form again, by
  switching information back on or choosing the kind again, stores no other plugin and never
  moves its settings to one.
- **A touchscreen page action dragged onto a key or a dial** is refused, as **Multi action** is,
  instead of assigning another action.

## [2.1.0] - 2026-12-22

Version 2.1 brings the OBS actions in step with Elgato's own OBS Studio plugin and lets plugins
and live information do more.

- **OBS:** thirteen new actions complete the actions of Elgato's OBS Studio plugin, two live
  information types, the **OBS audio signal meter** and **OBS source volume**, show an audio
  source's level, a dial of the Stream Deck + or + XL can raise and lower an OBS source's volume
  and toggle its mute, and an OBS audio source is now chosen from a list of the sources OBS
  reports instead of typed.
- **Plugins and live information:** a plugin value can keep itself up to date and be chosen
  without an action, live-information bindings can be independent of any action, and a plugin
  is told which way and how far a dial turned.
- **`touchscreen.json` fix:** a `touchscreen.json` that holds information-only bindings on a touch
  section or a dial is now stored as format version 4, and the start-up message for a file that
  cannot be opened names `touchscreen.json` instead of `layers.conf`. 2.0.0 cannot open a
  `touchscreen.json` that holds information-only touch bindings; use 2.1.0 or later once you have
  them.

### Added

- **OBS volume and mute on a dial:** a dial of the Stream Deck + or + XL can drive an OBS audio
  source. In the **Binding** tab, select the dial and bind **Action** > **More actions** >
  category **OBS** > **OBS input volume up** to **Clockwise**, **OBS input volume down** to
  **Counterclockwise** and **Toggle input mute** to **Press**. Those three actions now choose their
  source from the **OBS audio source** dropdown (the one the OBS information types use) instead
  of a typed name; a saved source OBS does not list stays chosen and marked **(not in OBS now)**,
  and the form of a multi action step keeps the typed name. A turn moves the source's volume by the
  step (**Step (dB, 1–20)**, 2 dB by default) **once for every tick** of the turn, so turning faster
  moves the fader further (three ticks of 2 dB are 6 dB), never below -100 dB or above +26 dB, the
  limits OBS accepts; a press toggles the source's mute. A fast spin is not one request per tick:
  the turns that wait together are added up on the action worker and sent as one `GetInputVolume`
  and `SetInputVolume` over one connection that is kept between turns (closed after ten idle
  seconds), so OBS is neither flooded nor logging a connection per tick; a spin that comes back to
  where it started, or a fader already at the end it is turned towards, asks OBS nothing. A touch
  section on the same dial that shows **OBS source volume** for the source follows the change.
  Saving the bindings never runs them. Stored actions are unchanged (`InputVolume`,
  `ToggleMute`): a key bound to them still makes one step per press.
- **Plugins are told which way and how far a dial turned:** an action a dial turn runs now gets
  an optional `dial` field in its `invoke` request, `"dial":{"direction":"clockwise","ticks":3}`
  (`counterclockwise` the other way; `ticks` is 1 to 10000), so one action can raise on
  clockwise and lower on counterclockwise and scale its change by the ticks. A key press, a dial
  press, a touch and **Test action** send the request exactly as before, without the field;
  `protocol_version` stays 1, and a plugin that never reads `dial` is unaffected. The plugin worker
  adds up the turns of one binding that wait while a plugin runs into one request with the summed
  ticks (a sum of zero runs nothing, order is kept), so a fast spin is not one process per tick.
  A preset's dial `turn` keeps being placed on both directions, and now receives both. Documented in
  `docs/plugins.md`, the plugin SDK guide and `docs/SKILL.md` (`PluginRegistry::invoke` with
  `InvokeOptions::dial_turn`, guarded by `tests/plugin_sdk.rs`).
- **OBS source volume, and OBS sources chosen instead of typed:** in the Action library's **Binding**
  tab, **Information type** (under **Show live information on the key**) now offers **OBS source
  volume** after **OBS audio signal meter**. It shows the fader level of one OBS audio source, the
  slider position of its mixer, not the signal: the realistic speaker object, the volume as a
  percentage (OBS's volume multiplier times 100, rounded; a boosted fader shows its real percentage
  with the bar stopping at full), a bar of that level and the source's name, drawn like the built-in
  **Volume and mute** and on keys, touch sections and the Neo's information window alike. A muted
  source shows the grey speaker with the red cross; a source OBS is not reporting (OBS not running,
  or no such source) shows `--`. It reads the level with `GetInputVolume` and `GetInputMute` and
  follows the `InputVolumeChanged` and `InputMuteStateChanged` events, so moving the fader in OBS
  updates the picture. Both OBS types, the volume and the existing signal meter, which is unchanged,
  now choose their source from a new **OBS audio source** dropdown instead of a typed name. It lists
  the audio inputs OBS reports (`GetInputList`, keeping the inputs that answer
  `GetInputAudioTracks`, so a camera is left out), read on a worker and refreshed when OBS creates,
  removes or renames an input. A source a binding already names stays selected, marked **(not in OBS
  now)**, even while OBS is offline or does not list it, and is never dropped. While OBS is not
  connected the dropdown is disabled with the line **Connect OBS to list its audio sources**. The
  app asks OBS only while the dropdown is on screen. The volume is stored as its own information
  kind (`obs_volume`); the signal meter's stored rows (`obs_meter`) are unchanged, and a
  `layers.conf` that holds a volume still loads in an earlier build as an unknown information
  binding kept verbatim. Saving or pressing an information-only binding runs nothing and changes
  nothing in OBS.
- **Live plugin values:** a plugin value can now keep itself up to date and can be chosen without
  an action. A value in a plugin's manifest may carry `refresh_seconds` (a whole number of
  seconds, 1 to 3600): while a key, dial or touch section that shows it is visible on the active
  page of a connected Stream Deck, the app asks the plugin again at that interval. It never asks
  while the previous query of that control is unanswered, skips a refresh when the query queue is
  busy so key presses are never delayed, shows `--` for a failed query and asks again at the next
  interval, and stops when the page changes, the binding is removed, the plugin is disabled or
  removed, the device disconnects or the app quits. A value may also carry its own `settings`
  (the same fields and limits as an action's); it then appears directly under **Information** in
  the Binding editor (**Plugin display value**) with no action, with its settings kept per
  control, and is queried with the existing `query` request (no `invoke`, protocol version 1).
  Values reached through an action's `display` and plugin manifests without the new keys behave
  exactly as before, and saved information bindings load unchanged. An app build that predates
  these keys rejects a manifest that uses them. The validator lists each value's refresh interval
  and settings, and `examples/plugin-template` gains a small `clock` value that refreshes every five
  seconds (see `docs/plugins.md` and the plugin SDK guide).
- **Independent live-information bindings:** the Binding editor can select an enabled plugin's
  declared display value with that action's manifest-validated settings, or a read-only OBS audio
  signal meter of a source chosen from OBS's own list (see below). These are stored as information, not as a
  `Choice` or a no-op action; an information-only key press invokes no plugin action and changes no
  OBS mute or volume. Missing or disabled plugins' saved display bindings remain intact and are not
  queried until enabled. Existing action bindings, plugin manifests and built-in `info` rows keep
  their format and behavior.
- **OBS actions in step with Elgato's OBS Studio plugin:** thirteen new actions under
  **More actions > OBS** complete the list of Elgato's plugin; record, record pause, stream,
  scene, source and mute were already there. **Toggle replay buffer**, **Start replay buffer**,
  **Stop replay buffer** and **Save replay** (the replay buffer must be enabled in OBS);
  **Switch scene collection**; **Control media source** (a media source name and a **Playback**
  command: **Play / pause**, **Restart**, **Stop**, **Next** or **Previous**; **Play / pause**
  pauses a source that is playing and plays it in any other state); **Toggle studio mode**,
  **Set preview scene** and **Transition to program** (the last two need Studio Mode on);
  **Toggle source filter** (a source and a filter name); **Take screenshot** (OBS's own screenshot
  of its output, saved where OBS saves its screenshots); **Set scene transition**; and
  **Add chapter marker**, which needs OBS 30.2 or later and a recording format that supports
  chapters (Hybrid MP4). Names must match OBS exactly. Actions saved by earlier versions are
  stored exactly as before.

### Fixed

- **A clear message when `touchscreen.json` cannot be opened, and the right file named:** an older
  sdeck-plus (2.0.0) that opened a `touchscreen.json` saved after information-only bindings
  (live information on a touch section or dial with no action) stopped at start-up with "Could not
  open layer configuration: Invalid touchscreen configuration: missing field `action` at line 201
  column 13. Check permissions and repair layers.conf ...", although `layers.conf` was fine and
  there was nothing to repair. The file is now written as **version 4** while any control in it has
  information or a delayed return but no action (merged sections are covered by 4 too), so an
  older build refuses it by version instead of failing inside its reader; a file without such a
  control keeps version 2 or 3, byte for byte. A version 2 or 3 file that already has such
  controls is still read as it is, is not rewritten just by opening it, and is saved as version 4
  the next time it is written. A `touchscreen.json` with a version higher than this build knows is
  refused with "touchscreen.json was written by a newer sdeck-plus (format version N, this build
  reads up to 4); update sdeck-plus to open it", even when it also has fields this build does not
  know; the file is left untouched and saving stays disabled. The start-up message for a
  touchscreen failure now says to check `touchscreen.json` (and to update sdeck-plus when it was
  written by a newer version) instead of `layers.conf`; a `layers.conf` failure keeps its wording,
  and when both fail it names both. If you used a development build from before 2.1.0 that wrote
  version 2 files with information-only bindings, 2.0.0 still cannot read them: update to this
  version.

## [2.0.0] - 2026-12-19

Version 2 gives the app a new look and rounds out plugin support.

- **New look:** the icons of your bindings are realistic, shaded objects drawn on their own, with
  no rectangle behind them, on the keys, the touch strip, live information and the preview's
  dials. Plugin items in the Action library are laid out like the built-in categories, the window
  opens a little wider, and the library keeps a strip for its scrollbar so the bar never covers a
  control. It builds on the Studio editor layout introduced in 1.3.0.
- **Plugin support:** a plugin can now be removed from the app, together with its bindings on
  every Stream Deck, its folder and its config folder. Each plugin's item has its switch, its
  Details and its Remove button in one row, then its actions and its ready-made bindings in two
  groups. This completes what plugins gained in 1.3.0: presets, merged touch sections and default
  pictures.

### Added

- **Remove a plugin from the app:** every plugin's item in the Action library, enabled or not,
  has a quiet red trash icon button (tooltip "Remove plugin…", the same icon the profile rows use)
  in the row of its opened item, right beside the **Details** (ⓘ) button: switch, On/Off, ⓘ,
  trash. It is there as soon as the app starts with plugins already installed, without pressing
  Update plugins. It asks first, naming the plugin's folder, its config folder
  (`~/.config/sdeck-plus/plugins/<id>/`, where plugins keep settings and tokens) when there is one,
  and how many bindings will be deleted on how many pages; Cancel is the default and changes
  nothing. Remove then deletes, in this order, every binding that uses the plugin on every
  Stream Deck model (selected or not, connected or not; a multi action loses only that plugin's
  steps, and goes when none of its action steps is left; artwork and button text stay), the
  plugin's folder (an enabled plugin is disabled first) and its config folder (a symbolic link
  there is removed, never followed). Every model's configuration is checked first: when one cannot
  be saved, nothing is removed and the message names the model; a failure after that says exactly
  what was already removed. While a plugin is being added or removed, another removal or install
  is refused and says so. There is no undo; installing the plugin again starts it disabled.

### Changed

- **Plugin items in the Action library:** each plugin's item is laid out like the built-in
  categories and is less crowded. Its header shows the name with a muted **Off** while the plugin
  is disabled and a warning mark while a command it requires is missing (the tooltip names it),
  instead of "(disabled)" after a cut-off name, then the count and the chevron (a long name
  ellipsizes at the end, and its tooltip gives it whole). Inside, one row holds the **On/Off**
  switch that replaces the "Enable <plugin> (v…)" check box, a **Details** (ⓘ) button and, right
  after it, the red trash icon button that removes the plugin (the plugin tools are 28 px quiet
  icon buttons); while it is off, a single line reads "Only enable plugins you trust.".
  The long legends moved into popovers beside the library: **Details** shows the safety warning,
  the full name, version, ID, folder and each requirement as Found, Missing, Optional, not found
  or Not checked (the inline **Requires** list and its "Missing:" lines are gone), a preset's name
  shows its description, what Apply would create or why it cannot be applied, and malformed
  plugin folders are one "2 plugin folders skipped" line after the items whose popover gives each
  reason. The plugin's actions follow under an **Actions** label, one line each, and its presets
  under a **Bindings** label, with a keypad-page icon and an **Apply** icon button instead of the
  captioned **Apply…**; they cannot be dragged. Opening any item of the list, a plugin or a
  built-in category, scrolls the library so its header and the start of its body show (the header
  to the top when the whole item does not fit, otherwise just enough to show all of it); closing
  an item never scrolls. A disabled plugin with
  presets still lists its **Bindings**, dimmed, with Apply off ("Enable the plugin to apply.")
  instead of hiding them. The list keeps its order (the built-in categories first, Basic to OBS,
  then the **Plugins** heading with the plugin items), and **Add plugin** and **Update plugins**
  stay icon buttons in the Action library's title row. Enabling, Apply and Remove ask and behave
  as before, actions are still dragged or clicked onto a control and dimmed when they do not fit
  it, and no file changes.
- **Binding icons are realistic objects, with no rectangle behind them:** on keys and touch
  sections, in the window preview, on the device and in live information, each of the 60 icons is
  now a dimensional picture of its object, drawn in code (no bitmaps, icon theme or generated
  images): solid shapes with light-to-dark gradients in the family colour, a lit bevel, a specular
  highlight and real-object detail: the classic loudspeaker symbol made solid (a glossy box, a steel
  cone flaring to the right and bold sound waves: three, two or one for volume up, the reading and
  down), headphones, a studio microphone with grille, yoke and stand, beveled glossy play, pause,
  stop and skip buttons, a red record lens in a chrome ring, an OBS monitor with a play mark, a
  shaded globe, a terminal with a prompt, glossy application tiles, a keycap, a stopwatch, a folder
  with a sheet in it, a plug with metal prongs, a chip, a memory stick and a thermometer, and the
  rest of the vocabulary. The weather icons are redrawn and keep the colours of the real thing (a
  white cloud, a golden sun, blue drops, a yellow bolt), so no two read alike. A muted speaker or
  microphone is the same grey object with a glossy red cross or slash. Each object stands alone and
  fills the slot the layout gives it (about 56 px on a 120 px key): no chip, plate or rectangle
  behind it, only a thin dark contour and a soft shadow so it reads over black, vivid or light
  artwork. Touch sections lose their see-through tile too: only the object and its text are drawn
  over the strip or your artwork, and the captions keep their soft dark shadow so they stay legible
  over any of them. The preview's dial knobs show the same object (24 px, about half the knob
  across, centred, in its own colours) instead of a thin line glyph. Below 24 px (the menus and the
  gesture badges) the simple two-tone line glyphs stay, because detail collapses there; the 72 px
  keys of the smaller models draw the objects too. Those line glyphs use one stroke weight plus one
  heavier weight and keep at least 1.25 px of stroke, and every icon is centred on its drawn shape.
  Keys follow an 8 px grid: the object up top, the action summary (up to two bold lines) under it
  with at least 8 px to the bottom edge, mirrored under top text; touch sections put the object at
  the left with the caption centred on it, and a merged section centres object and caption as one
  group between its page indicators. Plugin actions get their own plug icon instead of the "More"
  dots (which stay on the More actions row). Which icon an action gets, the captions and every
  stored file are unchanged: icons are still derived when drawing.
- **Live information draws the same objects:** the volume, microphone, audio device, input device and
  Now playing readings, and every other reading that draws a glyph (brightness, CPU, memory,
  temperature, weather, OBS), now draw the same realistic object as an action's icon, at the same
  size and place on that key or touch section, so the speaker and the microphone changed too. The
  value, bar, device name, or title and artist sit where an action's caption sits, centred on the
  object (a merged section centres the group; keys start the reading under the object, and a long
  device name folds into two lines ending in an ellipsis). The red cross of a muted speaker and the
  slash of a muted microphone are part of the grey object, an inactive reading draws it grey,
  scrolling titles, values, bars and page indicators work as before, and a Now playing application
  icon takes the object's place. The time and date, countdowns and the Neo's information window keep
  their layouts. Nothing stored changes.
- **A little wider window and library:** the window opens at 1150 x 884 (it was 1120 x 884) and the
  Action library is 270 px wide (it was 250 px): the extra 20 px is an empty strip at its right
  for its scrollbars (see Fixed), so the content has the room it had and the preview beside it
  gains 10 px. The smallest window the panels allow is 20 px wider (about 935 px).

### Fixed

- **The Action library's scrollbar no longer covers its controls:** the scrollbar is drawn over
  the right edge of the list and grows when the pointer reaches it, so it sat on top of the drag
  grips, the chevrons and the ends of the rows and headers, and a click aimed at one of them landed
  on the bar instead. The library now keeps a 20 px strip at its right for its scrollbars (in the
  Actions, Dials and Binding tabs, and for the search box, the title row and the tabs), and
  everything in it ends before that strip. A test checks every kind of row in every tab, scrolled
  to the top, the middle and the bottom, at the default and the smallest window, for the Stream
  Deck + and the + XL, with the scrollbar at its widest, so it cannot come back.

## [1.3.0] - 2026-12-16

### Added

- **Plugin default images:** a plugin's `manifest.json` can name default background pictures with
  `image`, at the top level (every action) and/or on an action (that action only; it wins over the
  top-level one): PNG, JPEG or SVG files inside the plugin folder, at most 4 MiB each. Keys and
  touch strip sections bound to an action of an enabled plugin show the picture, in the window and
  on the device, where you assigned no artwork: your own artwork (and a Stream Deck Classic key's
  share of the page background) always wins. Button text and plugin values are drawn over it, and
  the "More" icon is not. SVG pictures, a plugin's or your own artwork, are rasterised at the key's
  or section's size. The picture is never copied into your configuration, and a disabled or missing
  plugin shows none.
- **Merged touch sections:** on the Stream Deck + and + XL, neighbouring sections of a touch page
  can be merged into one wider section with one tap, one hold and one picture, and split again:
  select a section and use **Merge with next** or **Split** under the Touch page row. A merged
  section keeps its first section's tap, hold and picture; when the sections it takes in have a
  tap, a hold or a picture, the app lists exactly what will be removed and merges only after you
  confirm. Splitting keeps everything on the first section. The dials under a merged section keep
  their own bindings, but their live information is not drawn on it. In the window and on the
  device the merged section is one cell, and a touch anywhere on it runs its binding. While a
  touch page has merged sections, `touchscreen.json` is written as version 3, which earlier
  versions cannot read (without merges it stays version 2); exported configurations carry the
  merges unchanged.
- **Plugin presets:** a plugin can ship ready-made layouts of its own actions on keys, dials and
  touch strip sections (`presets` in its `manifest.json`). The sidebar item of an enabled plugin
  lists them, each with its description and an **Apply…** button. Apply shows what will be created
  and every binding, and only after you confirm creates a new keypad page named after the preset
  ("Streaming 2" when that name is taken) in the current profile and, when the preset has dials or
  touch content, a new touch page with its merged sections; both are then shown. No existing page
  is changed, and nothing is applied when you install, enable or browse a plugin. A preset that
  uses a key, dial or touch section your Stream Deck lacks cannot be applied and says which. A
  dial's turn action is placed on both turning directions.

### Changed

- **Studio editor layout:** the configuration window is now three panels under a one-line header
  and a profile bar: the searchable **Action library** on the left (the Actions, Dials and Binding
  tabs, with **Add plugin** and **Update plugins** beside its title), the preview of the shown
  Stream Deck in the middle and an **Inspector** on the right. The profiles moved from the vertical
  rail at the left into a bar of tabs above the panels (PROFILES and **+** first, OBS and the
  connection badge at its right end), and the connection text, the Virtual Deck badge, the update
  indicator, the **Current** selector and **Menu** share one header row. The page arrows, the page
  title, the page tools and the model's name sit above the preview, and the **Touch page** row and
  the **Merge with next** / **Split** row under it. The Inspector names the selected control with
  its event and action ("Press · Shortcut"), shows its settings and keeps **Save binding**, **Test
  action** and **Remove binding** as captioned buttons at its foot, visible while the form scrolls.
  The setup help (**Menu > Help**) uses the new names. Every action, profile, page, device and
  editing path works as before; no configuration file changes.
- **Panels that keep their width:** the Action library is 250 px and the Inspector 298 px wide
  whatever is selected. Closed drop-downs and long plugin names end in an ellipsis (the lists and
  tooltips show them whole), an "Enable <plugin>" check wraps, the Type text **Insert key** buttons
  take two rows (Enter, Tab and Esc, then the arrows), the audio output and input pickers show
  **Refresh** under them, and each Multi action step takes two lines, with Move up, Move down, Edit
  and Remove on the second. Each panel scrolls up and down inside itself, never sideways, and a
  narrow window no longer scrolls the content sideways: the preview scales with the window instead,
  from 0.6x to 1.35x (the Stream Deck Classic and the Virtual Deck never past 1x), and the window
  cannot be made smaller than the panels need (about 907 px wide and 437 to 484 px tall, depending
  on the model), so neither side panel is ever cut off.
- **Look:** cyan primary buttons, selection ring, check boxes, switches and selected tabs replace
  the violet ones, on slightly darker surfaces; the window content meets the window edges, and the
  preview stands on a dotted canvas between the panels.

### Fixed

- **Tray menu Quit icon:** Quit now carries its own picture instead of asking the tray host for
  the `application-exit` theme icon, which some icon themes lack, so the icon no longer shows empty.

## [1.2.0] - 2026-11-29

### Added

- **Virtual Deck in a web page:** the switch **Menu > Virtual Deck** serves a 15-key deck (five
  columns, three rows, with a 480x272 background picture) that phones and browsers on the local
  network open at `http://<lan-ip>:8765/`. It runs through the same hub, actions and two-second
  key hold as a plugged-in Stream Deck, is listed as "Virtual Deck" in the **Current** selector
  while on (its device preview is titled "VIRTUAL DECK"), and keeps its own profiles in
  `devices/virtual-classic/`, so it runs beside any plugged-in Stream Deck. The switch is off at every launch;
  turning it on starts the server (no browser window opens by itself: use **Open** or the QR code)
  and shows the header badge "Virtual Deck on · N viewers"; turning it off (or quitting) stops the
  server and removes the device. The first time it is turned on after sdeck-plus starts, the switch
  stays on and a form below it asks for a password for the session ("Set a password for this
  session. It is forgotten when sdeck-plus closes.", a plain note rather than a warning; 8 to 128
  characters, "At least 8 characters.", "At most 128 characters.", "The passwords do not
  match."); nothing runs until **Save and turn on**, which starts the server and the device (if it
  cannot, for example on a busy port, the switch stays on and the form says why), and **Cancel**,
  or turning the switch off, turns it back off. The server never starts without a password. The
  password is never written to disk: once the deck is on, the app holds only a verifier derived
  from it (salt, iterations and two keys) in memory, turns the deck off and on again with it
  without asking, and forgets it when sdeck-plus closes.
  Everything else is remembered: `virtual-deck.json` in the config folder (0600) keeps the port
  only, and the Virtual Deck's profiles, pages, bindings and pictures stay in
  `devices/virtual-classic/`. Password fields, in the app and on the web login, hide characters as small bullets and reveal
  them with an eye button.
- **Menu section for the Virtual Deck:** while on, the menu shows a QR code of the page address
  (never the password) with **Copy** and **Open**, **Change…** for the session's password (in memory
  only; it asks first, because "Changing the password disconnects every viewer."), the **Port** (default 8765, 1024 to
  65535; Enter moves the server and the new port is remembered, the old server keeps running if the
  new one cannot start) and **Viewers (n)**: each page's browser, address and start time with a
  **Disconnect** button, which ends that login. The header's connection line reads "Virtual
  Deck — served at <address>" instead of USB ids. The web pages are titled "Virtual Deck" too.
- **The deck page:** keys first, filling a phone held sideways (no zoom, no page scroll, safe
  areas, several fingers at once, no context menu on a long press) and usable with a mouse; a bar
  fills to the two-second hold; one menu button holds the status, **Full screen** (where the
  browser offers it) and **Leave**; it says when the connection is lost or the deck was turned off,
  disconnected or its password changed, and asks to turn a phone held upright. It cannot keep the
  screen on: browsers offer the Screen Wake Lock only to HTTPS pages. The login page needs
  JavaScript ("This page needs JavaScript to log in.") and says how many tries are left.
- **Plain HTTP with a challenge-response login:** the server speaks plain HTTP and WebSocket on the
  local network, with no certificate, so no browser shows a certificate warning page; browsers do
  mark the page "Not secure" and may warn on its password field. The password never travels: the
  page asks `POST /login/start` for the salt, the iteration count and a single-use server nonce
  (valid 30 seconds), computes PBKDF2-HMAC-SHA-256 (200,000 iterations) in its own JavaScript
  (`crypto.subtle` is missing on plain HTTP), sends only a proof to `POST /login/finish`
  (SCRAM-SHA-256 style) and checks the server's proof in return. The key pictures, the presses and
  the session cookie still cross the network readable, and a recorded login lets someone test
  password guesses offline, so use a long passphrase. Limits: five wrong passwords per address,
  then 30 seconds; at most eight viewers; at most eight unfinished connections per address; 50 key
  presses a second per viewer (releases always arrive); size limits and deadlines on every
  request. The server listens on every IPv4 interface. Anyone on the network who knows the
  password can press the keys and run their actions, including **Command**. A settings file
  written by an earlier development build that still holds a password (an Argon2id
  `password_hash`, or a `salt`, `iterations`, `stored_key` and `server_key` verifier) keeps its
  port; those fields are ignored and dropped the next time the file is saved (**Save and turn on**
  or a port change). The login is a session cookie named `sdeck_http_session`; the login page
  moves to the deck only once the browser shows it kept that cookie, and otherwise says "Could not
  log in." with "This browser did not keep the login cookie. Allow cookies for this address, then
  try again." Validated with automated tests (a real server on 127.0.0.1, the login page's
  JavaScript run with Node.js against it, the login and deck pages in headless Chromium as an
  Android phone against it, the GTK menu on an off-screen display) and headless browsers at phone
  sizes only; **not yet tried on real phones**. New dependencies: `ring`, `getrandom` and
  `qrcode`.

### Fixed

- The Virtual Deck's login no longer returns to the password page after the right password in a
  browser that had opened an earlier development build served over HTTPS (seen on an iPhone with
  Safari and on a PC with Brave). That build left a `Secure` cookie named `sdeck_session`, and
  browsers never let a plain HTTP page replace a `Secure` cookie of the same name nor send it over
  HTTP, so the new login cookie was dropped and the deck page was never served. The session cookie
  is now `sdeck_http_session`, and the login page says so when a browser keeps no login cookie.

- A keypad background no longer breaks the Stream Deck Classic's device preview: the Background
  bar's thumbnail made the device take the picture's own size (a 1920x1080 picture turned the
  348x250 Classic into 2057x1282). A picture of any size now fills only the bar's 42x24
  thumbnail and each key's share, on the Classic and the Virtual Deck alike.

- The **Audio input device** live reading now shows when the microphone is muted: its microphone
  icon is crossed out and dimmed, like **Microphone volume and mute**. Before, it read only the
  device name, so muting the microphone (for example with a dial's **Toggle input mute** press)
  changed nothing on that key or strip section.

## [1.1.0] - 2026-11-20

### Added

- **Stream Deck Classic, XL, Mini and Neo support** (VID `0x0FD9`): the Classic / MK.2 family
  (PIDs `0x006D`, `0x0080`, `0x00A5`, `0x00B9`; 15 keys), the XL (`0x006C`, `0x008F`, `0x00BA`; 32
  keys), the Mini (`0x0063`, `0x0090`, `0x00B3`, `0x00B8`; 6 keys) and the Neo (`0x009A`; 8 keys,
  2 touch buttons and an info window) are detected and driven like the + and + XL, alone or with
  other models: key pictures, actions, profiles, folders and pages, the editor and a preview of
  each model. Each keeps its data in `devices/<id>/`. The window hides what a model lacks (Dials
  tab, touchscreen pages, strip settings), and the editor refuses a dial or the strip by name
  ("The Stream Deck Classic has no dials."). All four are implemented from Elgato's HID
  documentation and validated with simulated devices only; **real-hardware validation is
  pending**, as no unit was available. The original Stream Deck (`0x0060`) is not supported.
- **Stream Deck Mini protocol:** the Legacy Mini family: its 65-byte input report, 80x80 BMP key
  pictures in 1024-byte reports with a 16-byte header, and its own brightness report. The key
  numbering (from 1) and the transposed pictures follow the open-source drivers that run on real
  Minis, because Elgato's page leaves them open; both are unverified, and whether a Mini keeps up
  with a scrolling title (about 190 KB/s per key as BMP) is unknown.
- **Stream Deck Neo touch buttons:** each keypad page gives the two touch buttons their own
  action (Press only; a touch runs it once), stored as `tb:1` and `tb:2` rows in `layers.conf`.
  They have no hold action, live information, multi action or picture.
- **Stream Deck Neo info window:** each keypad page shows its own picture and live information
  (time and date, now playing, volume, weather, ...) on the 248x58 window, and a running timer's
  countdown; the picture is the page's strip-background artwork and the reading a `window` row in
  `layers.conf`. The window runs no action and takes no button text.
- **Stream Deck Classic background:** a picture per keypad page behind the 15 keys (480x272 JPEG,
  sent with Update Full Screen Image); a key without a picture of its own shows its part of it.
  Stored in a new `keypad-background.conf` beside the artwork manifest and carried in bundles.
  Quitting does not clear it (brightness 0 hides it), and builds made before it refuse to import a
  Classic bundle that carries a background.
- **One documentation section per model** (controls, sizes, product ids, validation status and
  known limits) with its preview image (`preview-classic.png`, `preview-xl.png`,
  `preview-mini.png`, `preview-neo.png`), linked from the landing page's device cards. Each
  section has a **Simulate it** command (`SDECK_SIMULATE_MODEL=<id>`) that opens the real window
  with that model simulated, over scratch folders.
- **Multi action:** **More actions > System > Multi action** runs several actions from one key
  press or key hold (not dials or the touch strip) in strict order: each step starts only after the
  previous one finished (a command when its process exits, an application once it is launched, a
  plugin action when the plugin answers). A list of 1 to 16 steps, at least one an action, with
  optional waits of 10 ms to 60 s (milliseconds or seconds) that never block the window or other
  keys. Steps can be any action except None, another multi action, the timers and the touchscreen
  page actions; Go to profile or page and the page/folder actions only as the last step. The editor
  shows a numbered step list with Move up, Move down, Edit step and Remove step per row, plus **Add
  step** and **Add wait** dialogs; editing or saving never runs a step, and Save refuses an invalid
  list with a sentence. The first failing step stops the rest with the toast "Multi action stopped
  at step <n>: <error>"; the status line says "Multi action started." and "Multi action
  finished.", a page return starts after the last step, and pressing the key again while it runs
  is ignored. Sounds, files, pages and folders named by steps follow links, export/import, page or
  folder removal and folder renames like single actions. It is stored in the existing `feature-v1`
  row within the 4096-byte action limit ("Multi action is too large to store"); older builds keep
  the row unchanged without showing or running it. There is no per-step timeout: a command that
  never ends keeps that key's sequence busy (and, like a single Command, the action worker) until it
  ends. New `sdeck-multi-symbolic` icon on keys and in menus.
- **Keys inside Type text:** a Type text action can press keys at any point of its text, like a
  small macro: `{Enter}`, `{Tab}`, `{Esc}`, `{Up}`, `{Down}`, `{Left}` and `{Right}` (in any letter
  case), so `user{Tab}password{Enter}` fills a login form and sends it. Under the Text field, the
  **Insert key** buttons (Enter, Tab, Esc, ↑, ↓, ←, →) put a key at the cursor and a muted
  line shows what is typed ("Types: user ⇥ password ⏎"), in the binding editor and in a multi
  action step. `{{` types a literal `{`; any other brace is typed as written. An existing text that
  contains one of these tokens or `{{` now presses that key or types a single brace; write
  `{{Enter}` to type the word `{Enter}` itself. With `wtype` each part of the text is one run
  with the keys after it, in order; without it or its virtual keyboard each part is pasted and
  each key pressed physically. **Press Enter after text** and the stored action are unchanged.

### Changed

- **Connection text for six models:** with nothing connected the header reads "No Stream Deck
  connected — plug one in" (its tooltip lists every product id); a connected model names only the
  controls it has ("Stream Deck Classic connected — keys are live"); the not-found message lists
  each model with all its product ids. The udev rule and the installer cover every supported
  product id.
- **Descriptions name every model:** the package descriptions (`Cargo.toml`, both PKGBUILDs), the
  packaged desktop entry's comment ("Configure Elgato Stream Deck devices on Linux") and the About
  text ("Configure and control Elgato Stream Deck devices on Linux.") no longer name only the
  Stream Deck + or + XL.
- **Brightness, sleep and blank per protocol family:** the feature reports come from the model's
  protocol family; the + and + XL send the same bytes as before.
- **Unknown control kinds are kept:** a `layers.conf` row for a control kind this version does not
  know (written by a newer version) is now kept unchanged, never run, written back and dropped only
  with its layer, instead of being removed; a `touchscreen.json` holding one stays untouched with
  saving disabled.
- **Undo a removal from its toast only:** Remove binding no longer leaves an **Undo remove**
  button or a "Control configuration removed." status line; the toast alone says it, and its
  **Undo** stays usable for 10 seconds (plain success toasts still close after 5). Selecting another
  control keeps it; a later Remove or message replaces it, and an expired Undo can no longer run.
- **Messages in a top-center toast only:** binding and plugin-install results and errors no longer
  show as a line below the Add plugin and Update plugins buttons, so the tabs sit right under
  them; they appear in the toast, which now opens at the top center of the window.

### Fixed

- **Simulated devices window:** it now uses the app's own icons instead of the system icon theme
  (it runs under another application id, so GTK did not add the app's icon path).
- **Microphone readings show a microphone:** the live information for **Microphone volume and
  mute** and **Audio input device** drew a speaker (or headphones for a headset microphone); it now
  shows a microphone, grey with a red slash while muted.
- **Start at login after reinstalling:** the login entry kept naming the previous executable
  (for example `/usr/bin/sdeck-plus` after moving to `install.sh`, or the reverse with the pacman
  package), so the session skipped it after a reboot while the tray still showed it on.
  `install.sh` now repoints an existing entry at the installed executable, and the app repoints an
  entry whose executable no longer exists at itself when it starts.
- **Type text works in any window, terminals included:** the text is now typed through a Wayland
  virtual keyboard with `wtype`, so it no longer depends on each application's paste shortcut and
  leaves the clipboard alone. Ctrl+V was a literal-insert prefix in terminals (only "^M" appeared),
  and no paste chord works everywhere (kitty with `clear_all_shortcuts` showed "<S-Insert>").
  Without `wtype`, or when the compositor lacks its virtual-keyboard protocol, it falls back to
  the clipboard and primary selection plus Shift+Insert.

## [1.0.0] - 2026-11-15

### Added

- **Prebuilt Linux binary on the release:** the GitHub release now carries
  `sdeck-plus-1.0.0-x86_64-linux.tar.gz` (the binary, launcher, icon, udev rule, license, README and
  an `INSTALL.md` with the manual install steps) and its `.sha256`, plus an Arch Linux package
  `sdeck-plus-1.0.0-1-x86_64.pkg.tar.zst` for `sudo pacman -U` (the tarball is not a pacman package). It is built on Arch Linux and links GTK 4 dynamically, so it needs x86_64,
  glibc 2.39 or newer and GTK 4.8 or newer; elsewhere build from source with the installer.

### Changed

- **Readable status colours:** warning, success and error text on its tinted badge, banner or
  message reaches 4.5:1 in both themes (the light theme's three tones are a little darker, the dark
  error a little lighter), and the destructive row of the key menu keeps readable text on hover.
- **Bigger help button:** the information icon next to a field is now a 24 x 24 px target (was 20 x 20).
- **Light shadows on light popovers:** in the light theme the form, folder and help popovers now use
  the light theme's soft shadow instead of the dark theme's heavy black one.
- **Fields clear of the scrollbar:** in the settings form, dropdowns and fields no longer run under the
  overlay scrollbar.
- **Clearer folder link wording:** the chain action on each Page folders row is now "Link folder <name>
  to selected key or dial" (was "… to control"), and the popover's hint reads "Link saves navigation
  on the selected key or dial without opening it."
- **Taller default window:** the main window now opens at 1120 x 884 (it was 1120 x 700).
- **Action catalog: search only:** the catalog offers just the search box above its categories; the
  "Drag an action onto a key or a dial, or click to assign it to the selected control." hint above
  it is gone (each action keeps its own drag tooltip).
- **Quieter PROFILES heading:** the rail's PROFILES heading is regular weight in a dimmer grey
  (new `desk_faint` token: dark `#858e98`, light `#6b7682`, 4.6:1 on the rail) so it reads as a
  label, not a control; the "+" New profile icon keeps the full ink colour.
- **Documentation matches the new buttons, popovers and dialogs:** every screenshot is regenerated, every `<img>` width/height equals its PNG, the docs describe popovers without a Close button, the Edit profile dialog without Delete profile, the flat page-bar buttons, the toast Dismiss and the rounded-rectangle catalog filters, and `design/system.md` / `design/system.html` record the values now in `src/ui.css`.
- **Popovers and dialogs follow the approved artboards:** every popover has a 1px edge, radius 12, 6px padding and no arrow. OBS settings, Button text and Page folders lose their title bar and Close button: a bold title and a muted subtitle now head the body (12px inner padding), and Escape or a click outside dismisses them (Button text keeps its autohide off so the native font dialog cannot dismiss it, and closes on Escape or its button). Rows of the Menu, dropdown lists, the dial event menu and the new key context menu (a command row, no longer an outlined button) are 38px high with padding 8px 10px, radius 8, a hover fill and a selection row with an inset violet edge; separators are 1px with a 6px margin. Dialogs (delete, discard and import confirmations, the artwork error, page name, New and Edit profile, Setup help, Updates, Shortcut reference) share radius 12, 14px padding, a 16px bold title and one right-aligned row of natural-width buttons: **Cancel** with its Esc hint (Close for help and the error), then the primary or danger action. Edit profile keeps Save changes as its primary and no longer has a Delete profile button: the profile row's trash icon deletes, with the same confirmation. The toast padding is 8px 8px 8px 16px.
- **Floating window under Hyprland:** when the main window is shown (first launch and each time it is shown again from the tray), the app asks Hyprland over its command socket to make that window floating at 1120x884 (clamped to the monitor's usable area) and centered, so the tiled window no longer forces a horizontal scroll. It happens once per show and only while the window is tiled; a window already floating (for example by your own window rule) or later resized by hand is left alone. Outside Hyprland, or if the socket fails, nothing happens. No Hyprland configuration is edited.
- **Buttons follow the approved artboards:** every button is now 34px high with the field fill, a 1px control edge, radius 8 and a 6px icon-label gap; flat buttons lose their grey outline (transparent fill and border until hovered); destructive buttons read as danger (error text, tinted fill, error edge, bold) instead of red text only; icon-only buttons are 34px squares; pressed and selected buttons show the selection fill with an inset violet edge. The page bar's Previous, Next and Parent are separate flat icon buttons (no linked segment), and Folders, New page, rename and delete are flat. Popover and dialog structure, the hardware preview and the editor heading row are unchanged.
- **Profile rows with their own Edit and Delete:** the Organize button and its menu are gone. The **+** beside PROFILES is the only New profile control (same dialog, tooltip and accessible name), and each profile row now ends with small pencil and trash icons: the pencil ("Edit Studio") opens the existing Edit profile dialog for that row's profile without switching to it, the trash ("Delete Studio") opens the existing delete confirmation for it. Base keeps a disabled trash ("Base cannot be deleted."). Clicking a name still switches profile; Cancel or Esc leave everything unchanged. OBS, the only tool left, sits above PROFILES without a TOOLS heading. The rail is wider (234px, was 166px) so names keep room beside the icons, which moves the side-by-side minimums of the Actions catalog to about 940px (1070px for the + XL), from 872px and 1002px. Documentation screenshots replace the Organize menu capture with the profile rail.
- **Menu back in the header:** the Menu button now sits at the far right of the header, level with the SDECK-PLUS title, instead of in the rail's TOOLS group (which now keeps only OBS). Its icon, caption, tooltip and items (Help, Updates, Import, Export) are unchanged, and the Updates entry and update indicator still work. The header now has two rows: the title row (title, update indicator, the Current selector when two devices are connected, immediately left of Menu) and the connection detail under it.
- **Actions catalog stays beside the preview:** in a narrower window the catalog no longer drops below the hardware preview, so an action can always be dragged onto a key or dial. The two columns stay side by side (the catalog shrinks from its natural width to a 250px minimum; the Actions/Dials/Binding tabs and the live-information caption shrink or wrap to allow it) and, below about 872px (1002px for the + XL), the content area scrolls horizontally instead of stacking. The preview, the editor under it, the fixed rail and drag-and-drop are unchanged.
- **Fixed profile rail:** the rail spans the window height and never scrolls. Top-down it holds the connection badge, a TOOLS heading with Organize and OBS, then a PROFILES heading with a compact **+** New profile button beside it (the same dialog as Organize > New profile), then the profile names; nothing sits at the foot. Organize, OBS, Menu and New profile each have a tooltip and accessible description saying what they do. Only the content column scrolls. (Superseded in part: Organize and the TOOLS heading were removed; see "Profile rows with their own Edit and Delete".)
- **Editor toolbar:** Save, Test and Remove stay visible while a tall editor form scrolls (the heading row is fixed above the form).
- **Editor toolbar:** Save binding, Test action and Remove binding now sit in the editor card's heading row, level with "Configuring: …", as in the approved design; their icons, tooltips, accessible names and behaviour are unchanged. The status line, Undo remove and the plugin buttons stay at the top of the right-hand panel.
- **Deletion confirmations:** deleting a profile, page, folder or touchscreen page asks `Delete “name”?` with what goes with it (a profile lists its page and binding counts) and ends "This cannot be undone."; the buttons are **Cancel** (Esc) and a red **Delete**. The import confirmation uses the same layout.
- **Menu popover:** the Menu (in the header) is now a compact headerless list (no title row or Close button); its items and Escape/outside-click dismissal are unchanged.
- **Organize menu:** a red **Delete profile** row after a divider opens the same confirmation for the shown profile; it is disabled for Base. (Superseded: the Organize menu was removed; see "Profile rows with their own Edit and Delete".)
- **Organize menu:** the Organize tool is now a compact menu with **Edit profile** and **New profile** rows. Each opens its form in a dedicated modal dialog (Esc closes it); profile creation, editing, validation and deletion work as before. (Superseded: the Organize menu was removed; see "Profile rows with their own Edit and Delete".)

- **Documentation screenshots:** regenerated for the profile rail, the Organize command menu and its
  Edit/New profile dialogs, headerless menus and banners; the generator now also writes
  `organize-menu.png`, and every image's width/height matches its PNG.
- **Feedback:** toasts start with a tone glyph and keep the message in ink; a success toast has no
  Dismiss button (it hides itself), an error keeps one. Inline status messages are banners with a
  tone glyph and ink text instead of coloured text.
- **Microphone icons:** Input volume up/down and Mute microphone now show microphone icons
  (`input-volume-up`, `input-volume-down`, `input-mute`) instead of speaker icons.

### Added

- **Microphone (audio input) controls:** **Input volume up** and **Input volume down** (1-100%
  step, default 5%, raising capped at 100%, always saved with the action), **Mute microphone** and
  **Change audio input** (rotate through connected `Audio/Source` devices or fix one by its stable
  name), all on `@DEFAULT_AUDIO_SOURCE@`. Output actions are unchanged. New live information
  sources **Microphone volume and mute** and **Audio input device**, and a **Microphone** preset in
  the Dials tab. A `layers.conf` using these actions is not readable by builds older than the one
  that keeps unknown actions.
- **OBS input volume:** **OBS input volume up/down** change a named OBS input by 1-20 dB (default
  2) through `GetInputVolume`/`SetInputVolume`, clamped to OBS's -100..+26 dB.
- **Plugin values on keys and the touch strip:** a plugin action that declares a `display` now
  shows the value its plugin reports (headline, optional detail, optional level bar) on the key,
  dial zone or touch section it is bound to, in the window and on the device, through the
  live-information drawing path. Nothing is stored and no choice is added to the live-information
  list: an explicit live-information choice and a running countdown win, a disabled plugin leaves
  the control as it was, `...` shows until the first answer and `--` when the plugin fails.
  Queries run on their own plugin worker with its own bounded queue (a refresh burst never makes
  a key press fail as busy), with the 5 s deadline, when the layer or page changes, the device
  connects, the plugin list changes, or an action of the same plugin finishes.
- **Plugin display values (host side):** a plugin manifest may declare `values` (id and label, at
  most 16) and an action may name the one it shows with `display`. A new `query` request asks the
  plugin for it and returns a headline (1-32 characters), an optional detail (at most 64) and an
  optional 0-100 level, under the same limits as an invocation (`PluginRegistry::query`,
  `QueryOutcome`, `PluginError::NoDisplay`). The Add plugin preview data and `plugin_validate`
  list the values, and `plugin_validate --query <action>` runs one query. Saved bindings and
  stores are unchanged; showing the value on keys and the touch strip comes separately.
- **Agent skill file:** `docs/SKILL.md` lets an AI agent write, test, validate and hand off an
  sdeck-plus plugin (it never enables the plugin); `tests/plugin_sdk.rs` checks it against the code.
- **External plugins:** separate programs add actions without recompiling the app. Each valid
  plugin is its own item under a **Plugins** heading of the Actions catalog, with an explicit
  **Enable** check box (nothing is enabled by default), a generated settings form, and an
  **Update plugins** icon in the binding toolbar that rereads the plugin folder. A supervised
  host starts the plugin once per press with a cleared environment, bounded output and a fixed
  5 s deadline, in its own process group that is killed afterwards, on a dedicated worker, and
  never retries. Process separation is **not** a sandbox: plugins run with your privileges (the
  notices now say plainly that no administrator rights are involved).
- Optional manifest `requirements` (commands, services, files): shown in the plugin's sidebar
  item; only commands are looked up on `PATH` and the app never installs or runs anything.
- `plugin_validate` example (`cargo run --offline --example plugin_validate -- <dir>`) checks a
  plugin project without running it; its explicit `--invoke` mode runs the plugin once.
- **Plugin SDK:** a guide for plugin authors (`docs/plugin-sdk.html`, linked from the
  documentation and the site map), the host contract in `docs/plugins.md`, and a copyable starter
  project in `examples/plugin-template`. A test keeps the guide's limits equal to the code's.
  Limits: the Discord plugin has never been verified against a live Discord or Hyprland session,
  and on the MeRGBW light only power-off was observed to work (TG609).
- **Add plugin dialog:** an **Add plugin** button (+) in the binding toolbar, next to
  **Update plugins**, adds a plugin from an absolute folder path or the `https://` address of a repository.
  Before anything is installed the candidate is checked with the validator's rules (manifest,
  executable confinement, limits, no symlinks; missing commands only warn) and previewed with its
  id, version, source, downloaded commit, files, actions and requirements. Install never enables
  the plugin; replacing an installed id needs an explicit **Replace** and disables it until it is
  enabled again. Installs run one at a time and closing the dialog cancels.
- **Shared install library** (`sdeck_plus::plugins::{parse_source, stage, install}`): repositories
  are fetched only over HTTPS with the system `git` (shallow clone of the default branch, no
  submodules, hooks, LFS or user git configuration, 60 s deadline, 32 MiB ceiling, `.git`
  removed); `plugin_validate` now uses the same staging, so both report the same problems.
  Limits: only public HTTPS repositories with the plugin at the repository root; no SSH, branch
  or tag selection, removal from the app or automatic updates. A real HTTPS clone is not exercised
  by the automated tests (a fake git and a local repository only), and keyboard and screen-reader
  behaviour of the dialog was not verified with real input.
- **Return to the previous profile:** a profile with an auto-switch application has a new
  **Return to the previous profile when focus leaves** check (off by default; enabled only while
  the application field has text). When on, the profile that was shown before the application took
  over comes back once focus matches no profile, instead of Base. A tab you pick yourself is kept,
  and a previous profile that was deleted or needs another application falls back to Base.
  `organization.json` gains an optional `return_to_previous` list that is written only when some
  profile uses it.

### Changed

- **Profile rail:** profiles move from a horizontal tab strip to a vertical rail at the left. It is
  the same at every window width: the connection badge, the Organize and OBS tools (kept at the top
  so their popovers stay reachable in short windows), then the profile names (long names are
  ellipsized). The default window is now 1120 x 884 (it was 1000 x 700) so the + XL still sits beside
  the action catalog.
- **Action catalog groups:** Multimedia is grouped into Media, Output, Input and Files, with
  the headings hidden while searching.
- **Connection badge in the rail:** the "Not connected" / connected badge moves from the header to
  the top of the profile rail as a small labelled pill. The header keeps the title, the connection detail line, the model selector, updates and
  the menu.
- **Confirm dialogs:** the title and explanation read left-aligned and the cancel button shows its
  keyboard hint (`Esc`) after its caption, in the discard, delete and import confirmations.
- **Undo in the toast:** removing a binding now shows "Control configuration removed." with an
  **Undo** action in the toast (the same undo as the toolbar's **Undo remove**, which stays).
- **Menus:** the Menu popover (Help, Updates, Import, Export) and the dial event menu list compact,
  left-aligned, borderless rows that fill on hover and show the focus ring.
- **Overlay and feedback look ("compact command"):** popovers, tooltips and help popovers use a 12px
  radius and one shadow, tooltips are small labels, selected popover rows show the violet selection
  edge, the toast is a pill, and every feedback message (binding status, text editor, profile and
  OBS forms, plugin notices) reads as a tinted banner for errors, warnings and successes, always with
  words; inside a toast the message keeps the pill's spacing.
- The **Plugins** heading of the sidebar is always visible and, with no plugins, shows a hint
  about the toolbar's Add plugin button and the plugins folder.
- The **Add plugin** dialog has a new look: a header row with a Close button, a **Folder |
  Repository** selector that adapts the hints and Browse, and a plugin card (monogram, version, id
  and source chips, files, size and commit, collapsible actions and requirements) with the
  run-with-your-privileges warning and the replace notice pinned above the footer. Errors appear
  in a callout. Behaviour is unchanged.
- The demonstration plugins now live in their own local Git projects, `sdeck-plugin-discord` and
  `sdeck-plugin-mergbw` (no remote repository published yet), each declaring its dependencies.
  Their manifests need a build that knows `requirements`; older builds reject unknown fields.

- Documentation: the OBS section of the documentation now lists every OBS action (explicit
  start, stop, pause and resume recording, start and stop streaming, input mute, source
  visibility); the README and the landing page now mention the optional return to the previous
  profile, plugin values on controls, the two-second key hold and Close application; the
  development notes list `verify_streamdeck --button-text`.

### Removed

- The `extensions/` folder and the two demo-plugin integration tests (`discord_extension`,
  `mergbw_extension`) are gone from this repository; their coverage moved to the plugin projects'
  own tests and the validator.

### Fixed

- **Bindings this build cannot read are no longer deleted.** A `layers.conf` row of a kind
  this build does not know (a `feature-v1` action of an unknown variant, an unknown action
  prefix, or live information of an unknown source) used to be logged as `removed=` and
  dropped on the next save. It is now kept unchanged, not executed and not shown, written
  back byte-identical on every save, and logged once as `kept=` in `button-errors.log`. It is
  dropped only when that control is bound again (or its information changed) or its layer is
  deleted. Malformed rows of a known kind are still removed and logged. A `touchscreen.json`
  with such an action is treated as unreadable: it is left untouched and saving stays
  disabled, with a message saying why. Configuration bundles carry kept rows through export
  and import unchanged.

## [0.2.0] - 2026-11-10

Support for the Stream Deck + XL and for several Stream Decks at once (package version `0.2.0`).

### Added

- **Stream Deck + XL support** (VID `0x0FD9`, PID `0x00C6`): 36 keys (9x4), 6 dials and a
  1200x100 touch strip with 6 sections. The app detects the connected models automatically.
  The XL is implemented from Elgato's HID documentation and validated with a simulated device;
  **real-hardware validation is pending** because no Stream Deck + XL was available.
- **Several Stream Decks at once**: every connected device runs its own configuration live
  (pictures and input actions). A **Current** selector in the header appears only while two or
  more different models are connected and chooses which model the window configures; with one
  model or none there is no selector. Two devices of the same model share that model's profiles
  and mirror each other. Each model keeps its own profiles, pages, bindings and artwork; the
  Stream Deck + keeps its data directory unchanged and the XL uses
  `<data>/sdeck-plus/devices/plus-xl/`. Only `tray.json`, `updates.json` and the new
  `device.json` (last model shown) are shared. Simultaneous operation was validated only with
  simulated devices; it has not been tested with two real Stream Decks.
- Configuration bundle **format 5** records the model. Importing a bundle made for the other
  model is refused with a clear message.
- A model registry (`src/device_model.rs`, guide in `DEVICES.md`) with the Stream Deck Classic,
  XL, Neo and Mini described from Elgato's HID documentation as *planned*: discovery never
  matches them and they are not supported yet.
- Per-model preview images in the documentation (`preview-plus.png`, `preview-plus-xl.png` and
  `main-window-xl.png`) and a two-device window (`main-window-two-devices.png`), generated by the
  documentation screenshot generator.
- **Volume up** and **Volume down** take a step of 1 to 100 percent (default 5%, as before),
  chosen in the action editor and shown in the binding summary when it is not 5. Dial turns
  still apply one step per event. Bindings with the default step are saved exactly as before;
  a `layers.conf` saved with a custom step cannot be read by older versions (default steps
  remain readable).

### Fixed

- **Remove binding** clears the whole control (a key's press and hold, a dial's press, turns
  and exact ticks, a touch area's gestures) with its page returns and live information, so a
  dial no longer looks configured after Remove; one **Undo remove** restores all of it.
  Applying a dial preset also drops the page return and live information of the events it
  replaces.
  Undo refuses, changing nothing, when the control was edited after Remove.

### Compatibility and downgrade

- Bundles exported by this version are format 5; older versions cannot import them. Older bundles
  (versions 1 to 4) are Stream Deck + bundles and still import into the + configuration.
- The Stream Deck + data directory is unchanged. The XL keeps its own folder under `devices/`;
  importing into the + configuration preserves it.
- The udev rule gains a `00c6` line for the Stream Deck + XL and now lives at `udev/70-sdeck.rules`
  (renamed from `packaging/70-sdeck-plus.rules`; the name no longer mentions a model). The installer prints one
  command that installs that file from the repository, and the AUR packages install it as
  `/usr/lib/udev/rules.d/70-sdeck.rules`. A rule installed by hand as `70-sdeck-plus.rules` keeps working; remove
  it when adding the new file to avoid a duplicate.
- Real-hardware validation of the Stream Deck + XL and of running several devices at once is
  pending; only the Stream Deck + alone has been tested on hardware.

### Changed

- The connection text names the connected models ("Stream Deck + XL connected", "Stream Deck +
  and Stream Deck + XL connected", "Stream Deck + or Stream Deck + XL not connected").
- README, the site, `DESIGN.md`, package descriptions and the desktop file describe both models and
  the XL's validation status.
- The stable AUR PKGBUILD pins the SHA-256 of the published release tarball instead of `SKIP`.

## [0.1.0] - 2026-11-09

First release (package version `0.1.0`).

### Fixed

- Release installer rejects an archive whose `Cargo.toml` package version differs from
  the requested tag (`Unsafe release archive`, nothing built); release tags must match
  the package version. The check ignores a version hidden behind a multi-line string
  (such manifests are rejected) and accepts a `[package] # comment` heading.
- The in-app updater forwards a custom `RUSTUP_HOME` to the installer's cargo, and a
  known newer release stays visible (indicator and Update button) while a later check
  runs or fails.

### Added

- **AUR packaging, prepared but not published.** `packaging/aur/sdeck-plus` (pinned
  release tarball, checksum `SKIP` until the `v0.1.0` tag exists) and
  `packaging/aur/sdeck-plus-git` (VCS source) each carry a PKGBUILD and `.SRCINFO`,
  plus a shared desktop file and a `uaccess` udev rule for the Stream Deck +.
  Nothing was uploaded; `packaging/aur/README.md` lists the release-time steps.

### Changed

- **Updates moved to the menu.** The update controls now live in a modal
  **Menu > Updates** dialog (between Help and Import) instead of the Help dialog,
  and the header "Update available" indicator opens it. Behavior is unchanged;
  the dialog is not scrolled, and long installer output is shortened with an
  ellipsis (full text in the tooltip). Help returns to its setup steps only.

- **Explicit updates from Help.** Default per-user installations now offer Update
  for a detected stable release. The app downloads that tag's installer over
  bounded HTTPS and runs it as a file on an owned worker with a clean environment
  and a pinned `--tag` argument. Checks and duplicate updates are blocked while
  running; failures report the real exit code and bounded output. Quit terminates
  and joins the process group, allowing ten seconds for cleanup. Success offers
  Restart now; the replacement starts only after normal shutdown releases HID
  and the application bus name. Package-manager, checkout and unknown copies
  show guidance instead. Nothing installs or restarts automatically.
  The standalone installer accepts `--tag vX.Y.Z` or `--tag=vX.Y.Z` in release
  mode only; its default latest-release and checkout behavior remain unchanged.

- **Release update indicator.** Help now includes Updates with a manual check,
  status and a saved automatic-check setting (on by default). A newer stable
  GitHub release shows a text indicator beside the connection badge. Checks
  run on an owned worker with bounded HTTPS responses; automatic checks are
  suppressed for six hours after completion and can be disabled. Invalid
  preferences are preserved. Checking never runs an installer and no release data is saved.

- **Install without a checkout.** Run
  `curl -fsSL https://raw.githubusercontent.com/aldosilvestre/sdeck-plus/main/install.sh | bash`
  to download and build the latest published GitHub release (`vX.Y.Z`; a published
  release is required). Downloaded sources, build output and an isolated Cargo
  cache are removed on success, failure or interruption. Only the per-user
  binary, launcher, icon and license remain; existing caches and checkouts are
  preserved. Checkout installation still works. Uninstall with
  `curl -fsSL https://raw.githubusercontent.com/aldosilvestre/sdeck-plus/main/install.sh | bash -s -- --uninstall`;
  configuration and profiles are kept.

- **Artwork target picker lists only touch targets.** Appearance now offers the
  touch-strip background and the four touch zones; key images use the key's
  right-click popover. The documentation text and its screenshot match.

- Documentation site: regenerated all native screenshots for the current interface
  and added captures of the timer countdown on a key and the Hold 2 seconds editor.

- **Optional exclusive two-second key hold.** Configure a key's short action,
  then select **Hold 2 seconds** and assign a separate catalog action, such as
  **Cancel timer**. A short release runs only the short action; reaching two
  seconds runs only the hold action, with no action on release afterwards.
  Catalog assignment to the same key preserves the selected short/hold mode
  instead of overwriting the short action. Removing the hold binding restores
  immediate key-down behavior. Primary artwork and live information remain independent.

- **Countdown on the initiating key.** A timer started with a physical keypad key
  shows its remaining time on that key and the GTK preview (`mm:ss` below one
  hour, `hh:mm` from one hour onwards). It stays on its original page and survives
  artwork refreshes and device reconnects. Completion or cancellation restores normal
  artwork, button text or live information. Test action and non-key controls still
  start timers without claiming a key; completion notifications and chimes are unchanged.

- **Reference-only configuration exports.** Version 4 exports contain no image,
  sound or other file contents, including key, touch-strip and zone backgrounds.
  Configuration entries are readable UTF-8 text, never base64. File targets keep their basenames under
  `./imagenes/`, `./sonidos/` or `./archivos/`, without original parent paths or
  symlink destinations. Import resolves these folders under the local app data
  directory, preserves local files/links and allows missing references. Legacy
  v1/v2/v3 imports remain supported. Duplicate target basenames cancel export;
  command text, application arguments, URLs and OBS credentials remain verbatim.

- **Website redesign.** The GitHub Pages site is now a landing page
  (`docs/index.html`) and a documentation page (`docs/docs.html`) sharing
  `docs/assets/site.css` and `docs/assets/site.js`, with light and dark themes
  (system default plus a remembered toggle) and asymmetric layouts. The landing
  page has an interactive Stream Deck + preview (keys, touch strip with two
  touch pages and dials that describe their actions and animate demonstration
  readings), a capabilities grid, alternating feature rows, a screenshot gallery
  with a keyboard-operable lightbox, tabbed action categories and copy buttons
  on code. Install, Configuration and Development moved to the documentation
  page, which adds a sticky table of contents with scroll-spy and a filter over
  its sections. Old `#configuration` and `#development` links forward to the new
  page, README links point there, the sitemap lists both pages and a 404 page
  was added. Animations respect reduced-motion preferences and every page works
  without JavaScript.
- **README simplified.** The README now covers only what sdeck-plus is, why
  it exists, its key features, installation and one main-window screenshot.
  Configuration, behavior details and development material (checks,
  screenshot regeneration, real-device checks, event API, code organization)
  moved to new Configuration and Development sections of the website, whose
  Install section now lists every requirement and installer option.
- **Button text popup.** A line under the title names the edited key and page
  ("Key 3 on “Everyday / Page 1”"). One 3x3 Position grid replaces the two
  alignment rows, and orientation is a linked pair of icon toggles. The
  preview draws the text on the key's real background: its artwork, else its
  action icon tile, else the neutral key. Save text is enabled only for valid
  changes, Remove text appears only for saved text, an "Unsaved changes" hint
  tracks the draft, Ctrl+Enter saves, and a warning appears when the text does
  not fit the key (saving is still allowed).
- **Page folders popover.** Folders are listed as rows with Open, Link to
  control, Rename and Delete icon actions (tooltips and accessible names
  include the folder name) instead of a dropdown with captioned buttons. The
  create row validates as you type (duplicate and invalid names are explained,
  blank names disable the add button), Enter creates, and creating keeps the
  popover open on the owning page. A page without folders shows an empty
  state.

- **Modern binding icons.** Every icon is redrawn as a duotone (a soft fill
  under a crisp round stroke) with clearer shapes for weak glyphs (toggle
  switch, beamed notes, folder with a front edge, hold progress ring, tap
  burst, snowflakes, sparkle fallback). Keys, touch sections and preview dials
  color icons by family (media violet, audio cyan, OBS red, system amber, web
  blue, navigation white) and replace the hard dark outline of icons and
  captions with a soft drop shadow. Menus keep the theme color.
- **See-through touch section tiles.** The section tile drops to 15% (10%
  over section artwork) and fades towards the bottom, with a subtler edge.
- The app always starts on the Base profile's first page instead of restoring the
  page that was active when it last closed.
- **Main window refresh.** The window fills its width (up to 1240px) and the
  hardware preview scales uniformly into spare room (up to 1.5x) without changing
  hardware coordinates, artwork or the 1000x700 no-scroll layout. The page bar
  groups previous/next/parent before the page name and keeps folders and page
  management after it, with lighter rename/delete icons; Organize and OBS are
  frameless. The header states the connection in plain language with a colored
  badge, moving the USB IDs to its tooltip. Preview dials show their assigned
  action and the touch strip placeholder is easier to read. In the editor,
  shortcut modifiers are one row of Ctrl/Alt/Shift/Super toggles, an Options
  heading groups the return and live-information choices, the binding status sits
  under the action buttons (warning-toned while unsaved) and Appearance has a
  clear heading.

### Added

- **Now playing live information.** Keys, dials and touch sections can show
  the media playing in any MPRIS player: a violet play icon with the title
  (or the player's name) and artist, the same greyed out with a pause icon
  while paused, and a struck-through note with "Nothing playing" when no
  player plays. A playing player wins, then the paused one that played last;
  players are only read, never controlled.
- **Now playing shows the application's icon.** When the playing
  application's icon is installed (found through its desktop entry and the
  icon theme), keys and touch sections show it in full color, dimmed while
  paused, with a small play or pause badge.
- **Scrolling Now playing titles.** A playing title too long for its key or
  touch section scrolls right to left at a readable size (1.5 s pause, then
  30 px/s, looping) instead of shrinking, on the device and in the preview;
  paused titles stay still and ellipsized.
- **Rename page folders** in place from **Page folders** (Enter saves, Escape
  cancels). Layer keys, the folder's pages and nested folders are kept, and the
  owning page's links to the folder follow the new name.

- **Live information matches binding icons.** Live touch sections sit on the
  same translucent section tile as binding icons, with the icon on the left and
  value, bar and caption beside it, keeping room for page chevrons. Live
  readings draw their icons from the binding icon vocabulary (new volume,
  weather, CPU, memory and temperature icons), and key captions such as CPU,
  Memory and Temperature are no longer clipped.
- Automatic captions for website actions show only the URL host, and long
  captions wrap between words with an ellipsis instead of breaking mid-word.
- **Binding icons.** One icon vocabulary covers every action, including media,
  audio, mouse, text, page and touchscreen navigation and OBS. The Action menu
  shows an icon per type, preview dials show their action's icon on the knob,
  and keys and touch sections without artwork show the icon with a caption in
  the preview and on the device. Artwork, live information and button text
  placement are unchanged, and nothing is written to the artwork stores.
- Every delete and remove button now uses the same trash icon; Organize and
  button text have clearer icons.
- **Touch strip icons.** Touch sections without artwork show a larger icon
  beside a two-line caption on a translucent tile instead of a black box,
  leaving room for page arrows. The preview strip shows badges for swipe
  left/right, tap and hold, including the default swipe paging. More actions
  categories, actions and the Action button show specific icons, and the
  Artwork target menu marks each key or section and its assigned action.

- **Delete touchscreen pages.** A trash button beside the Touch page controls
  deletes the selected touch page and its bindings and artwork after confirmation.
  A profile always keeps at least one touch page.
- **Swipes change touch page by default.** Unbound Swipe left shows the next touch
  page and Swipe right the previous one. Any binding on the gesture overrides it.
- **Page-owned dials.** Dial press/turn actions and live information now follow
  each profile's touchscreen pages, not keypad pages or folders. Existing touch
  pages retain their edits and start with a copy of their profile's main-page
  dials; legacy records are kept. Touchscreen storage upgrades to version 2.

- **Touchscreen page indicators.** Left/right edge chevrons show available previous/
  next touch pages on the device and preview, stay visible over artwork/live info,
  and disappear at the corresponding bounds. Existing swipe bindings are unchanged.

- **Profile-owned touchscreen pages.** Touch gestures, section information and
  strip/section images stay independent of keypad pages and folders. Select the
  touch strip to add or select its pages; touchscreen-only next/previous actions
  can be assigned to left/right swipes. Distinct legacy configurations become
  separate touch pages without discarding assignments, and export/import includes
  all touch pages and their local sounds.
  Paired saves stage keypad/touch data before publication and roll back the layer
  replacement when touchscreen publication fails, keeping failed saves restartable.
  A durable recovery journal reconciles saves interrupted between file replacements
  before either store loads, preserving completed pairs and restoring pending pairs.

- **Start in tray.** A tray checkbox, on by default, makes a normal launch
  begin hidden in the tray. Launching again while running opens the window,
  and an unavailable tray still shows it. `tray.json` gains `start_in_tray`;
  files without it are read as on.
- **Live information.** Keys, dial zones and per-section touch bindings can
  show volume, audio output, brightness, time/date, weather, CPU, memory,
  temperature and OBS state. Transparent icons, bars and text share the
  production compositor and preserve the assigned artwork.
- **Configuration import/export.** The top-right Menu includes Help, Import
  configuration and Export configuration. Version-2 exports embed saved
  settings and local sounds, but image entries contain filenames only, without
  base64 image data. Import reuses local assets, validates before replacing,
  retains a backup and still accepts version-1 bundles.
- **Multimedia controls.** Play and stop owned soundboard audio, select a
  fixed PipeWire output by stable name, or rotate through the connected
  outputs on each press. Choosing or saving an output does not switch audio.
- **Delayed page returns.** A non-None binding can return to an exact page
  after 1–86400 seconds. Reusing it restarts the wait; navigation, cancellation
  and destination removal clear pending returns.

- **Swap keys by drag-and-drop.** Drag one keypad button onto another in the
  native preview to exchange their saved action, background and text on the
  current page. Empty keys can be used as destinations. The exchange is saved
  automatically without executing either action.

- **Light theme.** When the host GTK theme is not dark, `src/ui-light.css`
  overrides the `@desk_*` palette tokens, and the switch follows theme changes
  live. The silver hardware preview is identical in both modes.
- **Live input feedback on the device preview.** A held key or dial press gets
  a green outline, a dial turn flashes amber for 300 ms, and a touch tap, hold
  or flick lights the touched strip zone in cyan (the 800 px strip maps to four
  200 px zones). The highlight is drawn on the control above assigned artwork,
  so it stays visible on keys and zones with images.
- **Stronger edit indicator.** The control being configured has a 5 px violet
  ring separated from the hardware by a 2 px light gap.
- **Live profile-name validation.** Create profile is disabled for empty or
  duplicate names and the reason is shown under the field.
- **Native shortcut reference.** The Shortcut action links to a read-only
  dialog listing the canonical physical key names and the accepted aliases,
  taken from the same catalogue the parser uses.
- **Page folder count.** The Page folders menu shows the number of folders
  owned by the current page, including zero.
- **Documentation.** New README screenshots for live input feedback and the
  Organize panel (Edit profile, New profile, light theme), plus README and
  DESIGN.md updates for the points above.
- **Tests.** Native GTK test `control_feedback_tests` drives production input
  events with artwork assigned and checks the highlight classes, their
  clearing, the zone mapping and that the rendered pixels change.

### Changed

- **None by default.** Untouched controls on new profiles and pages start
  with None instead of suggesting a page switch. None can display information
  without executing an action or starting a return timer.
- **Text alignment icons.** Six Word-like line icons replace alignment
  captions while preserving grouped selection, tooltips, accessible names,
  keyboard focus and the shared live preview.
- **Current documentation and captures.** README and the documentation site
  describe the new controls, version-2 image references and configuration
  recovery. The reproducible native generator now captures 26 current
  application views, including both themes, information, audio routing,
  page returns and configuration transfer.

- **Organize popup.** Edit profile and New profile are separate tasks in a
  native stack, so only one occupies space and the popup no longer scrolls at
  640x480 or 1000x700. Long explanations moved from permanent paragraphs into
  question-mark help buttons with tooltips and click/keyboard popovers.
- **Task tabs.** The active tab is filled violet with a heavier weight and the
  inactive one is muted, so the clickable tab is no longer the brighter one.
- **Save changes.** It is enabled only when the application rule differs from
  the saved one, and never for Base.
- **Error messages.** "duplicate layer or layer limit reached" is replaced by
  "A profile named X already exists." and "Profile limit reached. Delete a
  profile to create another." The creation field is cleared after a successful
  create.
- **Page and folder management.** Organize now covers profiles only. Pages are
  created, renamed and deleted from the page bar, and folders belong to a page.
  Organization metadata is written as version 2 with stable parent-page
  references; version 1 folders migrate to their former parent's first
  surviving page.
- **Selection styling.** The old neutral selection wash is replaced by the
  violet ring described above.

### Fixed

- Starting a timer while one is active no longer restarts or replaces it. Short
  taps and other Start timer actions leave its deadline, remaining time and key
  picture unchanged; cancel it or wait for completion before starting another.
- Timer key countdowns now use compact `hh:mm` from one hour onwards and `mm:ss`
  below one hour, preventing long durations such as 7200 seconds from being clipped.
  A `hh:mm` or `mm:ss` label above the digits identifies the current units on
  both the physical key and its app preview, at approximately 60% of the digits'
  fitted font size and without an extra Remaining caption.
- An `hh:mm` countdown now redraws its key and preview once per minute, when the
  shown time changes, instead of rendering and uploading the same picture every
  second.
- Countdown timers now send a native system notification with their duration on
  completion, including while the configuration window is hidden. Cancellation
  and ignored starts do not notify or play sound. Completion also plays a theme alarm
  via optional `canberra-gtk-play`, without interrupting Play audio file actions.
  If the helper is missing or fails, the GTK bell is attempted (possibly silent);
  the completion status and notification remain available.
- A stale error colour could remain on the "Manual selection" status after a
  failed profile creation.
- Opening a page name dialog no longer enabled manual profile selection before
  the name was accepted.

### Fixed

- **Record-level configuration recovery.** Invalid and conflicting records
  in readable layer files are isolated and logged to `button-errors.log`
  while valid assignments remain usable. Unreadable files and unsupported
  headers still preserve the original file with startup writes disabled.
- **Visible runtime feedback.** Progress and error messages no longer hide
  themselves behind the feedback container's inherited visibility.
- **Compact binding forms.** Return and live-information options fit the
  existing 1000x700 layout with the base action fields. Form and Appearance
  spacing is reduced without shrinking text or controls.
- **GTK test initialization.** Headless checks avoid initializing GTK without
  a display; an advertised display must initialize successfully. Native checks
  use the current None and touch-section behavior.

### Verification

- Graphical binary tests run one case per process so GTK retains a single
  owning thread. Popup checks wait for allocated, rendered content.
- Physical HID input and live OBS were not exercised; verification used
  temporary data and command channels.
