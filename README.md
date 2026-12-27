# mou

mou makes any mouse behave the way you want on macOS: scrolling, pointer, and buttons, separately for each
device, app, and display. It lives in the menu bar, needs macOS 27 on Apple Silicon, and
leaves the trackpad alone unless you say otherwise.

## Install

1. Download the DMG from the [latest release](https://github.com/minhtrii31/mou/releases/latest) and open it, or build the app yourself (see below); the result is `dist/mou.app`.
2. Move `mou.app` to the Applications folder. It also runs from any other place.
3. If another app changes your mouse, quit it. What both do adds up: reversed twice is not reversed.
4. Open mou. If macOS says that mou was not opened, see [below](#if-macos-does-not-open-mou). Then a window explains how to give the permission it needs, in System Settings > Privacy & Security >
   System & App Protection Override. Choose **Override System Protections**; with “Choose Apps”, mou would only
   work in the apps you pick.

### If macOS does not open mou

mou is not registered with Apple, so macOS stops a downloaded copy the first time and says it could not verify it.
If you trust where you got it from:

1. Click **Done** in that message, not “Move to Trash”.
2. Open **System Settings > Privacy & Security** and scroll down to **Security**.
3. Click **Open Anyway** next to mou, and confirm with your password or Touch ID. macOS offers this for about an
   hour after you tried to open mou.

This can happen with each disk image you install by hand. In-app updates use the same signing certificate
and normally open without another prompt.

### Updates

**Using 1.0.0?** Quit mou and install 1.1.0 or later once by hand. Replace the app in Finder and keep
your settings folder. The uninstaller removes that folder, so skip it when upgrading.

By default mou checks once a week and asks before installing. In **Settings > Updates**, choose daily, weekly or
monthly (30 days), or turn off automatic checks. **Check for Updates…** works either way. A failed
automatic check says nothing and tries again: after an hour while offline, otherwise within a day.

The notice shows your version, the new one and what changed. **Update** downloads and verifies the
app, waits for you to finish dragging, then replaces and reopens mou. **Later** checks again tomorrow.
**Skip This Version** hides this release from automatic checks. You can still check for it by hand.
Turn on **Automatically install updates** in the notice or in the settings to let scheduled checks install
new versions and tell you afterwards.

mou only uses the network for updates. It sends no settings, device information, installed version
or usage data. GitHub sees your IP address when serving a request. With automatic checks off, mou
only goes online when you ask. Keep the app in a writable folder on the same volume as your home
folder. It can be outside Applications. If macOS runs it from a temporary location, move it in Finder
and open it again.

## Use

Click the mouse in the menu bar and choose **Open mou**.

| Page | What you find there |
|---|---|
| Scrolling | Reverse, distance, speed, acceleration, smooth scrolling, what modifier keys do |
| Pointer | Speed, acceleration, focus under the pointer, scrolling by moving |
| Buttons | Mappings, back and forward in every app, swapping, auto scroll, debouncing |
| Rules | For which devices, apps, and displays settings apply; profiles |
| Devices | Connected devices, battery, type of wheel with suggested settings, settings inside of the mouse |
| Inspector | Live: which device sent an event, which rules applied, and what mou made of it |
| History | Every version of your settings, with a way back |

The switch at the bottom of the sidebar pauses mou. **Settings…** (Command-comma) has what concerns the app itself:
language, start at login, the shortcut for pausing, updates, files, import and export, and removing mou.

### What a button can do

Buttons > **Ideas** has ready-made mappings; one click adds one, another click removes it. For example:

| If you … | try |
|---|---|
| read and browse a lot | hold Forward and turn the wheel to go from tab to tab |
| write or work with tables | a long press on Back copies, one on Forward pastes |
| draw or edit photos and maps | hold the right button and turn the wheel to zoom smoothly; hold Forward for a slow, precise pointer |
| have many windows | hold the middle button and move: Spaces follow your hand, up opens Mission Control |
| have a sore hand | a long press on the middle button drags without holding, until the next click |
| have a mouse without a middle button | left and right together |

With **+** you build your own: press, double press, long press, swipes in four directions, several buttons together, or
a held button plus the wheel, each with modifier keys. An action can be a shortcut, a shell command, an app or file to
open, or one of more than 60 that are listed below.

**If something goes wrong,** press **Control-Option-Command-P**. It pauses everything at once: events pass
unchanged, held buttons are released, and the pointer gets its original speed. The same keys continue.

**Something different in one app?** Choose the app in the menu at the top right of the window, under *New
settings for*. Or, while that app is in front, click the mouse in the menu bar and choose **Settings for …** or **Turn Off in …**: give
the app its own settings, or turn mou off there, for example in a game or a remote desktop.

**English or Vietnamese:** mou speaks the language of macOS. Settings > General chooses one yourself.

**Coming from another mouse app?** Settings > Advanced > Import… reads JSON settings with a list called `schemes`, says what does not
fit, and never changes the original.

**Another mouse app is running?** mou notices and tells you, whatever its name. Use only one of them.

## The settings file

Everything in the window is stored in `~/Library/Application Support/mou/config.toml`. You can edit it; mou
notices at once. If it contains a mistake, mou keeps the last valid settings and names the line. To check a file
without using it:

```bash
/Applications/mou.app/Contents/MacOS/mou --check config.toml
```

Rules apply from top to bottom. All rules that match are combined, and a later one wins. An example:

```toml
version = 1

[general]
panic-shortcut = "ctrl+option+cmd+p"
keep-versions = 50

[[profile]]
name = "Game"
apps = ["com.example.Game"]
shortcut = "ctrl+option+1"

[[rule]]
name = "All mice"
when.device = { kind = "mouse" }
scroll.vertical = { reverse = true, distance = "3 lines", smooth = "ease-in-out" }
scroll.modifiers = { cmd = "zoom", shift = "switch-axis", option = "speed 3" }
pointer = { speed = 0.1, acceleration = 0.5 }

[[rule.buttons.map]]
trigger = "back"
click = "mission-control"
long = "show-desktop"
swipe-left = "space-left"
swipe-right = "space-right"

[[rule.buttons.map]]
trigger = "hold back > wheel-up"
action = "volume-up"

[[rule]]
name = "Game"
when = { profile = "Game", device = { kind = "mouse" } }
scroll.vertical = { smooth = "off" }
pointer.linear = true
```

### All settings

**`general`**

| Setting | Value |
|---|---|
| `language` | `"en"` or `"vi"`; leave it out to follow macOS |
| `panic-shortcut` | Keys that pause and continue mou |
| `keep-versions` | How many old versions of the settings are kept, 1 to 500 |
| `check-updates` | Check automatically, default `true` |
| `update-interval` | `"daily"`, `"weekly"` (default) or `"monthly"` |
| `install-updates` | Install automatically on scheduled checks, default `false` |
| `change-synthetic-events` | `true` also changes scrolling that other programs create |

**A rule** can also have `name`, `enabled = false` to rest, and `start-over = true` to ignore the rules above it.
With nothing else in it, such a rule turns mou off where it applies.

**`when`**: all conditions must hold; leave out what does not matter.

| Setting | Value |
|---|---|
| `profile` | Name of a profile |
| `device` | `kind` (`"mouse"`, `"trackpad"`), `vendor`, `product`, `name`, `serial`, `port` |
| `app` | List of bundle IDs (`"com.example.*"` for a group), paths, or process names |
| `display` | List of display names |

**`scroll`**: `vertical` and `horizontal` have the same settings.

| Setting | Value |
|---|---|
| `reverse` | `true`, `false` |
| `distance` | `"system"`, `"3 lines"`, `"40 px"` |
| `speed` | 0.01 to 20 |
| `acceleration` | 0 to 10 |
| `smooth` | `"off"`, `"ease-in-out"`, `"ease-in"`, `"ease-out"`, `"linear"`, `"quadratic"`, `"cubic"`, `"quartic"`, `"ease-out-cubic"`, `"ease-in-out-cubic"`, `"ease-out-quartic"`, `"ease-in-out-quartic"`, `"smooth"`, `"custom"`. While it is on, `feel` takes the place of `distance`, `speed`, and `acceleration` |
| `feel` | Your own numbers instead of those of the style: `response` 0 to 2; `speed`, `acceleration`, and `inertia` 0 to 8. |
| `scroll.elastic` | `false` stops smooth scrolling from bouncing at the end of a page |
| `scroll.modifiers` | `cmd`, `shift`, `option`, `ctrl`: `"default"`, `"ignore"`, `"switch-axis"`, `"speed 3"`, `"zoom"`, `"zoom-reversed"`, `"pinch"`, `"pinch-reversed"`, `"rotate"`, `"rotate-reversed"` |

**`pointer`**

| Setting | Value |
|---|---|
| `speed` | 0 to 1, or `"system"` |
| `acceleration` | 0 to 20, or `"system"` |
| `linear` | `true` switches acceleration off. `acceleration` is then the speed, and `speed` has no effect |
| `focus-follows-pointer`, `focus-delay-ms`, `focus-raise` | The window under the pointer gets the keyboard, after a delay, and comes to the front |
| `move-to-scroll` | `"off"`, `"always"`, or a button such as `"middle"` |
| `slow-factor` | 0.05 to 1: what `slow-pointer` leaves of the speed |
| `move-to-scroll-speed`, `move-to-scroll-reverse` | A factor; `true` or `false` |

**`buttons`**

| Setting | Value |
|---|---|
| `map` | List of mappings, see below |
| `swap-left-right` | `true`, `false` |
| `back-forward` | `"off"`, `"both"`, `"back"`, `"forward"`: makes these buttons work in every app |
| `debounce-ms`, `debounce-mode`, `debounce-buttons` | For worn switches; `"fast"` or `"steady"`; a list of buttons |
| `long-press-ms`, `double-press-ms` | When a press counts as long, and how quickly the second press must follow |
| `swipe-distance`, `swipe-locks-pointer` | When a movement counts as a swipe |
| `auto-scroll` | `enabled`, `trigger`, `mode` (`"hold"`, `"toggle"`, `"both"`), `speed`, `reverse`, `spare-links` |

**`hardware`**: `dpi`, `high-resolution-wheel`, for mice that support it.

**Mappings.** A `trigger` is a button (`left`, `right`, `middle`, `back`, `forward`, `button6` to `button32`),
several pressed together (`left+right`), or the wheel (`wheel-up`, `wheel-down`, `wheel-left`, `wheel-right`),
with modifier keys (`cmd+back`) and held buttons (`hold back > wheel-up`) if you like.

To keep clicking and dragging available, mou reserves the left button on its own. It also rejects
holding just the left button and then pressing another button without a modifier. You can record
`left+right` together in either order, use `cmd+left`, or turn the wheel while holding left.
Wheel triggers follow the direction you turn the wheel, even with natural scrolling on.
If you removed all rules, saving a new mapping creates a rule for mice only.

- Buttons have `click`, `double`, `long`, `swipe-up`, `swipe-down`, `swipe-left`, `swipe-right`; or `press`,
  which acts at once and lasts until you let go, with `repeat = true` if you like.
- `drag = "spaces"` instead of the swipes: hold the button and move, and Spaces and Mission Control follow
  your hand.
- The wheel has `action`.

**Actions**

- `key cmd+shift+4`, `button middle`, `double-click`, `scroll down 3 lines`, `run open -a Safari`, `profile Game`,
  `open /Applications/Safari.app`
- `mission-control`, `space-left`, `space-right`, `app-expose`, `show-desktop`, `launchpad`,
  `maximize-window`, `minimize-window`, `full-screen`, `next-window`, `hide-app`, `look-up`
- `next-app`, `previous-app`: with a held button and the wheel, the app switcher stays open until you let go
- `zoom-in`, `zoom-out`, `smart-zoom`, `pinch-in`, `pinch-out`, `rotate-left`, `rotate-right`
- `go-back`, `go-forward`, `next-tab`, `previous-tab`, `new-tab`, `close-tab`, `reopen-tab`, `reload`,
  `page-top`, `page-end`
- `copy`, `paste`, `paste-plain`, `cut`, `undo`, `redo`, `select-all`, `find`, `save`, `emoji`
- `screenshot-area`, `screenshot-screen`, `screenshot-tools`, `spotlight`, `notification-center`,
  `lock-screen`
- `drag-lock`: holds the left button until the next click
- `slow-pointer`: as a “press” while the button is held, as a “click” on and off
- `volume-up`, `volume-down`, `mute`, `play-pause`, `next-track`, `previous-track`
- `brightness-up`, `brightness-down`, `keyboard-brightness-up`, `keyboard-brightness-down`
- `next-profile`, `pause-mou`, `nothing`, `default`

## Build

You need the Command Line Tools of Xcode. Everything else, including Rust, stays inside of the project folder.

```bash
./scripts/build.sh
```

The result is `dist/mou.app`. `--clean` builds everything again. `--ad-hoc` signs without a certificate; macOS then
forgets the permission with every build.

```bash
./scripts/package.sh
```

For the maintainer, this prepares `dist/releases/vX.Y.Z/` with `mou-X.Y.Z.dmg`, `mou-X.Y.Z.zip`
and `update.json`. Keep the version in `Cargo.toml` and the notes in `assets/release.json` in sync.
Attach all three files together to a stable GitHub Release tagged `vX.Y.Z` and mark it as latest.
The DMG includes bilingual opening instructions and licenses.

A local build has its own signing certificate. The official package script and updater require the
original mou certificate, so a separately signed build cannot publish or switch to an official build.
Keep the signing key private and backed up.

| Command (after `source scripts/env.sh`) | |
|---|---|
| `cargo test` | Tests |
| `cargo clippy -- -D warnings`, `cargo fmt --check` | Style and common mistakes |

With `MOU_HOME` set, mou stores its data there instead of in `~/Library`.

## Uninstall

Choose **Settings > Advanced > Uninstall mou…**, or run the script. Both do the same, and both work if the
app is already in the Trash.

```bash
./scripts/uninstall.sh
```

You see the full list first and can save your settings. Then mou quits, the original pointer speed and settings
inside of mice come back, and the login item, mou's permissions, its files, and the app are removed. At the end,
the uninstaller looks again and names everything that is still there; the script then ends with an error.
`--dry-run` only shows the list. It is safe to run it again.

- Other apps and their settings are never touched, and the project folder stays. You can delete it yourself.
- A `mou.app` in the Trash is deleted too. macOS does not let programs list the Trash, though, so a copy that
  Finder has renamed, such as “mou 10.20.30.app”, may stay until you empty the Trash. The uninstaller says so.
- Lines in the macOS system log and copies in Time Machine backups cannot be removed selectively.

## Remove by hand

1. Quit mou from its menu. That restores the original pointer speed and settings inside of the mouse.
   Connect a Logitech mouse first if you changed its DPI with mou.
2. If you switched on “Open at login”, remove mou in System Settings > General > Login Items &
   Extensions.
3. Remove the permissions of mou, and only of mou:

   ```bash
   tccutil reset All local.mou.app
   ```

4. Delete `mou.app` and the folder `~/Library/Application Support/mou`.
5. Delete these if they exist: `local.mou.app.plist` in `~/Library/Preferences`, `local.mou.app` in
   `~/Library/Caches` and `~/Library/HTTPStorages`, and `local.mou.app.savedState` in
   `~/Library/Saved Application State`.

## More

- [THIRD_PARTY.md](THIRD_PARTY.md): sources and licenses
