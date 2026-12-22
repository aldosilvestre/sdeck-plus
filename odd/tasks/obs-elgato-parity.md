# OBS actions at parity with Elgato's OBS Studio plugin

Large feature on branch feat/obs-elgato-parity (from main). Extends the app's built-in OBS integration (src/obs) with the actions of Elgato's official OBS Studio plugin that sdeck-plus lacks, in the editor, the client, icons and docs.

## Specs
S1. "puedes ver este plugin de el gato y implementar uno igual para sdeck-plus?" — human choice: "Extender el OBS integrado de la app". Elgato's list (verbatim from the marketplace page): "Record: Start or stop recording", "Record Pause: Pause an active recording", "Stream: Start or stop streaming", "Replay Buffer: Start or stop the replay buffer", "Save Replay: Save a replay of the active buffer", "Scene Collection: Switch to a scene collection", "Scene: Switch to a scene", "Source: Show or hide a source", "Mute: Mute or unmute source audio", "Media: Control playback for a media source", "Studio Mode: Turn Studio Mode on or off", "Preview Scene: Push your preview scene live when in Studio Mode", "Filter: Show or hide a source filter", "Screenshot: Take a screenshot of the output scene", "Transition: Switch the active scene transition", "Chapter Marker: Insert a chapter marker during an active recording".
S2. Already built in (unchanged): Record, Record Pause, Stream, Scene, Source, Mute. New built-in actions: Toggle/Start/Stop replay buffer, Save replay, Switch scene collection, Media control (play/pause, restart, stop, next, previous on a media input), Toggle studio mode, Set preview scene, Transition preview to program, Toggle source filter, Screenshot (OBS's own screenshot of the output, saved where OBS saves screenshots), Set scene transition, Add chapter marker.
S3. "Featuring real-time status displays. That means your key appearance changes with each press!" — human choice: "Sí, incluir estado en vivo". Stateful action keys must reflect actual OBS state, including changes made from OBS.

S4. "Medidor en vivo y estado de mute": display audio signal intensity and mute state of an OBS audio source, not the fader position. Separate bindings for Desktop Audio, Music and Microphone show independent levels simultaneously.

S5. "pero yo quiero ver el nivel de volumen de la fuente de OBS." "recuerda que los bindings deben mostrarse como lo que son, que solo muestran informacion. Por que te pedi implementacion de bindings para los plugins y me entragaste cualquier cosa". Present plugin information bindings as selectable live information independent of actions. Include the OBS audio meter as an information source with per-binding input name, not a no-op action.

S6. "Los plugins para el sdeck-plus tambien deberian tener la posibilidad de ver valores en vivo que ellos definan." Found: a plugin value is tied to an action `display` and is queried only when its page is shown and after that plugin's action finishes, so it is not live. Parent decision (protocol v1 stays one process per request): a declared value may state how often the app re-queries it while it is visible, and may carry its own settings so it does not need an action; older manifests keep working unchanged.

## Tasks
- T1 | S2 | ObsAction variants, validation, summaries, client requests (obs-websocket v5), protocol tests | route: parent inline | commit:
- T2 | S2 | Editor choices (OBS category), media command dropdown, parse/populate, binding icons, editor tests | route: parent inline | commit:
- T3 | S2 | README, docs/docs.html, docs/index.html, CHANGELOG | route: parent inline | commit:
- T4 | S1-S2 | fmt, clippy, full headless test suite | route: parent | commit: n/a

- T5 | S3 | Live state on bound keys; verified against simulated OBS changes, including external changes | route: scoped implementation | commit: pending

- T6 | S4 | Read-only OBS signal meter and mute feedback for a bound source, with simulated OBS and rendering checks | route: parent after worker unavailable | commit: 906f904

- T7 | S5 | First-class plugin value and OBS meter information bindings, per-binding settings, read-only selection and display | route: worker | commit: cdb149c
- T8 | S6 | Plugin-defined live values: per-value refresh interval and own settings in the manifest, periodic queries for visible controls only, Information selector lists values directly, validator, template, SDK docs and skill | route: worker after the T7 verifier ends | commit: 1fc2305

## Log
L1. User request (2026-12-19), verbatim: "puedes ver este plugin de el gato y implementar uno igual para sdeck-plus? https://marketplace.elgato.com/product/obs-studio-35615969-830f-45c9-ba0a-1a295bba7fec"
L2. Human choice among external plugin / extend built-in / plugin for missing only: "Extender el OBS integrado de la app".

L3. "Sí, incluir estado en vivo". GTK sidebar minimum fails on both base and candidate (935x480 vs 1024x640); independent verifier unavailable (429), no verdict.

L4. Local slice boundary: T1 + icon mapping 47e36a8; T2–T3 df401e0. No push. T5 not implemented. Explorer unavailable (HTTP 429).

L5. User correction: "no me refiero a elegir una fuente de audio del OBS, sino a ver el estado de una fuente de audio." Choice: "Medidor en vivo y estado de mute". A meter follows signal intensity with the fader fixed, distinguishing mute, silence and unavailable; this supersedes a readout of the configured fader.

L6. User example: "por ejemplo si estoy teniendo el volumne del escritorio que me muestre el volumen ese, al igual que podria tener en otro lado el volumne de la musica o del microfono deberia mostrarme el nivel."

L7. T6: implemented one meter subscription for visible named OBS audio keys, external mute events, explicit unavailable/silent/muted views. Targeted device-picture routing test passed (three independent keys); no real hardware or OBS exercised. Independent verification unavailable: HTTP 429.

L8. Meter slice 906f904: cargo fmt, clippy with warnings denied, headless suite, simulated external mute and three device-picture routing checks passed. Real OBS/hardware not exercised. Risk: item 4 (meter worker and GTK updates); independent verifier unavailable (HTTP 429).

L9. User: "pero yo quiero ver el nivel de volumen de la fuente de OBS."

L10. User correction: "recuerda que los bindings deben mostrarse como lo que son, que solo muestran informacion. Por que te pedi implementacion de bindings para los plugins y me entragaste cualquier cosa". No ordinary OBS Choice or no-op plugin action.

L11. T7 committed as cdb149c after the parent's own run: fmt OK, clippy -D warnings OK, headless suite 1812 passed, 0 failed, 2 ignored. Two failures of the first run were fixed first (Neo window entry rule restored in production code; meter test expectation gained the touch section). Independent verifier mxumobcg-e-p04j running (Risk items 3 and 4).
L12. User (2026-12-19), verbatim: "Los plugins para el sdeck-plus tambien deberian tener la posibilidad de ver valores en vivo que ellos definan."
L13. Independent verifier mxumobcg-e-p04j on cdb149c vs d19ccb5: S4 met, S5 met, item 3 met (a layers.conf written by the base commit loads identically on plus and neo), item 4 no blocker. Advisories: the meter is the post-fader peak (what the OBS mixer shows); a panicking meter thread would leave the last reading; unknown-kind info rows in hand-edited files are now kept; no automated test for the meter thread lifecycle (needs GTK). Unverified: real OBS, hardware, live GTK timer, editor UI.
L14. T8 committed as 1fc2305 after the parent's own run: fmt OK, headless suite 1873 passed, 0 failed, 2 ignored; plugin_validate on the template prints the clock value with "refresh: every 5 s while shown". Independent verifier mxupi67n-g-hclq: S6 met, no blockers; a cdb149c build keeps a plugin_value row byte-identical and loses no binding. Unverified: its own old-vs-new wire-format differential (scratch disk quota), the live GTK timer, real plugins, devices and OBS. Follow-ups: plugin_validate --query cannot run a standalone value; the 500 ms timer still ticks with no device connected while a value declares a refresh; add a wire-format regression test; the installed skill copy under ~/.agents/skills is older than docs/SKILL.md. Under Xvfb 16 GTK tests of the bin suite fail on this branch and on its base alike. Slice boundary: the branch holds 8 commits and about 7300 authored lines; split it when publishing.
L15. User (2026-12-19, verbatim): "tendremos que agregar al OBS que se pueda mostrar el nivel del volumen del dispositivo fuente que elija." / "pero antes de verificar te fijaste que ya tengas la funcionalidad? por que yo no la veo." / "ya te dije que no es el signal meter, te dije que debes mostrar el nivel del volumen de la fuente." S4/S5 are superseded for the OBS part: the information shows the chosen OBS source's volume level (mixer fader, GetInputVolume + InputVolumeChanged, with mute), drawn like the system volume information, and the source is chosen from a list of OBS audio sources, not typed. T7 fix of the idle-editor fingerprint committed as bb07dd3 (5 other GTK failures were its cascade; OBS category is now a long category in the scroll test).
L16. User (verbatim): "pero te dije que tambien el signal meter debe estar. Por favor antes de hacer algo revisa tus memorias." L15 rewritten: KEEP the signal meter (S4) and ADD "OBS source volume" (fader level via GetInputVolume + InputVolumeChanged, mute via GetInputMute + InputMuteStateChanged, drawn like the system volume information). Both information types choose the OBS audio source from a dropdown of OBS's audio inputs instead of a typed name.
L17. User (verbatim): "y luego tambien deberias agregar las funcionalidades del dial para los plugins y el OBS, por ejemplo, podria usar un dial para subir o bajar el volumen de una fuente del OBS." Next after the source-volume work (same files): dial turn/press actions for OBS (first: turn = raise/lower an OBS source's volume in steps, press = mute toggle, source from the same dropdown) and dial support for plugin actions where missing.
