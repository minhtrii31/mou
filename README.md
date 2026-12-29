<div align="center">
  <img src="assets/icon.svg" width="112" alt="">
  <h1>mou</h1>
  <p><strong>Make any mouse feel right on your Mac.</strong></p>
  <p>
    <a href="https://github.com/minhtrii31/mou/releases/latest"><img src="docs/images/badge-release.svg" alt="Latest release"></a>
    <a href="https://github.com/minhtrii31/mou/actions/workflows/ci.yml"><img src="https://github.com/minhtrii31/mou/actions/workflows/ci.yml/badge.svg?branch=main" alt="Checks"></a>
    <img src="docs/images/badge-macos.svg" alt="macOS 27+">
    <a href="LICENSE"><img src="docs/images/badge-license.svg" alt="MIT license"></a>
  </p>
  <p><strong>English</strong> · <a href="README.vi.md">Tiếng Việt</a></p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/scrolling-dark.png">
    <img src="docs/images/scrolling-light.png" alt="The Scrolling page of mou with the path of one notch of the wheel" width="760">
  </picture>
</div>

<br>

mou gives you control over scrolling, the pointer, and the buttons of any mouse, separately for each device, app, and
display. It lives in the menu bar, and your trackpad stays as it is unless you say otherwise.

**[Download the latest version](https://github.com/minhtrii31/mou/releases/latest)** for macOS 27 or later on Apple silicon. Free and open source.

## What it does

- **Smooth scrolling** that follows your hand, stops at once when you turn back, and keeps time with your display.
- **Scrolling your way:** reverse the mouse but not the trackpad, and set distance, speed, and acceleration for each direction.
- **Buttons that do more:** clicks, double and long presses, swipes, chords, and a held button with the wheel, for more
  than 60 actions, your own shortcuts, and shell commands.
- **Back and Forward everywhere,** also in Safari and Finder.
- **A pointer you can trust:** speed and acceleration for each mouse, and a slow mode for precise work.
- **Rules** for one device, app, or display, and profiles you switch from the menu or with a shortcut.
- **Nothing gets lost:** every version of your settings is kept, and one click brings it back.

<table>
  <tr>
    <td width="50%"><picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/buttons-dark.png">
    <img src="docs/images/buttons-light.png" alt="The Buttons page: what each button does, and the list of mappings">
  </picture></td>
    <td width="50%"><picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/pointer-dark.png">
    <img src="docs/images/pointer-light.png" alt="The Pointer page with the trail of the pointer">
  </picture></td>
  </tr>
  <tr>
    <td align="center">See and change what every button does</td>
    <td align="center">Try the pointer while you set it</td>
  </tr>
</table>

## Install

1. Download the disk image from the [latest release](https://github.com/minhtrii31/mou/releases/latest) and drag mou to Applications.
2. Open mou. macOS stops it the first time, because mou is not notarized by Apple. Click **Done**, not “Move to Trash”.
3. Open **System Settings > Privacy & Security**, scroll down to **Security**, and click **Open Anyway** next to mou.
   macOS offers this for about an hour.
4. mou opens and shows how to give it the one permission it needs, to read and change mouse events.

Quit other apps that change your mouse first. What two of them do adds up: reversed twice is not reversed.

mou then [updates itself](docs/UPDATES.md). It asks first, unless you let it install new versions on its own.

## First things to try

Open **Buttons > Ideas** for ready-made mappings. One click adds one, another click removes it.

| If you … | try |
|---|---|
| browse a lot | holding Forward and turning the wheel to go from tab to tab |
| write or work with tables | a long press on Back to copy and one on Forward to paste |
| edit photos or maps | holding the right button and turning the wheel to zoom smoothly |
| have many windows | holding the middle button and moving: Spaces follow your hand |
| have a sore hand | a long press on the middle button to drag without holding |

**Something different in one app?** Bring it to the front, click mou in the menu bar, and choose **Settings for …** or **Turn Off in …**.

**Something went wrong?** Press **Control-Option-Command-P**. It pauses everything at once and gives you your normal mouse back.
The same keys continue.

## Private and light

- **No tracking.** mou goes online only to look for updates on GitHub, and you can switch that off. It sends nothing about you.
- **No keyboard access.** mou does not watch what you type, and its log never contains keys, commands, or window titles.
- **Fast.** In a check on one Mac, 99 % of events took less than 0.11 ms, and mou used about 15 MB without a window.
- **Clean.** Your original pointer values are saved before the first change and come back when mou quits. The built-in uninstaller
  [removes everything](docs/UNINSTALL.md) mou has written.

## Good to know

- mou speaks English and Vietnamese.
- You can hide the icon in the menu bar in **Settings > General**. Open mou again to see its window.
- Everything is stored in one readable file, which you can [edit yourself](docs/CONFIGURATION.md).
- Settings stored inside of a mouse (DPI, high-resolution wheel) and Bluetooth battery levels are built in, but have not been tried
  with real hardware yet.
- Intel Macs and versions before macOS 27 are not supported.

## Documentation

| | |
|---|---|
| [Settings file](docs/CONFIGURATION.md) | Every setting and action, with an example |
| [Updates](docs/UPDATES.md) | How mou finds and installs new versions |
| [Removing mou](docs/UNINSTALL.md) | The uninstaller, and every file by name |
| [Building](docs/BUILDING.md) | From source to a signed app |
| [Design](docs/DESIGN.md) | How mou works, in short |
| [Changelog](CHANGELOG.md) | What changed in each version |

## Contributing

Bug reports and ideas are welcome in [Issues](https://github.com/minhtrii31/mou/issues). **Settings > Updates > Report a Problem…** fills in
the form for you and shows you the text first. Please read [CONTRIBUTING.md](CONTRIBUTING.md) before you
send code, and [SECURITY.md](SECURITY.md) if you found a security problem.

mou is written in Rust with native AppKit. To build it, you need the Command Line Tools of Xcode; the script gets the rest:

```bash
git clone https://github.com/minhtrii31/mou.git
cd mou
./scripts/build.sh
```

## License

[MIT](LICENSE). [THIRD_PARTY.md](THIRD_PARTY.md) lists the libraries mou uses.
