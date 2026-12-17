# Release 1.3.0

Ship everything since v1.2.0 (plugin default images, merged touch sections, plugin presets, Studio editor, tray Quit icon) as v1.3.0 with binaries, following the v1.2.0 process.
Studio work lands on `main` through a PR first; the release commit, tag and AUR checksum pin go on `main`.

## Specs

- S1 (L1): "podemos generar la nueva version con los binarios y subirlo al repo, recuerda actualizar la documentacion, pagina web y el changelog."
- S2 (derived, v1.2.0 process): version bump in Cargo.toml/Cargo.lock, docs/index.html softwareVersion, packaging/aur (PKGBUILD + .SRCINFO for sdeck-plus and sdeck-plus-git, README); CHANGELOG `[1.3.0] - <date>` section; annotated tag v1.3.0; GitHub release marked Latest with 4 assets: `sdeck-plus-1.3.0-1-x86_64.pkg.tar.zst`, `sdeck-plus-1.3.0-x86_64-linux.tar.gz`, each with `.sha256`; then pin the tarball checksum in the AUR files.
- S3 (derived): docs (DESIGN.md, docs/docs.html, docs/index.html, README, sitemap lastmod, screenshots) describe the Studio layout, plugin default images, merged touch sections and plugin presets.

## Tasks

- T1 [S3] Studio T2 docs + website + screenshots on feat/studio-editor — worker — commit: 1c90224 (docs), fb5d18f/0b2c2b9 (code)
- T2 [S1] PR feat/studio-editor -> main and merge — parent — commit: PR #39 merge 32fc5aa
- T3 [S2] release commit, build tarball + pacman package, tag, GitHub release, AUR checksum pin — parent — commit: 5bb5156 (release, tag v1.3.0), pin commit after it

## Log

- L1 (user, verbatim): "podemos generar la nueva version con los binarios y subirlo al repo, recuerda actualizar la documentacion, pagina web y el changelog."
- L2 (evidence): v1.2.0 = 65c7eee chore(release) (Cargo.toml/lock, CHANGELOG, docs/index.html, packaging/aur/*) + ad87f34 chore(aur) checksum pin; release assets as in S2. Studio work committed on feat/studio-editor: 0b2c2b9 (tray Quit icon), fb5d18f (Studio layout + panel fixes).
- L3 (evidence): full suites on feat/studio-editor before merge: fmt, clippy clean; headless 1663 passed (sim_multi_probes skipped); GTK Xvfb 562 passed. PR #39 merged (32fc5aa). Release commit 5bb5156, annotated tag v1.3.0 pushed. Tarball built from `git archive v1.3.0` with `cargo build --release --locked` (sha256 d7f542c7...); tag archive sha256 18b4f732... pinned; makepkg -f built sdeck-plus-1.3.0-1-x86_64.pkg.tar.zst (check(): 677 lib tests passed). GitHub release v1.3.0 is Latest with the 4 assets.
