# Building mou

You need a Mac with Apple silicon, macOS 27, and the Command Line Tools of Xcode. Everything else, including Rust, stays inside
of the project folder.

```bash
./scripts/build.sh
```

The result is `dist/mou.app`. `--clean` builds everything again. `--ad-hoc` signs without a certificate; macOS then
forgets the permission with every build.

## Releases

```bash
./scripts/package.sh
```

For the maintainer, this prepares `dist/releases/vX.Y.Z/` with `mou-X.Y.Z.dmg`, `mou-X.Y.Z.zip`
and `update.json`. Keep the version in `Cargo.toml`, the notes in `assets/release.json`, `CHANGELOG.md`, and `docs/images/badge-release.svg` in sync; a test compares them.
Attach all three files together to a stable GitHub Release tagged `vX.Y.Z` and mark it as latest.
The DMG includes bilingual opening instructions and licenses.

A local build has its own signing certificate. The official package script and updater require the
original mou certificate, so a separately signed build cannot publish or switch to an official build.
Keep the signing key private and backed up.

## Checks

| Command (after `source scripts/env.sh`) | What it does |
|---|---|
| `cargo test` | Tests |
| `cargo clippy -- -D warnings`, `cargo fmt --check` | Style and common mistakes |

With `MOU_HOME` set, mou stores its data there instead of in `~/Library`.
