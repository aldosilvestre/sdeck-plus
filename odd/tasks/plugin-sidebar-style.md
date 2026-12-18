# Plugin items in the Action library

Restyle each plugin's item in the left Action library after the chosen artboard `design/plugin-section/06-sidebar-groups.html`.
Branch `feat/plugin-sidebar-style` from main d38a30d. The right Inspector is unchanged.

## Specs

- S1 (L1): "pero dejalo mas estelizado, como esta la seccion de los plugins, es inentendible, muy apretado todo."
- S2 (L2): "hay leyendas que pueden ir en un popover."
- S3 (L4): "tienen que estar la posibilidad de habilitar y deshabilitar el plugin, como asi tambien eliminarlo."
- S4 (L4): "podrias distinguir aquellas que son acciones del plugin de aquellos que son bindings"
- S5 (L3, L5): everything stays in the left sidebar: "Todos los cambios que pedi fueron para el sidebar de la izquierda". Chosen: "la version 6 es mejor".
- S6 (derived from artboard 06): plugin header row styled like the built-in category rows (icon, name, count, chevron), muted "Off" while disabled, warning mark with tooltip while a required command is missing; body indented under the header: one control row (On/Off switch, ⓘ popover with trust warning, full name, version, ID, folder and requirements Found / Missing / Not checked, quiet trash button opening the existing Remove confirmation); "Only enable plugins you trust." only while off; a labelled "Actions" group (draggable rows as today); a labelled "Bindings" group (presets: keypad-page icon, no grip, an Apply icon button with tooltip, description and unavailability reason in a popover). Unreadable plugin folders: one muted line with a popover. Behaviour of enable, Apply and Remove is unchanged (same confirmations, same refusals).
- S7 (docs): DESIGN.md, docs/docs.html and docs/plugins.md / docs/plugin-sdk.html / docs/SKILL.md describe the new layout where they describe the plugin item; screenshots regenerated; CHANGELOG entry.

- S8 (L10): "corrije todo lo que tengas que corregir del diseño para que quede limpio e entendible." The plugins section must be findable and its options (enable/disable, remove) understandable without explanation, judged on the user's real plugins.
- S9 (derived from L11, the parent's design decisions under S8; no further user questions):
  1. (rewritten by L15) The order of the Actions list stays as it always was: the built-in categories first (Basic … OBS), then the "Plugins" heading and the plugin items after the last built-in category. There is no "Built-in" heading.
  2. (rewritten by L15) The Add plugin and Update plugins buttons stay where they were before PR #43: icon buttons in the "Action library" title row, with their tooltips and accessible names; the "Plugins" heading is a plain heading again and the empty hint reads as before PR #43.
  3. Expanding any item of the list (plugin or built-in category) scrolls the library so the item's header and the start of its body are visible: the header goes to the top of the viewport when the whole item does not fit, otherwise the list scrolls just enough to show the whole item. Collapsing never scrolls.
  4. Control row of an opened plugin: switch, "On"/"Off", the Details ⓘ button, and a quiet text button "Remove…" in the error colour (flat, no fill, no icon) instead of the icon-only trash. Same confirmation as before.
  5. A disabled plugin that has presets still shows its "Bindings" group, dimmed, with Apply insensitive and the tooltip "Enable the plugin to apply."; nothing can be applied while it is off.
  6. The plugin name uses all the width the row has left (no fixed 126 px cap); it still ends in an ellipsis with the full name in the tooltip.

## Tasks

- T1 [S1-S7] implement artboard 06 in GTK with tests, captures and docs — gentle-ai-worker — commit: d256c78 (mockups 70a70a2)
- T2 [S3 S8] fix what the real-plugin captures show: findability of the Plugins section and of the enable/remove controls, labels and icons that need a caption, spacing; tests, captures, docs — gentle-ai-worker — commit: 61aceb9 (captures db76d49)
- T3 [S9.1 S9.2] restore the list order and the title-row buttons (L15), keeping S9.3-S9.6; tests, captures, docs — worker — commit: pending

## Log

- L1 (user, verbatim): "pero dejalo mas estelizado, como esta la seccion de los plugins, es inentendible, muy apretado todo."
- L2 (user, verbatim): "hay leyendas que pueden ir en un popover."
- L3 (user): rounds 01-03 rejected ("son malas las 3 alternativas": "Siguen muy cargadas", "El estilo visual"); 04-05 misread ("pero te lo pedi para el plugin, en la barra izquierda. Todos los cambios que pedi fueron para el sidebar de la izquierda, cuando te referiste al inspecto pense que hablabas de configuraciones del propio plugin.").
- L4 (user, verbatim): "tienen que estar la posibilidad de habilitar y deshabilitar el plugin, como asi tambien eliminarlo." / "podrias distinguir aquellas que son acciones del plugin de aquellos que son bindings"
- L5 (user, verbatim): "la version 6 es mejor" — design/plugin-section/06-sidebar-groups.html chosen; 01-05 and 07 are alternatives.
- L6 (evidence): audit and before captures in target/plugin-section/before/ via the opt-in test src/tests/plugin_section_capture_tests.rs (STREAMDECK_PLUGIN_SECTION_QA_DIR).
- L7 (evidence, worker mxsfnlvs-8-jjlp): artboard 06 implemented in GTK. RED 19 failed on the old item, then GREEN; GTK filters 115 passed, plugin_sdk/plugin_remove_tests/plugin_preset_apply 54 passed. Built-in category rows pixel-identical before/after. Decisions: plugin action rows drop the controls subtitle (dimming shows fit); system icons view-grid / document-new / help-about; toggling the switch rebuilds the item (focus lost, as with the old check box). After captures in target/plugin-section/after/ compared with the artboard by the parent.
- L8 (evidence): full checks at d256c78: fmt, clippy clean; headless 1710 passed (sim_multi_probes skipped, pre-existing flaky); GTK Xvfb 581 passed, 2 ignored. Not pushed.
- L9 (user, verbatim, after the merge of #41/#42): "donde esta la opcion de los plugin?" / "donde esta la opcion de eliminar los plugin?" and, to a question about moving the section, "no entiendo que quieres hacer, ya te dije que es lo que quiero de la seccion donde estan los plugins". Evidence: the user ran the new build (target/debug, 9e00455) with 4 valid plugins (discord, intellij, mergbw on; tiktok-studio-web off); the Plugins group sits under OBS, below the fold until the library is scrolled; enable/remove are icon controls inside an opened item.
- L10 (user, verbatim): "corrije todo lo que tengas que corregir del diseño para que quede limpio e entendible." Branch fix/plugin-section-clarity. Real-plugin captures requested from worker mxshv6yf-9-zumo (target/plugin-section/real/).
- L11 (evidence, worker mxshv6yf-9-zumo, real plugins, target/plugin-section/real/, real-info.txt): nothing missing, clipped or broken; the defect is placement. As the 1120x884 window opens the "Plugins" heading is at y826-841 (last visible thing), Discord's header is cut in half and the other three are below the window; Basic opens by default and pushes them down. Expanding a plugin without scrolling moves the list only 23 px, so its switch/ⓘ/trash land at y877-880, under the viewport edge (870): the user only sees the chevron flip. Add plugin is an unlabelled "+" beside "Action library". TikTok Studio (off, 2 presets) shows no Bindings group. Names ellipsize at a fixed 126 px ("MeRGBW Hexag…"). Capture mode: STREAMDECK_PLUGIN_SECTION_REAL_ROOT (copy of a plugins folder, executables stubbed).
- L12 (evidence, worker mxsibtqw-b-gls7): S9 points 1-5 implemented, point 6 already held (the 126 px was the row's remainder; now pinned by a test). RED: 14 new/changed tests failed on the old code; GREEN after. GTK filters 149 passed; plugin_sdk/plugin_remove_tests/plugin_preset_apply 54 passed; fmt, clippy clean. One full GTK run by the worker: 588 passed, 1 failed (`two_device_tests::two_hundred_plug_cycles_…` timed out under load; passes alone and with its neighbours). Real-plugin captures target/plugin-section/real-after/ checked by the parent: as the window opens "Plugins" with "Add plugin…" and the four real plugins are visible; Discord opened without scrolling shows switch, ⓘ and "Remove…".
- L13 (user, verbatim): "cuando termines apaga el pc" / "antes de apagar el pc, debes verificar que todo funcione." Delivery without the user: this fix -> PR and merge once the full suites are green; binding icons -> PR left open.
- L14 (evidence): full checks at 61aceb9: fmt, clippy clean; headless 1718 passed (sim_multi_probes skipped, pre-existing flaky); GTK Xvfb 589 passed, 0 failed, 2 ignored (the two_device test passed).
- L15 (user, verbatim, after PR #43): "esta mal, dije que el orden tenia que mantenerse, no te dije que muevas los plugins arriba." Moving the Plugins group first (and the buttons into its heading row) was the parent's own decision, not a request: it is undone. Kept from PR #43: opening an item scrolls it into view (S9.3), the "Remove…" text button (S9.4), dimmed bindings for a disabled plugin (S9.5), the name-width test (S9.6). Branch fix/plugin-order-restore from main 7211687.
