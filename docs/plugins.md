# External plugins (host core)

> **Writing a plugin?** Start with the author-facing SDK guide, [`plugin-sdk.html`](plugin-sdk.html)
> (published with the documentation site): quick start, manifest reference, protocol, limits,
> security rules, testing and a copyable starter project in `examples/plugin-template`. This page
> is the host-side reference; the guide links here instead of repeating it, and
> `cargo test --offline --test plugin_sdk` checks that both state the same limits.
>
> **Using an AI agent to write one?** Give it [`SKILL.md`](SKILL.md): a self-contained agent skill
> (requirements, project layout, manifest, protocol, limits, tests, validation and a hand-off that
> never enables the plugin).

Plugins are separate programs that add actions without recompiling the app. This page is the
contract for the host in `src/plugins.rs`. **Process separation is not sandboxing**: a plugin runs
with your user's privileges (the app never asks for or gives administrator rights), so enable only plugins you trust.

## Layout

```
<root>/                 # e.g. ~/.local/share/sdeck-plus/plugins (caller-provided)
├── plugins.json        # enabled state, written only by the host
└── <id>/
    ├── manifest.json
    └── run             # the executable named by the manifest
```

- Discovery only reads `manifest.json`; it never launches anything.
- Nothing is enabled by default or by discovery. Enable with `PluginRegistry::set_enabled`.
- `plugins.json`: `{"version":1,"enabled":["demo"]}`. If it is invalid it is kept untouched,
  nothing is enabled and `set_enabled` fails with `InvalidState`. Writes are atomic (0600).
- A malformed plugin is listed in `PluginRegistry::problems()`; other plugins keep working.
- Plugin binaries and credentials are never part of exported configuration. A binding
  (`PluginBinding { plugin_id, action_id, settings }`) is plain data and stays representable when
  the plugin is missing (`PluginError::Missing`) or disabled (`PluginError::Disabled`).

## Manifest (`manifest.json`, at most 64 KiB, unknown fields rejected)

```json
{
  "id": "demo", "version": "1.0.0", "protocol_version": 1, "name": "Demo",
  "executable": "run",
  "actions": [{
    "id": "send", "name": "Send message", "description": "optional",
    "controls": ["key", "dial_turn", "dial_press", "touch"],
    "settings": [
      {"type": "text", "id": "channel", "label": "Channel", "required": true, "max_length": 64},
      {"type": "integer", "id": "level", "label": "Level", "min": 0, "max": 255, "default": 10},
      {"type": "boolean", "id": "loud", "label": "Loud", "default": false}
    ]
  }]
}
```

- Ids (plugin, action, field): 1-48 chars of `[a-z0-9_-]`, starting alphanumeric. The plugin id
  must equal its directory name. At most 64 plugins, 32 actions, 16 fields per action.
- `executable` is a plain relative path. `..`, absolute paths, and symlinks that resolve outside
  the plugin directory are rejected at discovery and again at every invocation.
- Field `required` defaults to false; text `max_length` defaults to 256 (max 1024); integer
  `min`/`max` are mandatory; `default` must satisfy the field's own limits.
- Settings are validated (`PluginAction::validate_settings`): unknown keys, wrong types and
  out-of-bound values are rejected, defaults are filled in, and the payload must stay within
  4096 bytes (the stored-action bound).

### Display values (optional)

A plugin may declare values it can report, and an action may name the one it displays:

```json
"values": [{"id": "brightness", "label": "Brightness"}],
"actions": [{"id": "show-brightness", "name": "Brightness", "controls": ["key", "touch"],
             "display": "brightness"}]
```

- `values`: at most 16 values (default none); `id` follows the id rule above, `label` is 1-64
  printable characters, ids are unique. A value may also carry `refresh_seconds` and `settings`
  (see "Live values" below).
- `display` (per action, optional) must name a declared value, otherwise the manifest is rejected.
  An action without `display` has nothing to query. Both keys are omitted when unused, so a manifest
  without them behaves exactly as before; an app build that predates them rejects a manifest that
  has them (unknown fields are rejected).
- `PluginRegistry::query` asks for the value (see "Query protocol" below). In addition to the
  existing action-bound display, the app's **Binding** editor can select a declared display as an
  independent live-information binding. It stores the plugin, display action and that action's
  manifest-validated settings for that control; the action itself need not list that control in
  `controls`. The display binding is separate from the action binding, so saving it or pressing an
  information-only key never sends an `invoke` request. The plugin must be enabled to query it; a
  missing or disabled plugin's saved binding is retained without querying until available.
- Existing built-in information rows and action bindings keep their format. Independent plugin
  displays use a separate information record rather than a `Choice` or a no-op action.

### Live values (optional)

A value can be kept up to date on its own and can be chosen without any action:

```json
"values": [{"id": "clock", "label": "Clock", "refresh_seconds": 5,
            "settings": [{"type": "boolean", "id": "utc", "label": "Show UTC", "default": false}]}]
```

| Key | Rule |
|---|---|
| `refresh_seconds` | optional integer 1-3600 (`MIN_REFRESH_SECONDS`-`MAX_REFRESH_SECONDS`): how often the app asks again while a control that shows the value is visible. Another number, a fraction, text or a negative number rejects the manifest. Absent: exactly the behaviour described above (asked when the page is shown and after one of the plugin's actions finishes). |
| `settings` | optional list of fields, with the field rules and limits of an action's `settings` (at most 16, unique ids, `PluginAction::validate_settings` rules via `PluginValue::validate_settings`). Present, even as `[]`: the value is **standalone**, selectable under Information in the Binding editor with no action. Absent: it is reached only through an action's `display`. |

- **Standalone values.** A standalone value is stored per control as `PluginValueBinding
  { plugin_id, value_id, settings }` (an `info2` row of kind `plugin_value`; the binding of an
  action's display keeps its `plugin` row). Its query is the existing one: `{"type":"query",
  "value":"clock","settings":{...}}` with the value's own validated settings and no `action`, so
  `PluginRegistry::query_value` never invokes anything. `PluginRegistry::validate_value_binding`
  checks it (missing, disabled, `UnknownValue`, settings). A value that an action displays keeps
  being queried with that action's settings, whether or not it also stands alone.
  `PluginRegistry::query_display(&PluginDisplay, ..)` asks for either form.
- **Refresh.** While a control that shows the value is visible on the active page of a session
  with a connected device, the app asks again every `refresh_seconds` (its timer looks at the
  controls every half second, and it exists only while some enabled plugin declares a
  `refresh_seconds`). The interval counts from the last time the control was asked, however that
  happened. It never starves a key press: display queries have their own worker and queue
  (64 waiting at most), a control is never asked while its previous query is unanswered, and a tick
  that finds 32 or more queries (half of the 64) already waiting is skipped, not made up. A failed query shows `--` and
  is tried again at the next interval only. It stops when the page changes (coming back asks at
  once), the binding is removed or changed, the plugin is disabled or removed, the last device
  disconnects or the app quits. Every refresh starts your process (one per request, 5 s deadline),
  so choose the longest interval that is still useful and answer quickly.
- **Compatibility.** Manifests without the two keys behave exactly as before and serialize
  without them. Unknown fields are still rejected everywhere, which also means an app build that
  predates `refresh_seconds` and a value's `settings` rejects a manifest that uses them (the
  folder is listed as skipped); a layout saved with standalone values keeps loading in an older
  build, which keeps those rows untouched (an unknown information kind) and does not show them.

### Default images (optional)

A plugin may ship default background pictures and name them with `image`, at the top level (every
action) and/or on an action (that action only; it wins over the top-level one):

```json
"image": "images/plugin.svg",
"actions": [{"id": "mute", "name": "Mute", "controls": ["key"], "image": "images/mute.png"}]
```

- Path: plain relative path like `executable` (at most 128 bytes, no `.`/`..`, not absolute) with a
  `.png`, `.jpg`, `.jpeg` or `.svg` extension (case-insensitive); otherwise the manifest is rejected.
  At discovery (and staging) every declared image must resolve, symlinks included, to a regular file
  inside the plugin directory of at most 4 MiB (`MAX_IMAGE_BYTES`); otherwise the plugin is listed
  in `problems()`.
- `PluginManifest::image_for(action)` gives the declared relative path (action, else plugin).
  `PluginRegistry::image(plugin, action)` gives the absolute path only for an installed, enabled
  plugin and re-checks confinement, type and size; it never reads or decodes the picture.
- Shown by the app on keys and touch strip sections bound to the action, only where no user artwork is assigned (user artwork always
  wins; the image is never copied into the artwork store or bundles). The binding's plug icon is
  not drawn over it. A disabled or missing plugin shows none. SVGs are rasterised at the target
  size. The Neo's touch buttons are display-less and its info window takes no plugin action, so neither shows one.
- Omitted when unused; an app build that predates `image` rejects a manifest that has it.

### Presets (optional)

A plugin may ship presets: ready-made layouts of its own actions on keys, dials and touch strip
sections. Declaring one never binds, enables or runs anything.

```json
"presets": [{
  "id": "streaming", "name": "Streaming", "description": "optional",
  "keys": [{"key": 1, "action": "mute", "settings": {}}],
  "dials": [{"dial": 1, "turn": {"action": "volume", "settings": {"step": 5}},
              "press": {"action": "mute"}}],
  "touch": {"merge": [[1, 2]],
            "sections": [{"section": 1, "tap": {"action": "show", "settings": {}},
                          "press": {"action": "mute"}}]}
}]
```

- At most 8 presets (`MAX_PRESETS`); `id` follows the id rule above and is unique; `name` is 1-64
  printable characters; `description` is optional, at most 256 characters. Unknown fields are
  rejected at every level.
- `keys`, `dials` and `touch` (with `merge` and `sections`) are each optional, but a preset that binds
  nothing is rejected. A dial entry needs `turn` and/or `press`, a section entry `tap` and/or
  `press`. Each key, dial and section is listed once.
- Numbers are 1-based and bounded by the largest model (`PresetBounds::of_all_models()`, today the
  Stream Deck + XL): keys 1-36, dials 1-6, sections 1-6. Whether a preset fits the current model
  is decided when it is applied: one that uses a key, dial or section the model lacks cannot be
  applied there, and the app says which.
- Only the plugin's own actions: every `action` must be an action of the same manifest whose
  `controls` include the control (`key` for a key, `dial_turn` for a dial turn, `dial_press` for a
  dial press, `touch` for a section tap or press). A preset never holds a Command, a keyboard
  shortcut or another plugin's action. `settings` are checked with
  `PluginAction::validate_settings` (unknown keys, wrong types, out-of-range values and missing
  required fields reject the manifest) and stored with the defaults filled in.
- `touch.merge` lists spans `[first, last]` with 1 <= first < last <= 6 that do not overlap
  (adjacent spans are fine). A span joins those sections into one wider section with one tap
  action, one press action and one picture; it is bound through its first section, and a section
  entry for another section of the span is rejected. Dials under a span keep their own turn and
  press bindings.
- Any violation rejects the whole manifest with an `InvalidManifest` message naming the preset and
  the control (for example `` preset `streaming`: key 1 uses unknown action `nope` ``); the folder is
  listed in `problems()`.
- `PluginManifest::presets()` / `preset(id)` give the validated `PluginPreset`s.
  `PluginPreset::merges()` gives the spans and `bindings(plugin_id)` the `(PresetSlot,
  PluginBinding)` pairs (keys, then each dial's turn and press, then each section's tap and press)
  with the validated settings. `PresetSlot::control()` is the control kind; a slot prints as
  `key 1`, `dial 1 turn`, `dial 1 press`, `section 1 tap` or `section 1 press`.
- Applying is the user's explicit act in the app: the sidebar item of an installed plugin lists
  its presets in a "Bindings" group (name, description in the name's popover) with an
  **Apply…** icon button, dimmed with Apply off ("Enable the plugin to apply.") while the plugin
  is not enabled; a preset that uses a
  key, dial or section the current model lacks cannot be applied there and says which ("Needs
  controls the Stream Deck Classic lacks: dial 1 and a touch strip."). Apply opens a confirmation
  that shows what will be created and every binding; only after they confirm the app creates a
  new keypad page named after the preset (numbered, as in "Streaming 2", when the current folder
  already has a page by that name) in the current profile and folder and, when the preset has
  dials or touch content, a new touch page in that profile (touch pages are numbered, not named);
  both become the selected pages. A dial's `turn` action is placed on both turning directions
  (the plugin is told which way the dial turned: see "A dial turn" under the invocation protocol).
  It never changes an existing page, and
  nothing is applied on install, enable or browsing. When the user confirms, the plugin (still
  installed and enabled), the preset and every binding are checked again; the pages are built on
  copies of the stores and saved with the paired layers save, so a failure applies nothing.
  Library side: `sdeck_plus::organization::missing_preset_controls` /
  `describe_missing_controls`, `Organization::plan_plugin_preset` (what would be created) and
  `Organization::apply_plugin_preset` (in memory; persist the layers, then the organization).
- Omitted when unused, so a manifest without it behaves exactly as before; `protocol_version`
  stays 1. An app build that predates `presets` rejects a manifest that has it.

### Requirements (optional)

A plugin may declare what it needs with a top-level `requirements` array (default: none; a
manifest without it behaves exactly as before; protocol_version stays 1). At most 16 entries:

```json
"requirements": [
  {"kind": "command", "name": "hyprctl", "description": "Hyprland control", "version": ">= 0.40"},
  {"kind": "service", "name": "bluetooth", "optional": true},
  {"kind": "file", "name": "~/.config/demo/token"}
]
```

| Field | Rule |
|---|---|
| `kind` | `command`, `service` or `file` (required) |
| `name` | 1-64 printable characters (required). For `command`: a bare name matching `^[A-Za-z0-9._+-]{1,64}$`, no slash |
| `description` | optional, at most 200 printable characters; shown as a tooltip |
| `version` | optional, at most 32 printable characters, informational text such as `>= 3.9`; never compared |
| `optional` | optional boolean, default false |

`command` is an executable the plugin runs, looked up on `PATH`; `service` is a system service,
daemon or app the plugin talks to; `file` is a file the user provides. Only `command` is checked.
Unknown kinds or fields, a duplicate (`kind`, `name`) pair and over-long or control-character
text are rejected with the manifest error, like the rest of the manifest.

- **Shown**: the **Details** popover of the plugin's sidebar item lists them under
  "Requirements" (name and version, kind, "· optional", description as tooltip) with a status:
  "Found", "Missing" (with "Not found on PATH. Install it, then press Update plugins."),
  "Optional, not found", or "Not checked" for services and files. While a required `command` is
  not found on `PATH`, the item's header shows a warning mark whose tooltip names it, such as
  `Missing command: hyprctl. Open Details to see the requirements.`, and the Details button
  turns amber. The check runs again on every rescan or refresh. A plugin without requirements
  shows nothing extra.
- **Checked**: `sdeck_plus::plugins::missing_commands` (process `PATH`) and `missing_commands_in`
  (explicit `PATH`) only look: each absolute `PATH` entry is asked, through `std::fs::metadata`,
  for a regular file named `name` with an execute bit. Relative and empty entries are skipped. A
  symlink counts as `metadata` resolves it (a link to an executable is found, a dangling link
  is not). Nothing is executed or spawned.
- **Not done**: the app never installs packages, changes permissions, runs the commands or
  starts services, and a missing requirement never blocks enabling or assigning the plugin;
  the plugin reports its own failures when run.
- **Compatibility**: unknown manifest fields are rejected, so an app build that predates
  `requirements` rejects a manifest that has it (shown as a skipped plugin folder).

## Invocation protocol (version 1)

One child process per request, run by `PluginRegistry::invoke(&binding, &InvokeOptions)` only when
the plugin is installed, enabled and the binding validates. It is synchronous; call it from a
worker thread, not a GTK callback. It is never retried.

Stdin receives one JSON line, then EOF:

```json
{"protocol_version":1,"type":"invoke","request_id":"req-1","action":"send","settings":{"channel":"general","level":10}}
```

Stdout must be exactly one JSON line (no other output):

```json
{"protocol_version":1,"request_id":"req-1","ok":true,"message":"sent"}
{"protocol_version":1,"request_id":"req-1","ok":false,"error":"channel not found"}
```

`message`/`error` are optional, at most 512 characters. Stderr is for diagnostics only and is
returned truncated (4096 bytes). Exit status must be 0.

### A dial turn

When a dial turn runs the action (bound to **Turn clockwise** or **Turn counterclockwise**), the
request has one more, optional field, `dial`, built from `InvokeOptions::dial_turn(ticks)`:

```json
{"protocol_version":1,"type":"invoke","request_id":"req-3","action":"volume","settings":{"step":5},"dial":{"direction":"clockwise","ticks":3}}
```

- `direction`: `clockwise` or `counterclockwise`. `ticks`: an integer from 1-10000
  (`MAX_DIAL_TICKS`), how many ticks the dial turned; it is never negative, the direction says
  which way. `InvokeOptions::dial_turn` takes signed ticks (positive clockwise); zero or more than
  `MAX_DIAL_TICKS` is `InvalidRequest` and nothing runs. `InvokeOptions::dial_ticks()` reads them
  back.
- Only a dial turn has the field: a key press, a dial press, a touch and the editor's **Test
  action** send the request exactly as before, without `dial`. `protocol_version` stays 1. A plugin
  that ignores unknown request fields (a plain JSON read) keeps working untouched.
- The app's plugin worker adds up the dial turns of one binding (same plugin, action and settings)
  that are waiting when it reaches them, clockwise positive and counterclockwise negative, into one
  request with the summed direction and ticks; a sum of zero runs nothing. Only consecutive turns
  merge, so no other request changes places.

| Condition | `PluginError` |
|---|---|
| `ok:false` | `Reported(error)` |
| query on an action without `display` (nothing runs) | `NoDisplay { plugin, action }` |
| standalone query of an undeclared value, or one without `settings` (nothing runs) | `UnknownValue { plugin, value }` |
| non-zero exit | `NonZeroExit { code, diagnostics }` |
| bad/extra stdout, unknown or missing fields, wrong version, text over 512 characters | `MalformedResponse` |
| different `request_id` | `RequestIdMismatch` |
| stdout over 16 KiB (the process is killed) | `OutputTooLarge` |
| total time exceeded | `Timeout` |

## Query protocol (display values)

`PluginRegistry::query(&binding, &InvokeOptions) -> Result<QueryOutcome, PluginError>` asks the
plugin for the value the binding's action displays (its `display` value id);
`PluginRegistry::query_value(&PluginValueBinding, &InvokeOptions)` asks for a standalone value
the same way, with the value's own settings. Same rules as
`invoke`: installed, enabled, validated and defaulted settings, one cleared-environment child in its
own process group, 5 s default deadline (at most 60 s), stdout at most 16 KiB, never retried, call it
from a worker thread. Stdin receives one line, with a `value` and no `action`:

```json
{"protocol_version":1,"type":"query","request_id":"req-2","value":"brightness","settings":{"zone":2}}
```

Stdout is one line, with a `value` object on success (or the `ok:false` form above):

```json
{"protocol_version":1,"request_id":"req-2","ok":true,"value":{"headline":"70%","detail":"Brightness","level":70}}
```

- `headline`: required, 1-32 printable characters (no control characters).
- `detail`: optional, at most 64 printable characters.
- `level`: optional integer 0-100 (out of range, negative, fractional or non-numeric is rejected).
- Unknown fields in the response or in `value` are rejected; `ok:true` without `value` is
  `MalformedResponse`. A malformed body, a bad envelope, a non-zero exit, a timeout or too much
  output use the same `PluginError` values as an invocation. An action without `display` is refused
  before anything runs with `NoDisplay { plugin, action }`; a standalone query of a value the plugin
  does not declare with `settings` is refused with `UnknownValue { plugin, value }`.
- The plugin should answer from its own remembered state, quickly, and never block (the light
  cannot always be read): the host waits at most the deadline.

`QueryOutcome { headline: String, detail: Option<String>, level: Option<u8> }` is exported from
`sdeck_plus::plugins`. `examples/plugin_validate` has a `--query <action>` mode (it RUNS the plugin).

## Supervision

- `request_id`: 1-64 chars of `[A-Za-z0-9._-]`, chosen by the caller. `timeout` covers spawn,
  exchange and exit; default 5 s, at most 60 s.
- The child runs in its own process group with the plugin directory as working directory and a
  cleared environment except `PATH`, `HOME`, `LANG`, `XDG_RUNTIME_DIR`, `XDG_CONFIG_HOME`,
  `XDG_DATA_HOME`, `WAYLAND_DISPLAY` and `DBUS_SESSION_BUS_ADDRESS`. No shell is involved.
- The host polls the pipes on the calling thread (no helper threads). On exit, timeout, or any
  error the whole process group is killed and the child reaped, so descendants holding the pipes
  open cannot hang the host or leak descriptors. A descendant that creates its own session can
  escape the group; this is a limit of process groups, not a sandbox.
- Plugin credentials and service state are the plugin's own concern; the host stores none.

## In the app

- **Root**: `<data dir>/sdeck-plus/plugins`, where the data dir is `$XDG_DATA_HOME` (absolute) or
  `$HOME/.local/share`, the same convention as the rest of the app's data. It is global: every
  device model sees the same plugins, and `plugins.json` there is the one enabled list. It is
  not part of exported bundles.
- **Sidebar**: each valid plugin is its own collapsible item in the Actions catalog, below the
  built-in categories and under a "Plugins" heading; opening an item (a plugin or a category)
  scrolls the list so its header and the start of its body show. Its header is like a category's
  (its name, a muted "Off" while disabled, a warning mark while a
  required command is missing, the action count and the chevron; no button of its own). The
  body starts with a control row: an explicit enable switch, a **Details** button whose
  popover holds the untrusted-code warning, the full name, version, ID, folder and requirements,
  and, right after it, a quiet red trash icon button (tooltip "Remove plugin…") that removes the
  plugin (see "Removing"); while off, "Only enable plugins you trust." follows. Then
  an "Actions" group with the plugin's actions (dimmed when disabled or when they do not fit the
  selected control) and, for a plugin with presets, a "Bindings" group with its presets and
  their **Apply…** icon buttons (dimmed, Apply off, while the plugin is disabled; see
  "Presets"). An invalid `plugins.json` is shown above the items, and malformed plugin folders are
  one "N plugin folders skipped" line after them whose popover gives each folder and the reason;
  "Update plugins" (the icon at the right end of the Action library's title row) rereads the
  folder. Nothing is enabled, applied, removed or run by browsing.
- **Form**: choosing an action opens the generic "Plugin action" form generated from the
  manifest fields (text, bounded integer, boolean). Only actions whose `controls` include the
  selected control (key, dial turn, dial press, touch strip) can be assigned; others are dimmed.
  A Stream Deck Neo touch button takes `key` actions (run once per touch); the Neo's info window
  and the Stream Deck Classic's background take no plugin action.
- **Storage**: a binding is the feature action `{"Plugin":{"plugin_id","action_id","settings"}}`
  inside `layers.conf`. Its shape is validated without the manifest (ids, settings that are
  text up to 1024 characters, integers or booleans, at most 16 settings) so it survives a
  missing or disabled plugin through load, save, export and import. The stored JSON is capped at
  4096 bytes on encode and decode. Unknown fields are rejected.
- **Running**: only a control press or "Test action" runs a plugin, through a dedicated
  `plugin-worker` thread (bounded queue of 8; a full queue refuses the request and says so).
  Each request carries an immutable copy of the binding and an id `sdeck-N`, uses the fixed 5
  second deadline (a manifest cannot ask for a longer one yet), and is never retried. The worker rereads manifests and `plugins.json` per request.
  At shutdown queued requests are dropped and a running one is waited for at most 6 seconds.
  Results and errors arrive on the same status line as other actions. Display `query` requests
  (what a key or touch section shows, see "Display values" and "Live values") run on a second
  worker of their own with their own queue, so neither a burst of them nor a periodic refresh can
  make a key press fail with a full queue.
- Windows with several device models each keep their own view of the folder; enabling in one
  becomes visible in another after "Update plugins", although runs always use the file on disk.
- **Removing** (`src/plugin_ui/remove.rs`, sessions' side in
  `src/feature_runtime/model_session/plugin_removal.rs`): the red trash icon button (tooltip
  "Remove plugin…", accessible name "Remove plugin <name>") in the control row of a plugin's opened
  item, right after **Details** (enabled or not; the header row has none), opens one
  confirmation at a time, "Remove “<name>”?", whose body names
  the plugin folder, the config folder `<config dir>/plugins/<id>/` when something is there, how
  many bindings are deleted (and multi actions that lose the plugin's steps) on how many pages,
  summed over every model, and ends "This cannot be undone.". Cancel (the default), Escape and
  closing change nothing. Remove takes the plugin add/remove slot, one for every model's session
  (while an install, a replace or another removal started from any session holds it, Remove is
  refused and says so, and the other way round: Install or Replace then says "A plugin is being
  removed. Wait for it to finish."), then checks every
  model root before anything changes: the Stream Deck + root and every `devices/<model>/` root
  of a known model, whether its session is open or not (a root without `layers.conf` or `touchscreen.json` is skipped and nothing is
  created there). A store that cannot be read or saved (an unreadable layer configuration, an
  invalid `touchscreen.json`, an import or key swap in progress) refuses the whole removal with a
  message naming the model, and nothing is deleted. Then, in order: models without a session are
  read from their stored files and saved from them with the journaled `LayerStore::persist`
  (`layers.conf`, and `touchscreen.json` only where it already exists; the saved page stays
  selected, no other store is opened and no file is created; a model without bindings of the
  plugin is not written at all);
  live sessions are changed in memory (editor, preview and device are refreshed) and saved by
  their own layer worker after anything queued before, so no later save brings the bindings back;
  only when every save succeeded does a worker thread call `plugins::remove` (plugin folder, then
  config folder, see below) with the app's config dir (`$XDG_CONFIG_HOME/sdeck-plus`, else
  `$HOME/.config/sdeck-plus`). A failure stops there and the message says
  what was already removed. Afterwards every session rereads the folder (as "Update plugins")
  and forgets the plugin's display values, and the toast says what was removed. Artwork and
  button text of the affected controls stay; there is no undo.

## Reference plugins

The demonstration plugins are not part of this repository; each one is its own project (one
repository per plugin) that declares what it needs in `manifest.json` and in its README:

- `sdeck-plugin-discord`: Hyprland shortcut actions and a bot message. See its `README.md` for the
  token file rules and limits.
- `sdeck-plugin-mergbw`: writes MeRGBW packets to a Bluetooth hexagon light through BlueZ
  (`busctl`). Its protocol comes from jmbwell/mergbw; see its `README.md` for what was and was not
  verified on a Hexagon Light TG609, and for the limits (5 s first press, connection stays open).

Both are local Git projects for now (no remote repository has been published). The starter
project for new plugins is `examples/plugin-template` in this repository. To use one, copy
its `manifest.json` and `run` into `<data dir>/sdeck-plus/plugins/<id>/`, update the plugins in
the app and enable it explicitly.

## Validating a plugin project

`examples/plugin_validate.rs` checks a plugin project directory (manifest.json and the
executable at the directory root; the directory name need not equal the id):

```bash
cargo run --offline --example plugin_validate -- <plugin-dir>
cargo run --offline --example plugin_validate -- <plugin-dir> --invoke <action> \
    [--settings '<json>'] [--timeout <seconds, default 5, max 60>] [--request-id <id>]
```

The validator is a thin client of the install library (`sdeck_plus::plugins::stage`), so it
applies the same checks as the app's Add plugin flow. It copies the project's regular files (no
symlinks; at most 256 files, 8 MiB per file, 32 MiB in total, 8 directory levels; `.git`, whether
a directory or a regular file, and `__pycache__` directories are skipped) into a private staging
directory under the plugin id and runs `PluginRegistry::open`, which executes nothing. Copy
errors are never swallowed: every unreadable file, symlink, special file or limit violation is
reported with its path. It prints `PLUGIN_VALIDATE_OK:` with the id, version, protocol,
actions (controls, settings), presets (a `preset:` line, then its `merge:` spans and one line per
binding such as `key 1: mute`) and requirements (commands with a `PATH` check), or one
`PLUGIN_VALIDATE_ERROR:` line per problem. Exit status: 0 ok, 1 problems, 2 usage.
With `--invoke` it also installs the staged copy into a fresh private temp plugins folder,
enables it there only, and performs ONE real invocation through `PluginRegistry::invoke`, after a
warning that this **runs the plugin with your privileges**; it prints `PLUGIN_INVOKE_OK:` or
`PLUGIN_INVOKE_ERROR:`. Without the flag nothing is run, and your own plugins folder is never
touched. The staging and temp folders are always removed. `--query <action>` (exclusive with
`--invoke`, same options and the same warning) does the same with ONE real `PluginRegistry::query`
and prints `PLUGIN_QUERY_OK:` (headline, detail, level) or `PLUGIN_QUERY_ERROR:`; the summary also
lists the declared `value:` lines and each action's `display:`. A value that refreshes adds
`refresh: every <n> s while shown`, and one that stands alone adds `standalone: can be chosen
without an action` and one `setting:` line per field, under its `value:` line.

## Adding a plugin from the app (library)

`sdeck_plus::plugins` has a headless API (no GTK) for adding a plugin from a folder or an
HTTPS repository: `parse_source` -> `stage` -> `install`. Nothing runs plugin code and nothing
is installed until `install` is called.

**Sources** (`parse_source(&str)`, or `parse_source_in(&str, plugins_root)`). The text is trimmed;
a leading `https://` (any case) is a repository, anything else is a folder.

- Folder: an absolute path or `~/...` (expanded with `HOME`); a relative path is refused ("use an
  absolute path"). It must exist and be a directory (resolved with `canonicalize`), and must not
  be the plugins folder, inside it, or contain it.
- Repository: scheme exactly `https`; at most 512 characters; no whitespace or control characters;
  no user name or password (so no secrets in addresses); the host is ASCII letters, digits, dots
  and hyphens (no IP-literal brackets, no leading `-`) with an optional numeric port; a path of at
  least one segment of `[A-Za-z0-9._~-]` (a trailing `.git` or `/` is fine, `.` and `..` are not);
  no query string and no fragment. Other schemes (`http://`, `ssh://`, `git@host:path`, `file://`,
  `git://`, `ext::`, text starting with `-`) are refused with a message saying that only https
  repository addresses or folder paths are accepted. `stage` checks the address again, so
  a hand-built `PluginSource::Repository` is held to the same rules.

**Staging** (`stage(&source, &StageOptions, &CancelToken)`, synchronous: call it from a worker
thread). It creates a private directory `sdeck-plugin-stage-<pid>-<nanos>-<random>` (mode 0700)
under the system temp dir (`StageOptions::temp_dir` overrides it); the directory is removed when
the returned `StagedPlugin` is dropped and on every error path.

- A folder is copied with the validator's limits: regular files only, at most 256 files, 8 MiB
  per file, 32 MiB in total and 8 directory levels. A symlink, a special file, an unreadable
  file or a limit violation is an error that names the path (all problems are listed); only
  `.git` entries (a directory or a regular file) and `__pycache__` directories are skipped. The
  whole tree is checked before anything is copied.
- A repository is fetched with the system `git` (`StageOptions::git_program` changes the
  executable name, default `git`), as an argv list and never through a shell:

  ```text
  git -c protocol.allow=never -c protocol.https.allow=always -c core.hooksPath=/dev/null
      -c core.fsmonitor=false -c core.symlinks=false -c credential.helper=
      -c filter.lfs.smudge= -c filter.lfs.process= -c filter.lfs.required=false
      -c http.followRedirects=initial
      clone --depth 1 --no-tags --single-branch --no-recurse-submodules -- <url> <dest>
  ```

  The environment is cleared and only has `PATH` and `LANG` (when set), `HOME` (a private
  directory inside the owner-only staging area, so no user configuration is found there), `GIT_CONFIG_GLOBAL=/dev/null`,
  `GIT_CONFIG_NOSYSTEM=1`, `GIT_TERMINAL_PROMPT=0`, `GIT_ASKPASS=` (empty: no helper, no prompt)
  and, only when present, `HTTPS_PROXY`, `https_proxy`, `NO_PROXY`, `no_proxy`, `SSL_CERT_FILE`
  and `SSL_CERT_DIR`. stdin is `/dev/null`; git runs in its own process group. The total deadline
  is 60 s (`StageOptions::deadline`, 50 ms-300 s) and the downloaded tree, `.git` included, may
  not exceed 32 MiB (`max_clone_bytes`); either limit, or the `CancelToken`, kills the whole
  group and reaps it. Diagnostics keep at most 4 KiB of stderr with the address removed. The
  commit is read with `git -C <dest> rev-parse HEAD` (same `-c` settings and environment) and
  must be 40 or 64 hex characters; then `.git` is deleted and the rest goes through the same
  bounded copy, so a cloned symlink or a tree over a limit is rejected. (With
  `core.symlinks=false` git itself writes a symlink as a plain file.)
- Validation is the registry's: `manifest.json` is parsed with its size cap, and the staged
  files are opened with `PluginRegistry::open` under a directory named after the manifest id (the
  project folder's own name does not matter), which checks the executable's confinement. Every
  problem is reported. `command` requirements are looked up on `PATH`; missing ones are flagged
  in the preview but never block the install.
- The `PluginPreview` has the id, name, version, protocol, actions (id, name, controls, setting
  id/label/type/required), requirements with a `missing` flag, the source, the commit (repositories
  only), the file count and the total bytes.

**Installing** (`install(&staged, plugins_root, InstallMode::New | Replace)`):

- The destination is `<plugins_root>/<id>`; the root is created owner-only when missing. A plugin
  already there is `InstallError::AlreadyInstalled { id, installed_version }` in `New` mode, so a
  UI can offer Replace.
- The files are copied into a hidden sibling (`.<id>.new-<pid>-<n>`; the registry skips names
  starting with `.`) with modes normalised (a file with any execute bit 0755, other files 0644,
  directories 0755), then moved with one `rename`. The executable path never points at a
  half-written directory.
- `Replace` first reads `plugins.json`: if it is invalid the install stops with
  `InstallError::InvalidState` before anything is touched. Otherwise the plugin id is removed from
  the enabled list (`PluginRegistry::set_enabled(id, false)`), the old directory is renamed to a
  hidden `.<id>.old-<pid>-<n>`, the new one is renamed in, and the backup is deleted only after
  that succeeded. On a failure in between the old directory (and its enabled choice) are put
  back. `Installed` reports `replaced` and `disabled`.
- Install never enables a plugin; the user enables it explicitly, also after a replace. A
  request that is already running keeps the old process (it was started from the old files); the
  next request uses the new plugin, once enabled. A crash can leave hidden `.<id>.new-*` or
  `.<id>.old-*` directories; they are ignored and never reused.

**Removing** (`remove(id, plugins_root, config_dir)`, synchronous: call it from a worker thread;
the bindings first, with `LayerStore::remove_plugin_bindings`):

- `LayerStore::count_plugin_bindings(id)` says what `remove_plugin_bindings(id)` would do
  (`PluginBindingCounts { deleted, changed, pages }`); the removal takes every binding of that
  plugin id (matched whole) off every keypad layer and touch page, selected or not, for every
  trigger, with the page return and live information of a deleted trigger. A multi action loses
  only the plugin's steps and is deleted when no action step is left. A store that cannot be
  saved (unreadable layer configuration, invalid touch configuration) refuses with
  `InvalidData` and changes nothing; nothing is written until `persist`.
- `remove` accepts only an id that passes `valid_id` and a plain folder `<plugins_root>/<id>`
  (never a symbolic link); an invalid `plugins.json` refuses before anything changes. The id
  leaves the enabled list first (atomic write), the folder is renamed to a hidden `.<id>.old-*`
  sibling and deleted, then `<config_dir>/plugins/<id>` (`plugin_config_folder`) is deleted when
  something is there (a symbolic link is removed, never followed; nothing in it is read). A
  failure stops at that step and `RemoveError::Io` says what was already done. `Removed` reports
  the folder, whether it was disabled and the config folder. A later install starts disabled.

**Errors**: `SourceError` (a readable reason), `StageError` (`Source`, `Invalid(problems)`,
`GitMissing`, `GitFailed { status, diagnostics }`, `DeadlineExceeded`, `TooLarge { limit }`,
`Cancelled`, `BadCommit`, `Io`) and `InstallError` (`AlreadyInstalled`, `InvalidState`, `Io`).
All implement `Display` with user-facing text.

## Add plugin dialog

The binding toolbar (the Action library's title row, at the top of the left panel) always shows an icon-only **Add plugin** button, immediately left of
**Update plugins** (the Actions sidebar keeps a **Plugins** heading) (`src/plugin_add_ui.rs`, behaviour contract in `DESIGN.md`). The dialog is a thin, asynchronous
client of the library above: it checks the entry with `parse_source_in` and `stage` on a worker
thread, shows the `PluginPreview`, and calls `install` only for a preview of exactly the text in
the entry; Replace is offered only after `AlreadyInstalled` and needs its own press. It never
enables or runs a plugin, installs, replaces and removals are serialised across the app (one slot
for every model's session), and closing the dialog cancels
the check and deletes the staged copy. Every `SourceError`, `StageError` and `InstallError` is
shown as a readable sentence. The author-facing description, with the dialog's messages and the
repository rules, is in [the SDK guide](plugin-sdk.html#installing). Not supported yet: SSH or
private repositories, choosing a branch, tag or commit, and automatic updates. Removing a plugin
is the red trash icon button beside Details in the plugin's opened sidebar item (tooltip "Remove plugin…"; see "In the app").

## Tests

`cargo test --offline --test plugin_host`, `--test plugin_bindings`, `--test plugin_requirements`,
`--test plugin_remove_tests` (scratch roots only), `--test plugin_live_values`,
`--test plugin_standalone_values`, `--test layers_legacy_compat`, `--test plugin_validate` and
`--test plugin_install` (fake git scripts and a local `file://`
repository only; no network) run generated `/bin/sh`
fixtures only; `--test plugin_sdk` runs the harmless `examples/plugin-template` through the
validator (and its Python tests when `python3` exists) and checks that this page and the SDK guide
state the host's real limits. None needs a display, hardware or network. The worker and sidebar tests live in
the binary (`cargo test --bin sdeck-plus plugin`; GTK ones need a display).
