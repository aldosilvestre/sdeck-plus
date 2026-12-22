# Release 2.1.0

Ship everything since v2.0.0 as v2.1.0 with binaries, following the v2.0.0 process (odd/tasks/release-2.0.0.md).
The work lands on `main` through one PR from `feat/obs-elgato-parity`; the release commit, tag and AUR checksum pin go on `main`.

## Specs

- S1 (L1): "ok, mergemos esta correccion y generemos la version"
- S2 (derived, v2.0.0 process): version 2.1.0 in Cargo.toml/Cargo.lock, docs/index.html softwareVersion, packaging/aur (PKGBUILD + .SRCINFO for sdeck-plus and sdeck-plus-git, README); annotated tag v2.1.0; GitHub release marked Latest with 4 assets (`sdeck-plus-2.1.0-1-x86_64.pkg.tar.zst`, `sdeck-plus-2.1.0-x86_64-linux.tar.gz`, each with `.sha256`); then the tarball checksum pinned in the AUR files.
- S3 (derived, L1): CHANGELOG `[2.1.0] - <date>` holds the entries now under `[Unreleased]` and opens with a short summary of what the version adds.
- S4 (derived, user's earlier instruction "si te encargo una tarea y no la haces, es por que es un problema tuyo"): the installed app the user runs is updated with `./install.sh` and restarted on the released build.

## Tasks

- T1 [S1] diagnose the GTK failures, full verification of feat/obs-elgato-parity, one PR, merge — parent — commit: bbbec7f
- T2 [S2 S3] release commit, tarball + pacman package, tag, GitHub release, AUR checksum pin — parent — commit: 1952c2c (release) + 3973007 (AUR pin)
- T3 [S4] install with `./install.sh`, restart the app, confirm the running build — parent — commit: n/a

## Log

- L1 (user, verbatim): "ok, mergemos esta correccion y generemos la version"
- L2 (user, decisions chosen from options): version "2.1.0"; "Un solo PR con todo"; GTK failures "Diagnosticar y arreglar antes".
- L3 (evidence): the touchscreen fix is commit 45991f2. The full GTK suite at 45991f2 under plain `xvfb-run -a` gave 659 passed, 10 failed. The failing assertions show windows 480 px tall (e.g. left (935, 480), right (1150, 884), "run under a screen of at least 1920x1080"), consistent with xvfb-run's default 640x480 screen. The documented GTK commands (AGENTS.md, src/tests/AGENTS.md, docs/docs.html) now pass `-s "-screen 0 1920x1080x24"`. The re-run at 1920x1080 is still pending.
- L4 (evidence): the re-run at 1920x1080 (`xvfb-run -a -s "-screen 0 1920x1080x24"`) passes all 10 tests that failed at the default 640x480 screen; the cause was the screen size of xvfb-run, with no code change.
- L5 (evidence): full checks on `feat/obs-elgato-parity`: `cargo fmt --all -- --check` and `cargo clippy --offline --all-targets --all-features -- -D warnings` clean; headless suite 1945 passed, 0 failed; GTK suite on the 1920x1080 off-screen display 669 passed, 0 failed, 2 ignored; release build `--locked` OK.
- L6 (evidence): origin/main's README edits (#48, #49) were merged into the branch (8146fdf); `tests/plugin_sdk.rs` then ran 29 passed. PR #50 was merged as bbbec7f and the branch was deleted. T1 is done at bbbec7f.
- L7 (evidence): T2 release commit prepared, not committed: version 2.1.0 in `Cargo.toml` and the `sdeck-plus` entry of `Cargo.lock`, `docs/index.html` softwareVersion, `packaging/aur` (PKGBUILD and .SRCINFO of both packages, README), and CHANGELOG `## [2.1.0] - 2026-12-22` with the former `[Unreleased]` entries unchanged under a short summary and an empty `## [Unreleased]` above it. As in 2d3e3d1 (v2.0.0), `docs/sitemap.xml` is not touched (neither 2d3e3d1 nor 5bb5156 changed it) and the stable PKGBUILD/.SRCINFO keep their previous `sha256sums` until the tarball checksum pin that follows the tag (as d19ccb5 did for 2.0.0); no checksum was invented.
- L8 (evidence): T2 is done at 1952c2c (release commit) + 3973007 (AUR checksum pin); T3 is done, it changes no tracked file (commit n/a). Tag v2.1.0 (annotated) is on 1952c2c. Tarball sha256 10898d6a…; tag archive sha256 38e3cc5f8fb7144bf25de3665322709b72aa1b57d1542ba9e29902be37eb9fa6, pinned in `packaging/aur/sdeck-plus` (PKGBUILD and .SRCINFO) by 3973007. `makepkg` `check()` ran 769 lib tests, all passed. GitHub release v2.1.0 is marked Latest with the 4 assets and their digests match. The site `softwareVersion` is 2.1.0. `./install.sh` was run from the tag's tree and the app restarted: the process runs the new `~/.local/bin/sdeck-plus` with the Stream Deck + open, no error window appeared, and the data directory is identical before and after. Not checked: the OBS features against a real OBS.
