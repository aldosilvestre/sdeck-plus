# Overlay inventory (T10, S9)

Every popover, menu, dropdown list, dialog, confirmation, file chooser entry point, toast and
banner of the app, and what each becomes in the guided workspace. Tick a row when it is built.

Line numbers are those of `HEAD` 738f1cf (`src/autosave.rs`: working tree). Other tasks are
editing `src/`, so find the named item if a line moved.

**Fates**

- **popover**: a `GtkPopover` (menu, form, list, help, tooltip).
- **modal**: a modal `GtkWindow`. Kept only for destructive or data-replacing decisions, plus the
  Add plugin review.
- **inline**: a message in place (banner, toast, field error, full-window state).
- **merged**: folded into another surface; the row names it.
- **native**: drawn by GTK or the desktop. Unchanged; only the entry point is restyled.

"Board" is `<board>#<overlay id>` (`01` = `01-popovers-and-menus.html`, `02` =
`02-dialogs.html`). The id is the button in the board's overlay bar, and `#o=<id>` in the URL.

## Header menu

| ✓ | # | Name | path:line | What it offers | What is weak today | Fate | Board |
|---|---|------|-----------|----------------|--------------------|------|-------|
| [ ] | 1 | App Menu | `src/configuration_menu.rs:42` | Help, Updates, Import configuration, Export configuration | No grouping; `...` instead of `…`; nothing tells that an update waits | popover | 01#menu |
| [ ] | 2 | Virtual Deck section: switch | `src/virtual_deck_ui.rs:393` | Turns the web deck on and off; start failures | Reads as one more menu row; no state line | popover (in Menu) | 01#menu |
| [ ] | 3 | Virtual Deck first-time password form | `src/virtual_deck_ui.rs:439` | Session notice, New password, Repeat it, Cancel, Save and turn on | The 8 to 128 rule shows only after a failure | popover (in Menu) | 01#menu |
| [ ] | 4 | Virtual Deck running details | `src/virtual_deck_ui.rs:453`, `:1240` | QR, address, Copy, Open, password state, Change…, port, viewers with Disconnect | Grows past short windows; port does not say that Enter applies it | popover (in Menu, own scroll) | 01#menu |
| [ ] | 5 | Change password form | `src/virtual_deck_ui.rs:486` | New password, Repeat it, Cancel, Change password; restart wait | Consequence appears only in a second window | popover (in Menu) | 01#menu |
| [ ] | 6 | "Change the password?" confirmation | `src/virtual_deck_ui.rs:1389` | Warns that every viewer is disconnected | A modal over a popover; a second question for one form | merged into 5 (warning above a red button) | 01#menu |
| [ ] | 7 | Setup help dialog | `src/configuration_menu.rs:58`, `src/main.rs:1003` | Four help steps that follow the model | Modal that covers the app it explains; still says "Save binding" | merged into Menu (Help page) | 02#help |
| [ ] | 8 | Updates dialog | `src/configuration_menu.rs:77`, `src/update_check.rs:192` | Status, Check for updates, automatic check, guidance, Update, Restart now, preference error | Modal for a status; "Updates" titled twice; stacked unranked buttons | merged into Menu (Updates page) | 01#updates |
| [ ] | 9 | Header update indicator | `src/update_check.rs:222` | "Update available: tag" button that opens Updates | None, only its target changes | popover (opens 8) | 01#updates |
| [ ] | 10 | Current device selector | `src/main.rs:858` | Pick the deck to edit (2+ connected); "Switched to …" | Names only; in a crowded header | popover (sidebar footer, S1) | 01#device |

## Tree (profiles, folders, pages)

| ✓ | # | Name | path:line | What it offers | What is weak today | Fate | Board |
|---|---|------|-----------|----------------|--------------------|------|-------|
| [ ] | 11 | New menu "+" | `src/studio/profiles.rs:266`, `src/feature_runtime/page_controls.rs:71` | New profile, New page, New folder | Three controls in two toolbars | popover | 01#new |
| [ ] | 12 | Profile tab Edit / Delete icons | `src/feature_runtime.rs:842` | Edit (automatic switching), Delete | Unlabelled trash beside every name; easy to misclick | popover (profile row menu) | 01#profmenu |
| [ ] | 13 | Page tools: New page, Rename, Delete | `src/feature_runtime/page_controls.rs:71` | The three page operations | Icon-only, detached from the page list | popover (page row menu) | 01#pagemenu |
| [ ] | 14 | Page folders popover | `src/feature_runtime/page_controls.rs:55`, `folder_panel.rs:84` | Count, create, open, link, rename, delete folders of the page | Two titles; four unlabelled icons per row; hides the structure | merged into the tree (folder rows and their menu) | 01#foldermenu |
| [ ] | 15 | New folder create row + validation | `src/feature_runtime/folder_panel.rs:84` | Name, duplicate / invalid message | Icon-only create button | popover (New folder) | 01#newfolder |
| [ ] | 16 | Folder inline rename | `src/feature_runtime/folder_panel.rs:363` | Enter saves, Esc or focus loss cancels | Losing focus throws the typing away without saying | popover (Rename folder) | 01#renfolder |
| [ ] | 17 | "No folders on this page yet" | `src/feature_runtime/folder_panel.rs:172` | Empty state | Only visible after opening the popover | merged into 15 (subtitle) | 01#newfolder |
| [ ] | 18 | New page dialog | `src/feature_runtime/pages.rs:52` | Page name, Create page | Modal for one field; title written twice | popover | 01#newpage |
| [ ] | 19 | Rename page dialog | `src/feature_runtime/pages.rs:52` | Page name, Save name | Same as 18 | popover | 01#renpage |
| [ ] | 20 | New profile dialog | `src/studio/profiles.rs:226` | Profile name, Create profile; then opens Edit profile | Modal that chains into a second modal | popover (name and rule together) | 02#newprofile |
| [ ] | 21 | Edit profile dialog | `src/studio/profiles.rs:217`, `src/feature_runtime.rs:480` | Profile to edit, application, return check, Save changes, state note | A profile picker inside a dialog opened from a profile; Base fields go grey | popover (from the profile menu; the picker becomes the tree row) | 01#rule |
| [ ] | 22 | Field help "New profile help" | `src/studio/profiles.rs:58` | What a new profile holds | An info button for one sentence | merged into 20 (helper under the name) | 02#newprofile |
| [ ] | 23 | Field help "Automatic switching help" | `src/feature_runtime.rs:639` | What the application rule does | Opens on hover only for the mouse | popover (hover and keyboard focus, as today) | 01#fieldhelp |

## Deck, step panel and lists

| ✓ | # | Name | path:line | What it offers | What is weak today | Fate | Board |
|---|---|------|-----------|----------------|--------------------|------|-------|
| [ ] | 24 | Key right-click menu | `src/button_text_editor.rs:443` | Add / Edit text and image… | No context line | popover (the entry opens step 2 and focuses the text field) | 01#keymenu, 01#buttontext |
| [ ] | 25 | Button text popover | `src/button_text_editor.rs:165` | Every option in "Button text options" below | A 540px form over the deck with autohide off | merged into step 2 "How it looks" (T7) | 01#buttontext |
| [ ] | 26 | Font chooser dialog | `src/button_text_editor.rs:79` | Font family | A native modal that forces the autohide workaround | popover (searchable family list; `FontChooserLevel::FAMILY` today) | 01#fontlist |
| [ ] | 27 | Dial event chooser | `src/action_catalog.rs:936` | Turn clockwise, Turn counterclockwise, Press after a drop | Does not say which action or dial | popover | 01#dialdrop |
| [ ] | 28 | Dropdown lists (destination, return to, event, action, information type and source, OBS source, audio device, scroll, media, plugin, plugin action, artwork target, touch page, wait unit) | `src/ui/binding_icon.rs:66`, `src/main.rs:3048`, `src/feature_editor/audio_output.rs:52`, `src/feature_runtime/obs_sources.rs:78` | One choice from a list; check mark; states such as "Connect OBS to list its audio sources" | Long lists have no search and no "no match" state | popover (search past 8 rows) | 01#list |
| [ ] | 29 | Profile picker with search (fallback) | `src/studio/profiles.rs:38`, `src/feature_runtime.rs:478` | Page picker when the organization is unavailable | Only list with search | popover (same list as 28) | 01#list |
| [ ] | 30 | Action library as the action picker | `src/action_catalog.rs:63` | Search, categories, dial presets, plugin actions | A second column away from the control (artboard 03) | merged into step 1 (inline, T6) | 01#picker |
| [ ] | 31 | Tooltips | `src/ui.rs:469` and callers | Names of icon buttons, full text of cut names, disabled reasons | Some carry the only explanation of a disabled state | popover (tooltip), reasons also in words | 01#menu |

## Button text options

The panel is the place: step 2 of a key, in `design/ui-refresh-2026/03-guided-workspace.html` and
board `01#buttontext` (same code). The key's right-click entry opens step 2 and focuses the text
field. The deck key and the large preview follow every change at once; on windows 640px or taller
the preview stays above the scrolling steps. With no text, the style controls stay visible,
disabled, under "Type some text to set its position and style."

| ✓ | Today (`button_text_editor.rs`, `ButtonText`) | Stored as | Now in step 2 |
|---|------------------------------------------------|-----------|---------------|
| [ ] | Text (new lines supported), 2048 bytes | `text` | "Button text" field, first; saves after a pause, on Ctrl+Enter and on leaving (Enter is a new line) |
| [ ] | Position grid, rows Top / Middle / Bottom | `vertical_alignment` | "Position" segmented control, directly under the field |
| [ ] | Position grid, columns Left / Center / Right (also aligns the lines) | `horizontal_alignment` | "Alignment" segmented control with left, center and right icons |
| [ ] | Orientation: horizontal, vertical (90° clockwise) | `orientation` | "Orientation" row, two "Ab" segments |
| [ ] | Font (family only) | `font_family` | "Font" row |
| [ ] | Size (px), 6 to 120, default 24 | `font_size` | "Size (px)" row with − and + |
| [ ] | "Text does not fit; try a smaller size" | not stored | Warning line under Size |
| [ ] | Preview | not stored | The panel's large preview and the deck key |
| [ ] | "Unsaved changes", Save text, Ctrl+Enter | not stored | Autosave; "Autosaved" under the panel |
| [ ] | Remove text | empty `text` | "Remove text" beside the field label, with Undo |
| [ ] | "Image: name" / "No image", Image…, Clear image | artwork store | "Picture" group under the text options |
| [ ] | "Key 3 on “page”" | not stored | Preview caption and the page title |
| [ ] | Color: **not an option today** (white with a black outline, fixed by the renderer) | no field | A read-only "Color · White, black outline" row; no control |

Today's 3×3 grid is exactly Position × Alignment: nine placements, the same two fields, no new
storage. There is no separate line alignment and no outline or shadow setting.

## Plugins

| ✓ | # | Name | path:line | What it offers | What is weak today | Fate | Board |
|---|---|------|-----------|----------------|--------------------|------|-------|
| [ ] | 32 | Plugin items in the library: switch, state, trust note, heading, empty hint, plugins.json problem, Add, Update | `src/plugin_ui.rs:590`, `:798`, `:561`, `:572` | Manage installed plugins | Mixed with actions; the empty hint names "the toolbar" | popover ("Manage plugins", sidebar footer, S1) | 01#plugins |
| [ ] | 33 | Plugin Details popover | `src/plugin_ui.rs:859` | Safety text, version, ID, folder, requirements | A popover beside a scrolling library | merged into 32 (Details page) | 01#plugins |
| [ ] | 34 | Skipped plugin folders popover | `src/plugin_ui.rs:980` | Folder, reason, how to fix | Same as 33 | merged into 32 (Skipped page) | 01#plugins |
| [ ] | 35 | Preset popover | `src/plugin_ui/presets.rs:208` | Description, what Apply creates, why unavailable | Tells but cannot act | merged into 32 (preset page) | 01#plugins |
| [ ] | 36 | "Apply preset" confirmation | `src/plugin_ui/presets.rs:312` | Creates pages; lists every binding; Cancel / Apply | A modal although nothing is replaced | merged into 35 (Apply is the page's primary) | 01#plugins |

## Dialogs and confirmations

| ✓ | # | Name | path:line | What it offers | What is weak today | Fate | Board |
|---|---|------|-----------|----------------|--------------------|------|-------|
| [ ] | 37 | Add plugin window | `src/plugin_add_ui.rs:255` | Folder or repository, check, review, Install / Replace, Cancel check, errors, warnings | 760px tall by default, taller than the smallest window; custom title bar | modal (review of code that will run; Replace swaps data) | 02#addplugin |
| [ ] | 38 | Multi action step dialog: Add step, Add wait, Edit step, Edit wait | `src/multi_editor.rs:461` | Action form or wait with unit, errors, Add / Save | A modal for a sub-form; errors far from the field | popover beside the step list | 02#step |
| [ ] | 39 | Multi step row tools | `src/multi_editor.rs:223` | Move up, Move down, Edit, Remove | Two lines and four icons per step | popover (row menu; Edit also on the row) | 02#multi, 02#stepmenu |
| [ ] | 40 | Shortcut key reference dialog | `src/shortcut_reference.rs:22` | Aliases, physical names, modifiers | A modal over the field you are typing; no search | popover with search, from the link | 02#keys |
| [ ] | 41 | Delete profile | `src/feature_runtime/pages.rs:189` | Counts pages and bindings; Cancel / Delete | Title does not say "profile" | modal | 02#delprofile |
| [ ] | 42 | Delete page | `src/feature_runtime/pages.rs:189` | What goes with it | Title does not say "page" | modal | 02#delpage |
| [ ] | 43 | Delete folder | `src/feature_runtime/pages.rs:189` | What goes with it | Title does not say "folder" | modal | 02#delfolder |
| [ ] | 44 | Delete touchscreen page | `src/feature_runtime/touchscreen.rs:162` | What goes with it | None | modal | 02#deltouch |
| [ ] | 45 | Remove plugin | `src/plugin_ui/remove.rs:257` | Folders and bindings that go; refusals | One paragraph with two absolute paths | modal (list and path chips) | 02#rmplugin |
| [ ] | 46 | Merge sections | `src/feature_runtime/sections.rs:191` | Lists bindings and pictures that go; Cancel / Merge | None | modal | 02#merge |
| [ ] | 47 | Import review "Import configuration?" | `src/configuration_menu.rs:262` | What is replaced, backup, chosen file; Cancel / Import | Does not name the deck whose configuration is replaced | modal | 02#import |

## File choosers (entry points)

| ✓ | # | Name | path:line | What it offers | What is weak today | Fate | Board |
|---|---|------|-----------|----------------|--------------------|------|-------|
| [ ] | 48 | Import configuration chooser | `src/configuration_menu.rs:199` | Open a `*.sdeck-plus.json` | None | native | 02#import |
| [ ] | 49 | Export configuration chooser | `src/configuration_menu.rs:199` | Save `configuration.sdeck-plus.json` | None | native | 02#export |
| [ ] | 50 | Choose file / Choose folder | `src/feature_editor.rs:532` | Path for Play audio file and Open file or folder | None | native | 02#missing |
| [ ] | 51 | Choose artwork | `src/main.rs:4814` | Image for a key, section or background | None | native | 01#buttontext |
| [ ] | 52 | Choose plugin folder | `src/plugin_add_ui.rs:989` | Folder for Add plugin | None | native | 02#addplugin |

## Messages: progress, errors, success

| ✓ | # | Name | path:line | What it offers | What is weak today | Fate | Board |
|---|---|------|-----------|----------------|--------------------|------|-------|
| [ ] | 53 | Import / export progress | `src/feature_runtime/configuration.rs:16` | Window insensitive; "Importing configuration..." / "Exporting configuration..." | Greyed window with little explanation | inline (busy banner in place) | 02#progress |
| [ ] | 54 | Toast: success, error (Dismiss), Undo | `src/ui.rs:14` | Results; 5 s, 10 s with Undo, errors stay | Long sentences in a pill | inline (toast; 2+ lines use a 14px-radius box) | 02#toasts |
| [ ] | 55 | Configuration conflict toasts at start | `src/studio.rs:206` | Rows removed or kept, log name | A long pill that hides the header | inline (window banner with Dismiss) | 02#banners |
| [ ] | 56 | Feedback banners beside forms (status, OBS, profile, port, password, names) | `src/ui.rs:816` | Error / success with words and glyph | Sometimes below the buttons, far from the field | inline (field error under the field; form result above the footer) | 01#obs |
| [ ] | 57 | Error dialog (`show_artwork_error`): image assign or clear, tray, preference files, model open failure | `src/main.rs:4962`; callers `:354`, `:582`, `:728`, `:731`, `src/tray.rs:255`, `src/feature_runtime/model_session.rs:644`, `:708` | The message and Close | The whole sentence is a bold 16px title; a modal with nothing to decide | inline (banner where the problem is) | 02#banners |
| [ ] | 58 | Start-up configuration error | `src/main.rs:160`, `:579` | Which file to repair; writes disabled | One centred label plus a modal | inline (full-window state) | 02#startup |
| [ ] | 59 | "Discard unsaved changes?" | `src/main.rs:3181` | Keep editing / Discard changes | Removed by autosave (T3) | inline ("Not saved yet: …" under the step) | 02#missing |
| [ ] | 60 | Missing file (red cross on the control) | `src/main.rs:4156`, `src/asset_links.rs:84` | The control cannot run its file | The editor gives no words | inline (banner in step 1 with Choose file…) | 02#missing |

## Drawn by the desktop or GTK

| ✓ | # | Name | path:line | What it offers | Fate |
|---|---|------|-----------|----------------|------|
| [ ] | 61 | Tray menu | `src/tray.rs:48` | Open configuration, Start at login, Keep running, Start in tray, About, Quit | native |
| [ ] | 62 | About window | `src/tray.rs:262` | Version, licence, author | native |

## Count by fate

| Fate | Rows | Count |
|------|------|-------|
| popover | 1–5, 9–13, 15, 16, 18–21, 23, 24, 26–29, 31, 32, 38–40 | 27 |
| modal | 37, 41–47 | 8 |
| merged | 6–8, 14, 17, 22, 25, 30, 33–36 | 12 |
| inline message | 53–60 | 8 |
| native (unchanged) | 48–52, 61, 62 | 7 |
| **Total** | | **62** |

Today 22 of these block the app with a modal window (rows 6–8, 18–21, 26, 36–38, 40–47,
57–59). After this, 8 do, besides the system file choosers.

## Wording changed on purpose

| Today | New | Why |
|-------|-----|-----|
| `Delete “Streaming”?` + Delete | `Delete page “Streaming”?` + Delete page (profile, folder alike) | Name the target (S9) |
| `Remove “Hello”?` | `Remove plugin “Hello”?` | Name the target |
| `Import configuration?` | `Replace the Stream Deck + configuration?` | Say what is replaced |
| `Import configuration...` / `Export configuration...` | `…` | Typography |
| Setup help "Save binding" steps | Autosave wording (see board 02) | The button no longer exists (S4) |
| "Use the Add plugin button in the toolbar" | "Use Add plugin…" | There is no toolbar in the new window |
| Password rule only as an error | "8 to 128 characters." under New password | Say it before failing |
| Port "Restarts the server" | "Press Enter to restart the server on it." | Say how it applies |
| (none) under the Virtual Deck title | "Off", "Set a password to turn it on", "Starting…", "On · 2 viewers", "Restarting…" | State without opening anything |
| (none) on the Updates page | "sdeck-plus 2.1.0", "You have v2.1.0." | Say which version is installed |
| OBS "Recording: false · Streaming: false" | "Recording: off · Streaming: off" | Booleans read as errors |
| "Add pages and folders from the page bar after creating it." | "… from the tree after creating it." | The page bar is gone |
| Auto-switch help "All profile tabs stay visible." | "All profiles stay visible in the sidebar." | No tabs |
| "Link saves navigation on the selected key or dial without opening it." | Folder menu row "Link to Key 1" · "Saves navigation on the key without opening the folder" | Name the control |
| (none) on the busy banner | "The window waits until it finishes." | Say why the window does not respond |
| "Text (new lines supported)" | "Button text", placeholder "New lines supported" | Same field, shorter label |
| "Position" 3×3 grid, "Middle left" … | "Position" Top / Middle / Bottom + "Alignment" left / center / right | The user asked for both by name (L9) |
| Controls enabled with no text | Disabled, "Type some text to set its position and style." | A style with no text is not saved |
| (none) | "Color · White, black outline" | Says the color is fixed instead of leaving it missing |
| Model-open failure ends at the error | adds "The window stays read-only." when the connected deck asked for that model | It already is read-only then (`model_session.rs` `open_failed`); say so |

Kept as is: every other label, body sentence and error. "Plugins section" in the install toast is
also kept; if it changes, `docs/plugin-sdk.html` changes with it (`tests/plugin_sdk.rs`).

## Implementation notes

Rough size is changed lines of Rust or CSS, tests excluded.

| File | What changes | Size |
|------|--------------|------|
| `src/ui.rs` (better: new `src/ui/overlay.rs`) | One builder for the anatomy: header (title, subtitle, back), scrolled body bounded by the window, footer (Cancel Esc + one primary, busy spinner), field with its error line; decision dialog with icon tile and verb caption (extends `destructive_confirmation`); window banner with Dismiss; multi-line toast | +250 |
| `src/ui.css`, `src/ui-light.css` | Widths 260 / 340 / 400, dialogs 400 / 560, icon tile, window banner, start-up card, invalid-entry edge, multi-line toast radius 14 | +120 |
| `src/configuration_menu.rs` | `GtkStack` in the menu popover (main, Help, Updates) instead of two `gtk::Dialog`; separators, chevrons, update pill; import review retitled with a path chip | ±180 |
| `src/update_check.rs` | Updates page as banner + footer; indicator opens that page | ±60 |
| `src/virtual_deck_ui.rs` | State line, password rule, port help, change-password warning inside the form instead of `confirm_change`'s dialog, details height from the window | ±150 |
| `src/main.rs` | New setup-help text; `show_artwork_error` callers use the window banner; start-up state as a full-window card; keep the code in `ui` | ±150 |
| `src/feature_runtime/pages.rs` | Page name popover on the tree row; titles "Delete page/folder/profile “…”?" with matching verbs | ±120 |
| `src/feature_runtime/folder_panel.rs`, `page_controls.rs` | Become the tree's folder menu and New / Rename folder popovers; `check_name` and its test stay | -350 / +130 |
| `src/feature_runtime.rs` | "Automatic switching" popover per profile (no picker); OBS form without the expander, with field error, busy and footer | ±200 |
| `src/studio/profiles.rs` | New and Edit profile windows become popovers; New gains the rule fields | ±150 |
| `src/feature_runtime/sections.rs`, `touchscreen.rs` | Shared decision anatomy | ±20 each |
| `src/feature_runtime/configuration.rs` | Busy banner while the window is insensitive | +20 |
| `src/plugin_ui.rs` | Manage plugins popover with `GtkStack` pages (list, Details, preset, skipped); goes with T5's footer | ±300 |
| `src/plugin_ui/presets.rs` | Preset page with Apply replaces the popover and the confirmation | -100 / +70 |
| `src/plugin_ui/remove.rs` | Decision layout with path chips; title says "plugin" | ±40 |
| `src/plugin_add_ui.rs` | 560 wide, height bound to the window, shared header and footer, one-line pinned notes under 600px of height | ±90 |
| `src/multi_editor.rs` | Row menu instead of the second tool line; `StepDialog` as a popover with autohide off (it can open a file chooser); error under its field | ±160 |
| `src/shortcut_reference.rs` | Popover on the link, with a search entry | ±70 |
| `src/button_text_editor.rs` (with T7) | Step 2 layout above: two linked toggle groups for the 3×3 grid (arrow keys move and choose), searchable family `GtkDropDown` instead of `GtkFontButton`, controls insensitive with no text while keeping their values, preview outside the steps' scroller, context menu focuses step 2 | ±200 |
| `src/feature_editor.rs` | Missing-file banner beside the path (`asset_links::missing_target`) | +30 |
| `src/action_catalog.rs` | `choose_event` gets the context line and menu rows | +20 |
| `src/ui/binding_icon.rs`, dropdown call sites | `set_enable_search` + expression on lists past 8 rows | +30 |
| `src/tray.rs`, `src/autosave.rs` | No change | 0 |

Note style (no one-sided accent edges, `design/system.md`), for whoever edits `src/ui.css`:
`.plugin-callout` and `.profile-note` still have a 3px left edge, the first-run guide must not get
one, and `.banner` (16% fill, no border) should take the same 8% fill and 1px border.

GTK 4.8 points to watch:

- A `GtkPopover` is its own surface and can be taller than the window: bound its
  `ScrolledWindow` with `max_content_height` from the window height when it opens (the boards use
  window minus 16px, and never cover the trigger).
- An autohide popover closes when a modal window or native chooser takes focus. Forms that open
  one keep autohide off, as the Button text popover does today.
- Esc in the Virtual Deck forms closes the menu (as today), so their Cancel has no Esc hint.
- `GtkFontDialog` is 4.10; use a `GtkDropDown` over `pangocairo::FontMap` families.
- Existing tests reach the dialogs that go away (`help_for_test`, `updates_for_test`,
  `preset_confirmation_for_test`, the Virtual Deck confirmation, `current_dialog`,
  `profile_dialog_bodies`, `folder_menu`): move each to the new surface, not delete it.
- `DESIGN.md` "Overlays and feedback" and the overlay screenshots are T8's.

