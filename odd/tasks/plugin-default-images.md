# Plugin default background images

A plugin may ship its own default background images in its folder and name them in `manifest.json`.
The host shows them on controls bound to its actions when the user assigned no artwork.
Branch `feat/plugin-default-images`.

## Specs

- S1 (L1): "necesitamos agregar la posibilidad de que un plugin creado pueda definir sus propias imagenes de fondo por defecto."
- S2 (L2, where): "Teclas (key)", "Zonas del touch strip". Neo window (L3): "Cuando muestra un valor del plugin". Neo touch buttons (L4): "Dejarlos fuera" (they are display-less RGB LED buttons).
- S3 (L2, granularity): "Por acción, con fallback al plugin". Manifest: optional top-level `image` and optional per-action `image`; an action without its own uses the plugin's.
- S4 (L2, priority): "El del usuario gana" — "La del plugin solo se usa si la tecla no tiene artwork propio (no se copia al store)". The image is never written to artwork.conf or the data root. When it shows, the binding's "More" icon is not drawn over it (like user artwork).
- S5 (L2, formats): "PNG, JPEG y SVG". SVG is rasterised at the target size.
- S6 (L3, disabled): "No" — "Igual que los display values: solo plugins habilitados; se vuelve al ícono 'More'". A missing or disabled plugin shows no image.
- S7 (L3, size): "4 MiB" per image file.
- S8 (safety, derived from existing executable rules): the image path is a plain relative path inside the plugin folder (no `..`, not absolute, symlinks resolving outside rejected), a regular file, extension `.png`, `.jpg`, `.jpeg` or `.svg`; otherwise the manifest is rejected like any other manifest error. Unknown fields stay rejected; a manifest without `image` behaves exactly as before.
- S9 (docs): docs/plugins.md, docs/plugin-sdk.html, docs/SKILL.md state the field and the 4 MiB limit (guarded by tests/plugin_sdk.rs); CHANGELOG entry.

## Tasks

- T1 [S3 S5 S7 S8 S9] manifest `image` fields, validation, disk check, `MAX_IMAGE_BYTES`, resolver; docs + guards — inline — commit: e8e70a9 (slice 1, ~450 lines incl. tests and docs)
- T2 [S2 S4 S5 S6] fallback in the device snapshot and the in-app preview (keys and touch strip zones), SVG at target size, no "More" icon over it; tests — gentle-ai-worker (context backstop) — commit: cdf07ee
- T3 [S2] Neo window showing a plugin value — deferred to a separate feature (L6); not in this branch

## Log

- L1 (user, verbatim): "necesitamos agregar la posibilidad de que un plugin creado pueda definir sus propias imagenes de fondo por defecto."
- L2 (user answers): where = "Teclas (key)", "Zonas del touch strip", "Botones táctiles / ventana Neo"; granularity = "Por acción, con fallback al plugin"; priority = "El del usuario gana"; formats = "PNG, JPEG y SVG".
- L3 (user answers): Neo touch buttons = "Investigar y agregar soporte"; Neo window = "Cuando muestra un valor del plugin"; disabled = "No"; size = "4 MiB".
- L4 (evidence + user): Neo touch points are display-less RGB LED buttons (python-elgato-streamdeck `set_key_color`, elgato-streamdeck crate `set_touchpoint_color` 0x03 0x06, OpenDeck PR #208). User: "Dejarlos fuera".
- L5 (evidence): the Neo info window only shows `InfoSource` live info (`info <page> window <source>`); `plugin_targets`/`shown_targets` in src/feature_runtime/plugin_values.rs cover keys and zones only, so the window never shows a plugin value and the S2 window case has nothing to attach to yet.
- L6 (user): Neo window = "Feature aparte después" — exclude it now; later a separate feature may let the window show plugin values (and then their image).
- L7 (evidence): gentle-ai-verify on e8e70a9 + docs edits: S3, S5 (manifest), S7, S8, S9 met (CHANGELOG pending with T2); no regressions; 8 plugin suites + lib plugins green. Added probe `the_registry_rechecks_an_image_replaced_after_the_scan` (green).
- L8 (evidence): T2 by gentle-ai-worker; checks: fmt + clippy clean; headless `cargo test --offline --no-fail-fast` 39 targets 1597 passed 0 failed (an earlier run had a one-off failure in unrelated `p8_shutdown_blanks_each_live_device...`, 3/3 green alone); GTK `--bin sdeck-plus` under xvfb 1920x1080: 541 passed, 2 ignored. Default 640x480 xvfb fails 4 unrelated plugin_add_ui/binding_icon tests on the base commit too.
- L9 (evidence): gentle-ai-verify on T2 working tree: S4, S5, S6 met, no regressions; PNG/JPEG prepare_jpeg output byte-identical to e8e70a9 (12/12 differential); only SVG artwork changes (sharper). Advisory: action_images stats files on the GTK thread on plugin-list changes only (acceptable).
