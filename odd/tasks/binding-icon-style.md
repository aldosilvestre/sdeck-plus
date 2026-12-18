# Binding icon style

Polish the icons drawn for bindings on keys and touch strip sections (window preview and device). Optional request, done after the plugin section fixes, as its own commit so it can be adjusted or reverted alone.

## Specs

- S1 (L1): "tambien si puedes estiliza aun mas los iconos que estan en los touch o bindings."
- S2 (derived, scope): the binding icons of `src/binding_icons.rs` as composed on keys (`compose_key_image_over_for`) and touch sections (`compose_span_image_for`), shared by the preview and the device image. No stored data changes: icons are derived from the action, ids of `BindingIcon::id()` stay.
- S3 (derived, direction; parent's design decisions from the code map L2): one consistent line weight across all 59 glyphs at the composed sizes; optical centring of off-centre glyphs; keys get the same soft tile language as touch sections so both read as one family; icon and caption placed on a shared grid with an even bottom margin on keys; on touch sections the icon and caption are aligned to each other and centred as a group on merged (wide) sections; the plugin/"More" icon gets a clearer shape. User artwork, plugin default images, button text rules, live info meaning and the red overlays keep working.

## Tasks

- T1 [S1 S2 S3] restyle with before/after contact sheets and device renders; re-baseline only look-pinning hashes — worker — commit: pending

## Log

- L1 (user, verbatim): "tambien si puedes estiliza aun mas los iconos que estan en los touch o bindings."
- L2 (evidence, explore mxsi81v7-a-tuzj, code reading only): icons are hand-drawn cairo paths on a 24-unit grid (src/binding_icons.rs: enum :31-101, STROKE 1.85 :388, SOFT_ALPHA 0.35 :386, per-icon strokes 1.3-3.2, accent per family :416-428, shadow :547-643); key layout :879-918 (icon 50 px centred at (60,39), caption bold Sans 14 px at y 72, no tile, pure black); section layout :1014-1057 (tile `draw_zone_tile` :1096 alpha 0.15, icon 58 px flush left, caption 17 px); preview and device share the code (main.rs:4946-5013, image_output.rs:1036-1098); live info shares glyphs and tile (info_render.rs:315-319, 446-475, red overlays depend on glyph coordinates). Nothing about icons is stored. Look-pinning tests: src/binding_icons/tests.rs (:690 two-tone alpha, :703 shadow, :308-409 key/section bands, :616-657 captions/tile), src/tests/binding_icon_tests.rs:432-447, tests/merged_sections_runtime.rs:460-462/:636-647, tests/device_model.rs:418-421 hashes "info_zone 1..4". Contact sheet: `STREAMDECK_ICON_SHEET=<png> cargo test --offline --lib binding_icons::tests::icon_contact_sheet_when_explicitly_requested -- --exact`.
