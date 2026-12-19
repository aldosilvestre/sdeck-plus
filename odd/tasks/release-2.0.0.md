# Release 2.0.0

Ship everything since v1.3.0 as v2.0.0 with binaries, following the v1.3.0 process (odd/tasks/release-1.3.0.md).
The work lands on `main` through one PR from `feat/icons-plugins-sidebar`; the release commit, tag and AUR checksum pin go on `main`.

## Specs

- S1 (L1): "Cuando se verifique todo generemos la version 2 de la app, y agrega los cambios en el changelog, tambien haciendo referencia al nuevo estilo de la app y los nuevos soportes de plugins."
- S2 (derived, v1.3.0 process): version 2.0.0 in Cargo.toml/Cargo.lock, docs/index.html softwareVersion, packaging/aur (PKGBUILD + .SRCINFO for sdeck-plus and sdeck-plus-git, README); annotated tag v2.0.0; GitHub release marked Latest with 4 assets (`sdeck-plus-2.0.0-1-x86_64.pkg.tar.zst`, `sdeck-plus-2.0.0-x86_64-linux.tar.gz`, each with `.sha256`); then the tarball checksum pinned in the AUR files.
- S3 (L1, changelog): CHANGELOG `[2.0.0] - <date>` holds the changes since 1.3.0 and opens with a short summary that names the app's new look (realistic binding icons without rectangles on keys, touch strip and dials; calmer plugin items; wider window with a scrollbar gutter) and the new plugin support (remove a plugin from the app; each plugin item with its switch, Details and trash; Bindings group for presets).
- S4 (derived, user's earlier instruction "si te encargo una tarea y no la haces, es por que es un problema tuyo"): the installed app the user runs is updated (`./install.sh`) and restarted on the released build.

## Tasks

- T1 [S1] full verification of feat/icons-plugins-sidebar, one PR, merge — parent — commit: pending
- T2 [S2 S3] release commit, tarball + pacman package, tag, GitHub release, AUR checksum pin — parent — commit: pending
- T3 [S4] install and restart the app; confirm the running build — parent — commit: n/a

## Log

- L1 (user, verbatim): "bien, mejor. Cuando se verifique todo generemos la version 2 de la app, y agrega los cambios en el changelog, tambien haciendo referencia al nuevo estilo de la app y los nuevos soportes de plugins."
- L2 (evidence): [Unreleased] at 48ba521 holds: Added "Remove a plugin from the app"; Changed "Plugin items in the Action library", "Binding icons are realistic objects, with no rectangle behind them", "Live information draws the same objects", "A little wider window and library"; Fixed "The Action library's scrollbar no longer covers its controls". Version strings at 1.3.0 in Cargo.toml, docs/index.html:61, packaging/aur/*.
- L3 (user, verbatim): "ok, luego limpia todas las ramas que ya estan mergeadas tanto en local como en el remoto" / "pero tienes que mergear todo, solo deberia quedar la rama main". design/editor-prototypes merged into the release branch; backup/plugin-presets-full differs from PR #38's tree only by an older odd doc and is deleted without a merge.
- L4 (evidence): full checks at 48ba521: fmt, clippy clean; headless 1780 passed; GTK Xvfb 607 passed; release build --locked OK.
