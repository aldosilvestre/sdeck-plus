# Binding icon style

Polish the icons drawn for bindings on keys and touch strip sections (window preview and device). Optional request, done after the plugin section fixes, as its own commit so it can be adjusted or reverted alone.

## Specs

- S1 (L1): "tambien si puedes estiliza aun mas los iconos que estan en los touch o bindings."
- S2 (derived, scope): the binding icons of `src/binding_icons.rs` as composed on keys (`compose_key_image_over_for`) and touch sections (`compose_span_image_for`), shared by the preview and the device image. No stored data changes: icons are derived from the action, ids of `BindingIcon::id()` stay.
- S3 (derived; the parent's design decisions from the code map L2, to be judged by the user on before/after renders):
  1. Icon chip: on keys and touch sections the glyph sits inside a rounded-square chip tinted with its family accent (soft accent fill plus a thin accent edge), so every binding reads as one family of "app-like" icons instead of thin line art on black. The glyph keeps the two-tone language (soft fill under a solid stroke) and the drop shadow.
  2. One line weight: glyphs use the base stroke; the per-icon overrides (1.3 to 3.2) are reduced to the base and one emphasis weight. Below 24 px (menus, badges) the stroke never gets thinner than 1.25 device px.
  3. Optical centring: every glyph is centred on its ink box inside the chip; the live-info red overlays (muted speaker/microphone cross and slash) move with their glyphs.
  4. Key layout on an 8 px grid of the 120 px key: chip centred in the upper part, caption (bold, 14 px, at most 2 lines) under it with at least 8 px bottom margin; the top-text variant mirrors it. Rules about user text (centred/vertical text removes the icon), artwork, plugin default images, timer keys, Classic keypad backgrounds and the missing-file cross keep working.
  5. Touch section layout: chip at the left inside the existing tile, caption (bold, 17 px, at most 2 lines) vertically centred on the chip; on merged (wide) sections chip and caption are centred as one group; page-indicator room stays clear.
  6. Plugin bindings get their own glyph (a plug), id `plugin`; `More` stays for the other "More actions". Existing ids never change.
  7. No stored data changes; preview and device keep sharing the same composition code.

## Tasks

- T1 [S1 S2 S3] restyle with before/after contact sheets and device renders; re-baseline only look-pinning hashes — worker — commit: pending

## Log

- L1 (user, verbatim): "tambien si puedes estiliza aun mas los iconos que estan en los touch o bindings."
- L2 (evidence, explore mxsi81v7-a-tuzj, code reading only): icons are hand-drawn cairo paths on a 24-unit grid (src/binding_icons.rs: enum :31-101, STROKE 1.85 :388, SOFT_ALPHA 0.35 :386, per-icon strokes 1.3-3.2, accent per family :416-428, shadow :547-643); key layout :879-918 (icon 50 px centred at (60,39), caption bold Sans 14 px at y 72, no tile, pure black); section layout :1014-1057 (tile `draw_zone_tile` :1096 alpha 0.15, icon 58 px flush left, caption 17 px); preview and device share the code (main.rs:4946-5013, image_output.rs:1036-1098); live info shares glyphs and tile (info_render.rs:315-319, 446-475, red overlays depend on glyph coordinates). Nothing about icons is stored. Look-pinning tests: src/binding_icons/tests.rs (:690 two-tone alpha, :703 shadow, :308-409 key/section bands, :616-657 captions/tile), src/tests/binding_icon_tests.rs:432-447, tests/merged_sections_runtime.rs:460-462/:636-647, tests/device_model.rs:418-421 hashes "info_zone 1..4". Contact sheet: `STREAMDECK_ICON_SHEET=<png> cargo test --offline --lib binding_icons::tests::icon_contact_sheet_when_explicitly_requested -- --exact`.
