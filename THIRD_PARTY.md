# Third-party work

## Own work

mou was designed and written for this project. It contains no code, comments, icons, interface texts, or test files of other
apps. Ideas and facts about macOS also came from reading open-source projects. The importer reads a JSON format that other mouse software uses; only the names of its settings appear in
`crates/mou-core/src/import.rs`.

Some things that mou uses are not documented by Apple: private functions, the fields of trackpad gestures, and the event
record that gives a window the keyboard. They are facts about macOS, described in Rust by hand and checked on a real Mac.
They are looked up at run time, and mou works without them.

The HID++ driver follows the protocol that Logitech has published.

## Libraries

Exact versions are pinned in `Cargo.lock`. Their full license texts are in the app (`Contents/Resources/Licenses.txt`),
made by `scripts/licenses.py`, together with the license of mou itself ([LICENSE](LICENSE)).

| Library | License |
|---|---|
| objc2, objc2-encode, objc2-foundation, block2 | MIT |
| dispatch2, the other objc2 framework crates | Zlib, Apache-2.0, or MIT |
| serde, serde_json, toml, toml_edit and their parts, indexmap, hashbrown, equivalent, itoa, bitflags, libc | MIT or Apache-2.0 |
| winnow, zmij | MIT |
| memchr | Unlicense or MIT |
| Only for building: syn, quote, proc-macro2, unicode-ident | MIT or Apache-2.0 (unicode-ident also Unicode-3.0) |

The symbols in the menu and the settings window are SF Symbols, which macOS provides. The app icon
(`assets/icon.svg`) was drawn for mou.
