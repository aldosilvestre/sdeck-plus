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

## Tasks

- T1 [S1-S7] implement artboard 06 in GTK with tests, captures and docs — gentle-ai-worker — commit: d256c78 (mockups 70a70a2)

## Log

- L1 (user, verbatim): "pero dejalo mas estelizado, como esta la seccion de los plugins, es inentendible, muy apretado todo."
- L2 (user, verbatim): "hay leyendas que pueden ir en un popover."
- L3 (user): rounds 01-03 rejected ("son malas las 3 alternativas": "Siguen muy cargadas", "El estilo visual"); 04-05 misread ("pero te lo pedi para el plugin, en la barra izquierda. Todos los cambios que pedi fueron para el sidebar de la izquierda, cuando te referiste al inspecto pense que hablabas de configuraciones del propio plugin.").
- L4 (user, verbatim): "tienen que estar la posibilidad de habilitar y deshabilitar el plugin, como asi tambien eliminarlo." / "podrias distinguir aquellas que son acciones del plugin de aquellos que son bindings"
- L5 (user, verbatim): "la version 6 es mejor" — design/plugin-section/06-sidebar-groups.html chosen; 01-05 and 07 are alternatives.
- L6 (evidence): audit and before captures in target/plugin-section/before/ via the opt-in test src/tests/plugin_section_capture_tests.rs (STREAMDECK_PLUGIN_SECTION_QA_DIR).
- L7 (evidence, worker mxsfnlvs-8-jjlp): artboard 06 implemented in GTK. RED 19 failed on the old item, then GREEN; GTK filters 115 passed, plugin_sdk/plugin_remove_tests/plugin_preset_apply 54 passed. Built-in category rows pixel-identical before/after. Decisions: plugin action rows drop the controls subtitle (dimming shows fit); system icons view-grid / document-new / help-about; toggling the switch rebuilds the item (focus lost, as with the old check box). After captures in target/plugin-section/after/ compared with the artboard by the parent.
- L8 (evidence): full checks at d256c78: fmt, clippy clean; headless 1710 passed (sim_multi_probes skipped, pre-existing flaky); GTK Xvfb 581 passed, 2 ignored. Not pushed.
