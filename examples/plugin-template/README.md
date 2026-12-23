# sdeck-plugin-hello

A tiny starter plugin for [sdeck-plus](https://github.com/aldosilvestre/sdeck-plus) (protocol v1,
Python 3 standard library only). It has one action, `say-hello`, that returns a greeting, and one
live value, `clock`. It has no side effects: no network, no subprocess, no files. Copy this folder,
rename it and replace the action and the value with your own. The full guide is the SDK page (`docs/plugin-sdk.html` in sdeck-plus).

| Action | Controls | Settings |
|---|---|---|
| `say-hello` | key, dial press | `name` (text, up to 32 characters, default `world`), `shout` (boolean, default off) |

| Value | Refresh | Settings |
|---|---|---|
| `clock` | every 5 s (`refresh_seconds`) | `utc` (boolean, default off) |

`clock` is a **standalone** value: it declares its own `settings`, so it can be shown with no
action on any key, dial or touch section: choose the control, open **How it looks**, turn on
**Show live information** and set **Information type** to *Plugin display value*. The app asks again
every 5 seconds while a key that shows it is visible, with the settings of that key (one key can
show local time, another UTC). The answer is the current time as
the headline, the zone as the detail and a bar that fills over each minute.

| Preset | What it lays out |
|---|---|
| `greetings` | key 1: `say-hello`; key 2: `say-hello` with `name` `team`, shouted. Fits every model |

A preset is only a suggestion: the app applies it when you pick it and confirm, on a new page.

## Dependencies

The app shows these in the plugin's **Details**, and **Plugins** flags a missing required command.
It never installs anything for you.

| Kind | Name | Needed for | Notes |
|---|---|---|---|
| command | `python3` | everything | 3.8 or newer; standard library only, no pip packages |

## Use it as a starting point

1. Copy this folder to `sdeck-plugin-<your-id>` and make it its own Git repository.
2. Edit `manifest.json`: change `id`, `name`, `version`, the actions, the `values`, the
   `requirements` and the `presets` (or delete the `presets` array).
3. Edit `run` (keep it executable) and `tests/test_run.py`; update `LICENSE` with your name.
4. Update the Dependencies table above.

## Test

```sh
python3 -B -I -m unittest discover -s tests -v
```

From an sdeck-plus checkout, validate the project without running it, then ask the validator to
run it once (`--invoke` **runs the plugin** with your privileges):

```sh
cargo run --offline --example plugin_validate -- /path/to/sdeck-plugin-hello
cargo run --offline --example plugin_validate -- /path/to/sdeck-plugin-hello \
    --invoke say-hello --settings '{"name":"Ada"}'
```

## Install

Copy `manifest.json` and `run` to `<data dir>/sdeck-plus/plugins/hello/` (usually
`~/.local/share/sdeck-plus/plugins/hello/`; the folder name must equal the manifest `id`, and
`run` must stay executable). In the app press **Update plugins** (the refresh button beside
**Plugins**, at the bottom left), open **Plugins** and turn on the switch of **Hello**. Only
`manifest.json` and `run` are needed at runtime. Plugins run with your user's privileges: read
`run` before enabling it.

To remove it, open **Plugins**, press the red trash button beside the ⓘ (Details) button of
**Hello** and confirm: the app deletes every binding that uses it (on every Stream Deck model), its folder and its config folder
`~/.config/sdeck-plus/plugins/hello/` (Hello keeps nothing there). There is no undo.

## Compatibility

Plugin protocol 1. The `requirements` and `presets` lists, and the `refresh_seconds` and `settings`
keys of a value, need an sdeck-plus build that knows those fields (older builds reject unknown
manifest fields); without them, delete the arrays and the `values` entry.
