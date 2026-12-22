# Release 2.1.0

Ship everything since v2.0.0 as v2.1.0 with binaries, following the v2.0.0 process (odd/tasks/release-2.0.0.md).
The work lands on `main` through one PR from `feat/obs-elgato-parity`; the release commit, tag and AUR checksum pin go on `main`.

## Specs

- S1 (L1): "ok, mergemos esta correccion y generemos la version"
- S2 (derived, v2.0.0 process): version 2.1.0 in Cargo.toml/Cargo.lock, docs/index.html softwareVersion, packaging/aur (PKGBUILD + .SRCINFO for sdeck-plus and sdeck-plus-git, README); annotated tag v2.1.0; GitHub release marked Latest with 4 assets (`sdeck-plus-2.1.0-1-x86_64.pkg.tar.zst`, `sdeck-plus-2.1.0-x86_64-linux.tar.gz`, each with `.sha256`); then the tarball checksum pinned in the AUR files.
- S3 (derived, L1): CHANGELOG `[2.1.0] - <date>` holds the entries now under `[Unreleased]` and opens with a short summary of what the version adds.
- S4 (derived, user's earlier instruction "si te encargo una tarea y no la haces, es por que es un problema tuyo"): the installed app the user runs is updated with `./install.sh` and restarted on the released build.

## Tasks

- T1 [S1] diagnose the GTK failures, full verification of feat/obs-elgato-parity, one PR, merge — parent — commit: pending
- T2 [S2 S3] release commit, tarball + pacman package, tag, GitHub release, AUR checksum pin — parent — commit: pending
- T3 [S4] install with `./install.sh`, restart the app, confirm the running build — parent — commit: pending

## Log

- L1 (user, verbatim): "ok, mergemos esta correccion y generemos la version"
- L2 (user, decisions chosen from options): version "2.1.0"; "Un solo PR con todo"; GTK failures "Diagnosticar y arreglar antes".
- L3 (evidence): the touchscreen fix is commit 45991f2. The full GTK suite at 45991f2 under plain `xvfb-run -a` gave 659 passed, 10 failed. The failing assertions show windows 480 px tall (e.g. left (935, 480), right (1150, 884), "run under a screen of at least 1920x1080"), consistent with xvfb-run's default 640x480 screen. The documented GTK commands (AGENTS.md, src/tests/AGENTS.md, docs/docs.html) now pass `-s "-screen 0 1920x1080x24"`. The re-run at 1920x1080 is still pending.
