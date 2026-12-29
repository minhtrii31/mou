# Changelog

What changed for people who use mou. The versions follow [Semantic Versioning](https://semver.org).

## [1.5.0] - 2026-12-29

### Added

- *Report a Problem…* in Settings > Updates opens the form on GitHub with the versions, your mouse, and the last lines of the log
  filled in. You see the text first, and nothing is sent until you send the form.

### Changed

- mou needs much less of the processor while the pointer moves, also with several mice that share the same rules.
- The pointer settings are applied again after another user of the Mac was active.

### Fixed

- Tabs of the settings no longer open with an empty strip at the top.

## [1.4.2] - 2026-12-28

### Changed

- Pages of the main window open faster after the first time, and sliders need less work while they are dragged.
- mou starts with less memory in the background, has less to do while a single mouse moves, and the app is smaller.
- Mouse events and smooth scrolling get their turn in time, also while other apps keep the Mac busy.

## [1.4.1] - 2026-12-28

### Fixed

- The panel of the menu bar stays open after a click. It could close again at once.
- The settings open in front, no longer behind the main window or another app.

## [1.4.0] - 2026-12-28

### Changed

- What the icon in the menu bar opens is a panel of Liquid Glass now, as those for Wi-Fi and sound. Profiles unfold in it.

## [1.3.0] - 2026-12-28

### Added

- The icon in the menu bar can be hidden, in Settings > General. Open mou again to see its window.

### Changed

- The notice about a new version is compact: the icon next to the title, and all buttons in one row.
- The documentation is easier to find your way in, and the README is also there in Vietnamese.

## [1.2.0] - 2026-12-28

### Added

- A new look with native windows, a new icon, and a menu with a switch.
- Previews that show how the wheel and the pointer really move.
- A settings window of its own for what concerns the app.

### Changed

- Inspector and History are easier to read.
- The first start shows one window at a time.
- Windows open faster and give most of their memory back when they are closed.

### Fixed

- Settings for mice no longer affect the trackpad next to them.
- Smooth scrolling is more even: changing direction, slow notches, high-resolution wheels, and Shift for scrolling sideways.
- Rules for a display work at once, and typed text stays with its rule.
- A lost release of a button no longer blocks recording.

## [1.1.0] - 2026-12-27

### Added

- mou checks for new versions and installs them in place, with your permission or on its own.

### Fixed

- Buttons of a mouse are recognized when two receivers are connected.
- Saving a mapping works again after the last rule was removed.

People with 1.0.0 have to install this version by hand once.

## 1.0.0 - 2026-12-27

First release: scrolling, pointer, and buttons for each device, app, and display.

[1.5.0]: https://github.com/minhtrii31/mou/compare/v1.4.2...v1.5.0
[1.4.2]: https://github.com/minhtrii31/mou/compare/v1.4.1...v1.4.2
[1.4.1]: https://github.com/minhtrii31/mou/compare/v1.4.0...v1.4.1
[1.4.0]: https://github.com/minhtrii31/mou/compare/v1.3.0...v1.4.0
[1.3.0]: https://github.com/minhtrii31/mou/compare/v1.2.0...v1.3.0
[1.2.0]: https://github.com/minhtrii31/mou/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/minhtrii31/mou/releases/tag/v1.1.0
