# The settings file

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

## All settings

**`general`**

| Setting | Value |
|---|---|
| `language` | `"en"` or `"vi"`; leave it out to follow macOS |
| `panic-shortcut` | Keys that pause and continue mou |
| `menu-bar-icon` | `false` hides the icon in the menu bar. Open mou again to get to its window |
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
