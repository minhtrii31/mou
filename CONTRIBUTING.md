# Contributing to mou

Thank you for taking the time. Reports and ideas are as useful as code, in English or Vietnamese. Please be kind to each other.

## Reporting a bug

Open an [issue](https://github.com/minhtrii31/mou/issues/new/choose) and say what you did, what you expected, and what happened. The version of
mou, the version of macOS, and the name of your mouse help a lot. The log is in
`~/Library/Application Support/mou/mou.log`. It never contains keys, commands, or window titles.

Found a security problem? Please don't open an issue. [SECURITY.md](SECURITY.md) says what to do.

## Suggesting something

Describe what you want to do with your mouse and what is in the way, not only the setting you have in mind. mou stays small on
purpose. [The design document](docs/DESIGN.md) lists what was left out.

## Sending code

For anything larger than a fix, open an issue first, so that no work is wasted.

1. Build mou as described in [docs/BUILDING.md](docs/BUILDING.md). Everything stays inside of the project folder.
2. Make the change, with a test if it can be tested.
3. Run what the automatic checks run, too:

   ```bash
   source scripts/env.sh
   cargo fmt --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```

4. Open a pull request, and say what you tried by hand and with which mouse.

### Rules that keep the mouse working

- On any error, events pass unchanged, and every press gets its release.
- The event callback does not read files, wait for locks, or talk to other processes.
- `unsafe` and calls to macOS stay in the crate `mou-sys`, each with a `// SAFETY:` comment.
- Original values are written to disk before they are changed.
- mou goes online for updates only, and sends nothing about the user.
- Every text exists in English and Vietnamese. If you don't speak one of them, say so in the pull request.
- Only send work that is your own.

Your contribution is published under the [MIT license](LICENSE).
