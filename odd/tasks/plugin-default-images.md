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

- T1 [S3 S5 S7 S8 S9] manifest `image` fields, validation, disk check, `MAX_IMAGE_BYTES`, resolver; docs + guards — inline — commit: pending
- T2 [S2 S4 S5 S6] fallback in the device snapshot and the in-app preview (keys, zones, Neo window showing a plugin value), SVG at target size, no "More" icon over it; tests — inline — commit: pending

## Log

- L1 (user, verbatim): "necesitamos agregar la posibilidad de que un plugin creado pueda definir sus propias imagenes de fondo por defecto."
- L2 (user answers): where = "Teclas (key)", "Zonas del touch strip", "Botones táctiles / ventana Neo"; granularity = "Por acción, con fallback al plugin"; priority = "El del usuario gana"; formats = "PNG, JPEG y SVG".
- L3 (user answers): Neo touch buttons = "Investigar y agregar soporte"; Neo window = "Cuando muestra un valor del plugin"; disabled = "No"; size = "4 MiB".
- L4 (evidence + user): Neo touch points are display-less RGB LED buttons (python-elgato-streamdeck `set_key_color`, elgato-streamdeck crate `set_touchpoint_color` 0x03 0x06, OpenDeck PR #208). User: "Dejarlos fuera".
