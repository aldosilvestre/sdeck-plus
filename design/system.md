# sdeck-plus design system

Synced from the native GTK4 app, read only. Sources read: `src/ui.css` (dark default, token definitions and component rules), `src/ui-light.css` (light overrides of the same tokens), `DESIGN.md` (visual and interaction contract, section 2 Color), and the shipped screenshots `docs/screenshots/main-window.png` / `main-window-light.png` as a visual cross-check. `docs/assets/site.css` is the marketing site and is deliberately ignored.

Re-synced 2026-12-22 (correction): the previous sync described a violet design. The shipped window is **cyan**: `desk_cyan` is the primary (suggested) action fill, the selection edge, the focus outline, the checked check box, the switch fill and the selected-control ring. `desk_violet` is now only an accent (media tone icons, folder icon, toast action, Virtual Deck badge, plugin monogram text). What changed against the earlier file:

- `desk_bg` `#15191f` -> `#111419`, `desk_surface` `#20262e` -> `#1c2027`, `desk_field` `#191e25` -> `#15191f`, `desk_edge` `#353e49` -> `#343b45` (dark).
- `desk_selection` `#4e426d` -> `#253c46` (dark) and `#e8e1f6` -> `#d9edf0` (light): a cyan-tinted teal, not a violet.
- New tokens: `desk_cyan_hover`, `desk_cyan_pressed`, `desk_ring`, `desk_ring_gap`, `desk_live_press`, `desk_live_rotate`, `desk_live_touch`. Gone: `desk_violet_hover`, `desk_violet_pressed` (no such token in the CSS).
- `.title` is 16 / 700 (it was 20); the panel heading is 15 / 700; the page title 17 / 700.
- The light error, success and warning in `design/system.html` had drifted from the CSS; they now match it.

Every value below was found in those files. Where a value is not declared (the font family, widget heights that GTK derives) it says so.

## Colors

Tokens are `@define-color desk_*` in `src/ui.css` (dark); `src/ui-light.css` redefines the same names. Dark is the default.

| Token | Dark | Light | Usage | Source |
| --- | --- | --- | --- | --- |
| `desk_bg` | `#111419` | `#f3f5f7` | window, scrolled area, app-shell and canvas background; text on cyan buttons; the switch knob when on | src/ui.css, src/ui-light.css |
| `desk_surface` | `#1c2027` | `#ffffff` | header, profile bar, side panels, cards, popovers, dialogs, reference table | src/ui.css, src/ui-light.css |
| `desk_field` | `#15191f` | `#f7f8fa` | buttons, entries, inset rows, chips, count pills, disabled controls | src/ui.css, src/ui-light.css |
| `desk_hover` | `#303943` | `#e6eaef` | hover fill, toast fill | src/ui.css, src/ui-light.css |
| `desk_edge` | `#343b45` | `#d7dde4` | card, chip, separator and list borders, panel dividers | src/ui.css, src/ui-light.css |
| `desk_control_edge` | `#76828f` | `#7a8491` | border of buttons, entries, switches and check boxes (3:1 control boundary); scrollbar thumb | src/ui.css, src/ui-light.css |
| `desk_ink` | `#f1f4f7` | `#242c35` | primary text | src/ui.css, src/ui-light.css |
| `desk_muted` | `#b0bac6` | `#536170` | secondary text, helper, disabled text, scrollbar hover | src/ui.css, src/ui-light.css |
| `desk_faint` | `#858e98` | `#6b7682` | non-interactive rail heading (PROFILES); 4.6:1 on `desk_surface` | src/ui.css, src/ui-light.css |
| `desk_cyan` | `#85dce8` | `#0e7183` | primary (suggested) action fill, selected-state inset edge, keyboard focus outline, entry focus edge, check box on, switch on, caret, text selection, links, scrollbar drag, note icons, update indicator, inspector binding icon | src/ui.css, src/ui-light.css |
| `desk_cyan_hover` | `#a3e8f0` | `#0b6272` | `.suggested-action:hover` | src/ui.css, src/ui-light.css |
| `desk_cyan_pressed` | `#61c2d2` | `#075467` | `.suggested-action:active` | src/ui.css, src/ui-light.css |
| `desk_selection` | `#253c46` | `#d9edf0` | selected segment / tab / toggle / row fill; cyan text on it reaches 4.5:1 | src/ui.css, src/ui-light.css |
| `desk_violet` | `#b6a1ef` | `#6746bb` | accent only: media-tone catalog icons, folder icon, toast action, Virtual Deck badge, plugin monogram, pressed-button tint | src/ui.css, src/ui-light.css |
| `desk_error` | `#fb778a` | `#b4223b` | error text, destructive actions, `.status-error` | src/ui.css, src/ui-light.css |
| `desk_success` | `#7de2b3` | `#176d49` | success text, `.status-online` | src/ui.css, src/ui-light.css |
| `desk_warning` | `#f9cc7a` | `#815900` | warning text, `.status-idle`, system-tone catalog icons | src/ui.css, src/ui-light.css |
| `desk_ring` | `#85dce8` | `#85dce8` | the selected control's 5px ring on the hardware preview | src/ui.css, src/ui-light.css |
| `desk_ring_gap` | `#111419` | `#111419` | the 2px gap between the hardware and its ring (same in both themes) | src/ui.css, src/ui-light.css |
| `desk_live_press` | `#22c55e` | `#22c55e` | outline while a key, touch button or dial is held | src/ui.css, src/ui-light.css |
| `desk_live_rotate` | `#f59e0b` | `#f59e0b` | outline for 300 ms on a dial turn | src/ui.css, src/ui-light.css |
| `desk_live_touch` | `#67e8f9` | `#67e8f9` | wash over a touched strip zone | src/ui.css, src/ui-light.css |

Catalog icon tones (`.catalog-tone-*` in src/ui.css): default cyan, Media `desk_violet`, System `desk_warning`, OBS `desk_error`, Device `desk_success`.

Derived (also from the sources):

| Name | Dark | Light | Usage | Source |
| --- | --- | --- | --- | --- |
| tone fill | `alpha(tone, 0.16)` | same | `.status-*` badge fill, banner fill, label alerts | src/ui.css |
| tone edge | `alpha(tone, 0.55)` | same | `.status-*` badge border | src/ui.css |
| danger fill / edge | `alpha(error, 0.14)` / `alpha(error, 0.5)` (hover fill `alpha(error, 0.24)`) | same | `button.destructive-action`, `.confirm-dialog button.destructive-action` | src/ui.css |
| flat danger hover | `alpha(error, 0.12)` | same | flat trash icons, command-row destructive | src/ui.css |
| pressed (`:active`) | `mix(desk_hover, desk_violet, 0.18)` | same | plain `button:active` | src/ui.css |
| checked / selected | `desk_selection` fill + `inset 0 0 0 1px desk_cyan` | same | `button:checked`, `popover row:selected`, `.modifier-toggles > button:checked`, profile tab | src/ui.css |
| hairline | `alpha(edge, 0.6-0.8)` | same | catalog section and toolbar dividers | src/ui.css |
| canvas dot | `alpha(ink, 0.10)` on a 15px grid, 0.7px dot | same | `.studio-canvas` dotted background | src/ui.css |

## Typography

- Family: not declared in the CSS; the app uses the GTK system font. Artboards use a system stack (`system-ui`), and `monospace` for chips and key hints (declared: `.reference-chip`, `.reference-row label`, `.key-hint`, `.plugin-mono`).
- Base size: `.app-shell` 14px (src/ui.css).

| Role | Size / weight | Class | Source |
| --- | --- | --- | --- |
| App title (SDECK-PLUS) | 16 / 700 | `.title` | src/ui.css |
| Panel heading ("Action library", "Inspector") | 15 / 700 | `.studio-heading` | src/ui.css |
| Page title ("Base / Everyday") | 17 / 700 | `.canvas-title` | src/ui.css |
| Control heading ("Configuring: Key 1") | 18 / 700 (16 inside the inspector selection block) | `.control-heading`, `.inspector-selection .control-heading` | src/ui.css |
| Dialog / confirm title | 16 / 700 | `.dialog-title`, `.confirm-dialog label.title` | src/ui.css |
| Section label | 14 / 600 | `.section-label` | src/ui.css |
| Body / field label | 14 / 400 | `.field-label`, `.app-shell` | src/ui.css |
| Muted / helper | 13 / 400, `desk_muted` | `.muted`, `.helper` | src/ui.css |
| Status / inspector heading / binding status / catalog category | 13 / 600-700 | `.status`, `.inspector-heading`, `.binding-status`, `.catalog-category-name` | src/ui.css |
| Library row | 13 / 400 | `.catalog-action` | src/ui.css |
| Plugin add title | 14 / 600 | `.plugin-add-title` | src/ui.css |
| Button text editor lines (context, unsaved, overflow) | 13 | `.button-text-context`, `.button-text-unsaved`, `.button-text-overflow` | src/ui.css |
| Chip | 12 monospace | `.reference-chip`, `.plugin-chip` | src/ui.css |
| Rail badge / small muted label | 12 | `.rail-badge`, `.model-selector label.muted` | src/ui.css |
| Rail heading (PROFILES) | 11 / 400, letter-spacing 1px, `desk_faint` | `.rail-heading` | src/ui.css |
| Model name (STREAM DECK +) | 11 / 600, letter-spacing 1.3px, `desk_muted` | `.model-name` | src/ui.css |
| Catalog group / plugin heading / subtitle / count | 11 / 700 (group, heading), 11 (subtitle, count), `desk_muted` | `.catalog-group`, `.plugin-heading`, `.catalog-subtitle`, `.catalog-count` | src/ui.css |
| Key hint | 11 monospace, muted | `.key-hint` | src/ui.css |

## Spacing

Declared paddings and gaps in the sources: 2, 3, 4, 5, 6, 8, 10, 12, 14, 16, 18, 20 px (cards 12, editor card 14px 16px, buttons 6px 12px, popover 6, popover rows 8px 10px, dialog content 14 with 10px gap, folder list rows 4px 6px 4px 12px, catalog 14px 12px, studio header 10px 16px, profile tabs header 5px 16px, canvas header 16px 14px 0, toast 8px 8px 8px 16px, banner 6px 10px). Source: src/ui.css. DESIGN.md section 4 adds 4px label stacks, 8px compact controls, 12px action/tool gaps, 16px editor padding and region gaps.

## Radius

| Element | Radius | Source |
| --- | --- | --- |
| Card, tab header | 14px | src/ui.css (`.card`, `.plugin-monogram`) |
| Popover (menus, dropdown lists, form and help popovers), dialog | 12px | src/ui.css (`popover > contents`, `.form-popover > contents`, `.help-popover > contents`, `window.popup-dialog`) |
| Toast, toast buttons, switch, count pill | 999px | src/ui.css (`.toast`, `.toast button`, `switch`, `.catalog-count`) |
| Boxed lists, reference table | 10px | src/ui.css (`.folder-list`, `.reference-table`) |
| Buttons (34px), popover rows, tooltips, banners, fields, tabs, notes, status badges, catalog category rows, key and control surfaces | 8px | src/ui.css (`button`, `popover row`, `tooltip`, `.banner`, `.status`, `.profile-note`, `.catalog-category`, `.key-surface`) |
| Chip, small toggle, catalog action rows, plugin tools | 6px | src/ui.css (`.reference-chip`, `.button-text-position button`, `.catalog-action`, `button.plugin-tool`) |

## Shadows

| Name | Value | Source |
| --- | --- | --- |
| Card inset highlight | `inset 0 1px alpha(desk_ink, 0.025)` | src/ui.css `.card` |
| Popover / tooltip | dark `0 8px 24px alpha(desk_bg, 0.55)`; light `0 8px 24px alpha(desk_ink, 0.18)` | src/ui.css, src/ui-light.css |
| Toast | dark `0 4px 16px alpha(#000000, 0.30)`; light `0 4px 16px alpha(desk_ink, 0.18)` | src/ui.css, src/ui-light.css |
| Form, help and plugin popover | dark `0 8px 24px alpha(black, 0.45)`; light `0 8px 24px alpha(desk_ink, 0.18)` | src/ui.css, src/ui-light.css |
| Selected / pressed control | `inset 0 0 0 1px desk_cyan` | src/ui.css `button:checked`, `popover row:selected`, `.modifier-toggles > button:checked`, `.profile-tabs tab:checked` |
| Entry focus | `inset 0 0 0 1px desk_cyan` | src/ui.css `entry:focus-within` |
| Selected hardware control | `0 0 0 2px desk_ring_gap, 0 0 0 5px desk_ring` | src/ui.css `.control-selected` |

No blur, backdrop filter or complex gradients exist outside the hardware preview chassis.

## Focus

Keyboard focus is a 2px `desk_cyan` outline: `outline: 2px solid @desk_cyan; outline-offset: -2px` on buttons, dropdowns, text views, tabs, rows, catalog entries and selectable controls (offset 2px on links and switches). Entries and spin buttons use `entry:focus-within` (1px inset cyan edge). Focus is never the same as selection: selection is the teal `desk_selection` fill with a 1px inset cyan edge (and the 5px ring on hardware). Source: src/ui.css; DESIGN.md.

## Components

| Component | Rule | Source |
| --- | --- | --- |
| Button | fill `desk_field`, ink text, 1px `desk_control_edge`, radius 8, padding 6px 12px, `min-height` 20px (content box; GTK adds padding and edge, 34px total), icon-label gap 6 (`border-spacing`), no shadow; hover `desk_hover`; active mix of hover and violet 18%; pressed (`:checked`) `desk_selection` fill with `inset 0 0 0 1px desk_cyan`; disabled muted text on field | src/ui.css `button`, `button:checked` |
| Flat button | transparent fill AND transparent edge, `desk_hover` on hover, `desk_selection` when checked | src/ui.css `button.flat` |
| Suggested action (cyan) | fill `desk_cyan`, text `desk_bg`, weight 600, no edge; hover `desk_cyan_hover`, active `desk_cyan_pressed`; disabled `desk_field`, muted text, `desk_edge` border | src/ui.css `.suggested-action` |
| Danger (destructive) | error text while enabled, fill `alpha(error, 0.14)`, 1px `alpha(error, 0.5)` edge, weight 600; disabled falls back to field fill, control edge, weight 400; flat destructive icons stay transparent with `alpha(error, 0.12)` on hover; the inspector's Remove binding is transparent until hovered | src/ui.css `.destructive-action:not(:disabled)`, `button.destructive-action`, `.inspector-actions button.destructive-action` |
| Icon-only button | `button.icon-only` min 32px square + 1px edge = 34px, padding 0; the toolbars set 34px; needs an accessible name | src/ui.css `button.icon-only`, `.binding-toolbar button.icon-only` |
| Page bar | Previous, Next and Parent are separate flat buttons, 4px apart (`.page-navigation`); edits use `button.flat` | src/ui.css `.page-navigation`, `.page-edits button.flat` |
| Studio header | `desk_surface`, 10px 16px padding, 1px `desk_edge` line under it; one row | src/ui.css `.studio-header` |
| Studio canvas | `desk_bg` with the dotted grid (see Colors, canvas dot); the navigation card inside it is transparent | src/ui.css `.studio-canvas` |
| Profile tab | transparent, muted text, radius 8, padding 3px 8px; checked `desk_selection` fill, `desk_cyan` text, 600, inset cyan edge; each tab carries frameless 18px Edit and Delete icons (`.profile-row button.rail-row-action`) | src/ui.css `.profile-tabs`, `.profile-row` |
| Entry | field fill and control edge like a button, caret `desk_cyan`, selection `desk_cyan` on `desk_bg` text; `:focus-within` 1px inset cyan | src/ui.css |
| Card | `desk_surface`, 1px `desk_edge`, radius 14, padding 12 (editor card 14px 16px, square, left line), inset 1px highlight | src/ui.css `.card`, `.editor-card` |
| Action library row | `.catalog-action` 13px, min-height 30, radius 6, hover `desk_hover` + `desk_edge` border; category row min-height 32, radius 8, 13 / 700 name and a count pill; grip dots `desk_muted` at 45% opacity | src/ui.css `.catalog-*` |
| Chip | monospace 12, padding 3px 8px, radius 6, `desk_field` fill, 1px `desk_edge` | src/ui.css `.reference-chip`, `.plugin-chip` |
| Count pill | 11px muted on `desk_field`, radius 999, padding 1px 7px | src/ui.css `.catalog-count` |
| Switch | field fill, 1px control edge, radius 999, 16px muted knob with 2px margin; checked `desk_cyan` fill and the knob turns `desk_bg`; focus outline offset 2px | src/ui.css `switch` |
| Check box | field fill, control edge; checked fill `desk_cyan` | src/ui.css `checkbutton` |
| Feedback text | `.feedback-error` error; `.feedback-success` success; `.feedback-warning` warning; always paired with words, never colour alone | src/ui.css |
| Status badge | 13 / 600, padding 8px 12px, radius 8, tone text on `alpha(tone, 0.16)` with `alpha(tone, 0.55)` border (`.status-idle` warning, `.status-online` success, `.status-error` error, `.status-virtual` violet) | src/ui.css `.status` |
| Note, hint, callout (profile note, plugin callouts, first-run guide) | padding 8px 10px, radius 8, 1px border on all four sides; neutral hint: `desk_field` fill and `desk_edge`; info: `alpha(desk_cyan, 0.08)` and `desk_edge`; warning and error: `alpha(tone, 0.08)` fill and `alpha(tone, 0.35)` edge; ink or muted text; tone only on a 16px line icon at the left of the first line. One plain hint is helper text with no box | "No one-sided accent edges" below; `.profile-note`, `.plugin-callout` |
| Popover | `desk_surface`, 1px `desk_edge`, radius 12, padding 6, shadow per Shadows; no arrow | src/ui.css `popover > contents` |
| Popover row (menu, dropdown list) | `min-height` 22px + padding 8px 10px = 38px, radius 8, 10px gap, hover `desk_hover`, selected `desk_selection` + inset cyan; separator 1px `desk_edge` with 6px vertical margin | src/ui.css `popover row`, `popover listview > row`, `popover separator` |
| Command row (key / header menu) | button row: padding 8px 10px, radius 8, min-width 160, transparent fill and edge, hover `desk_hover`, checked selection + inset cyan; destructive variant in error text | src/ui.css `popover.command-menu button.command-row` |
| Form popover | bold `.popover-title` and muted `.popover-subtitle` inside the body (no title bar), violet `.popover-icon` | src/ui.css `.form-popover` |
| Dialog | `desk_surface`, 1px `desk_edge`, radius 12; content padding 14, gap 10; title 16 / 700; body 13 muted; one right-aligned action row, dismissal first with its `Esc` key hint | src/ui.css `window.popup-dialog`, `.popup-dialog .dialog-vbox`, `.dialog-title`, `.confirm-dialog label` |
| Toast | `desk_hover` fill, 1px `desk_edge`, radius 999, padding 8px 8px 8px 16px, top centre 24px below the window edge, shadow per Shadows; buttons 28px minimum; action in `desk_violet` weight 600 (success 5 s, with an action 10 s) | src/ui.css `.toast`, `.toast .toast-action`; DESIGN.md "Overlays and feedback" |
| Key hint | monospace 11, muted on `desk_field`, 1px `desk_edge`, radius 6, padding 0 6px, after a button caption (`Cancel Esc`) | src/ui.css `.key-hint` |
| Banner | the note style: padding 8px 10px, radius 8, `alpha(tone, 0.08)` fill, 1px border on all four sides (`desk_edge` for info and success, `alpha(tone, 0.35)` for warning and error), message in ink, tone on the glyph only | "No one-sided accent edges" below; src/ui.css `.banner` still has 0.16 fill and no border |
| Segmented tabs / linked buttons | linked buttons: radius 8 on the outer corners only, shared edge; checked: `desk_selection` fill, ink text, weight 600, 1px inset cyan edge (`.modifier-toggles`, `.sidebar-tabs`); unchecked muted on transparent | src/ui.css `.linked`, `stackswitcher`, `.sidebar-tabs`, `.modifier-toggles` |
| Boxed list | `desk_field`, 1px `desk_edge`, radius 10; rows min-height 40, padding 4px 6px 4px 12px, 1px dividers, hover `desk_hover` | src/ui.css `.folder-list` |
| Separator | 1px `desk_edge` | src/ui.css `separator` |
| Plugin heading | 11 / 700 muted label with padding 2px 8px 0 | src/ui.css `.plugin-heading` |
| Plugin tool | 28px quiet icon button, radius 6, muted until hover; destructive variant in error | src/ui.css `button.plugin-tool` |

## No one-sided accent edges

Rule (user decision, 2026-12-23): notes, hints, callouts, banners and guides never carry an accent stripe on one side: no `border-left` wider or differently coloured than the other three, no inset shadow and no pseudo-element bar. Use the note and banner rows above.

Reason: the user found the left stripe on the "Automatic switching" note unattractive and out of line with the app. Every other surface is edged evenly (cards, popovers, dialogs, fields, and the selected state's 1px cyan inset on all sides), so a one-sided bar reads as a foreign mark and competes with selection and focus. Structural 1px dividers between panels stay.

## Hardware preview

The device drawing in the main window (and the base for a virtual device face). Literal colors, not `desk_*` tokens; the graphite hardware is identical in both themes.

| Element | Value | Source |
| --- | --- | --- |
| `.hardware-chassis` | `linear-gradient(135deg, #41424a, #25272e)`, radius 26px, `inset 0 1px alpha(#ffffff, 0.18), inset 0 -1px alpha(#000000, 0.45), 0 5px 8px alpha(#000000, 0.3)` | src/ui.css |
| `.hardware-brand` | `#c5c7ce`, 11 / 700, letter-spacing 1.6px | src/ui.css |
| `.hardware-rail` | `linear-gradient(180deg, #22282e, #343c44)`, radius 28px, `inset 0 1px 2px alpha(#000000, 0.35), inset 0 -1px alpha(#ffffff, 0.08)` | src/ui.css |
| Bezel / key / strip / window surface | `#08090b`; bezel radius 2px | src/ui.css `.hardware-bezel, .key-surface, ...` |
| `.key-surface` | radius 8px, `inset 0 0 0 2px #515b65`; active `#174936` | src/ui.css |
| `.encoder` | 46px circle, `radial-gradient(circle at 35% 30%, #68737e, #343c44)`, `inset 0 1px 1px alpha(#ffffff, 0.30), inset 0 -2px 2px alpha(#000000, 0.45), 0 2px 3px alpha(#000000, 0.35)`; hover `#7b8793 -> #414b55` | src/ui.css |
| Surface hover | `#11151a` | src/ui.css `.window-surface:hover`, `.background-surface:hover` |
| `.touch-button` | `radial-gradient(circle, #1d2228, #08090b)`, radius 50%, `inset 0 0 0 2px #515b65`; hover `radial-gradient(circle, #2c343c, #11151a)` | src/ui.css |
| `.background-surface` (Classic keypad background) | `#08090b`, radius 6px, `inset 0 0 0 1px #515b65`, padding 2px 8px; caption `#c9d1d9` 11 / 600 | src/ui.css |
| Strip zone hover | `alpha(#f0f0f2, 0.12)` | src/ui.css `.strip-zone:hover` |
| Button text on a key | `#ffffff` with a thin `#000000` outline, fixed (no colour option), 2px of 120 from the edges | src/image_output.rs `compose_button_text_over` |
| Pressed control | `outline: 4px solid desk_live_press`, offset -4px, `filter: brightness(1.25)` | src/ui.css `.control-pressed` |
| Touch display / dial legend / key tile | `#b4f1da` 11 / 600; `#d5dce5` 10 / 600; `#c2ccdc` 11 / 700 | src/ui.css |
| Multi-step number | 13 / 700 `desk_muted` | src/ui.css `.multi-step-number` |

Key artwork on the preview (the screenshot keys: blue `#254b75`, purple `#5c3566`, teal `#245c58`, brown `#66462c`, violet `#55447a`) is the user's own picture colour, not a token.

## Motion

Transitions are 140ms ease-out on background-color and color, only when the app's motion setting is on (`.motion-enabled`); otherwise 0ms. Artboards honour `prefers-reduced-motion`. Source: src/ui.css.
