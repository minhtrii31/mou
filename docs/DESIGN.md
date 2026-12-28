# How mou works

mou sits between the mouse and the apps. macOS hands it each click and each turn of the wheel, mou applies your settings, and the app
gets the result. The first rule is: **never leave anybody without a working mouse.** If something goes wrong, events pass unchanged.

## The parts

| Crate | What it does |
|---|---|
| `mou-core` | Settings, rules, scrolling, and buttons, without anything from macOS |
| `mou-sys` | Everything that talks to macOS |
| `mou-store` | Files: settings and their history, original values, and the log |
| `mou-uninstall` | Removes mou |
| `mou` | The app: windows, menu bar, and updates |

## What it keeps to

- **Every press gets its release,** also when a rule changes or a mouse is unplugged in between.
- **Events do not wait.** Files, devices, and other apps are handled somewhere else.
- **Rules are read from top to bottom.** All that match the device, the app, the display, and the profile count, and later ones win.
- **The trackpad stays as it is,** unless a rule is about it.
- **Original values are saved before the first change,** and they come back when mou pauses, quits, or is removed.
- **Only documented ways to talk to a mouse.** mou does not guess commands.
- **The network is for updates only.** An update has to be newer and signed with mou's own certificate. See [Updates](UPDATES.md).

## Left out on purpose

Taps on the trackpad, beta versions, machine-translated languages, and triple presses.
