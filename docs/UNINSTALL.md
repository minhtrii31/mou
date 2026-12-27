# Removing mou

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

## By hand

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

## What mou leaves on a Mac

The uninstaller (`scripts/uninstall.sh`, or Settings > Advanced > Uninstall mou…) covers every entry below.

Building keeps to the project folder.

### Created by mou itself

| Where | Why | How to remove |
|---|---|---|
| `~/Library/Application Support/mou/` | Config, history, original pointer and hardware values, state, log. Only in normal use; with `MOU_HOME`, everything goes there instead. | Delete the folder after quitting mou, not before: it holds the original values. |
| `~/Library/Application Support/mou/state.json` | Also stores the last check, next retry and skipped version. | Removed with the data folder. |
| `~/Library/Application Support/mou/update/` | Temporary `mou.zip`, staged or previous `mou.app`, `pending.json`, `ready` and their temporary writes. | mou removes these after a successful start, cancellation or recovery. The uninstaller removes this exact subtree with the data folder. |
| Login item | Only if you switch on “Open at login”. macOS stores it, not a file of mou. | Switch it off in mou, or remove it in System Settings > General > Login Items & Extensions. |
| Pointer properties of connected mice | Speed and acceleration, while mou is on. | Quit mou. macOS also forgets them when the mouse is unplugged or the Mac restarts. |
| Settings inside of a Logitech mouse | Only if you set DPI or the wheel mode on the Devices page. | “Leave the device as it was” on that page, or quit mou while the mouse is connected. |

### Created by macOS for `local.mou.app`

| Where | Why | How to remove |
|---|---|---|
| Permission entries (Accessibility, called “System & App Protection Override” in macOS 27.3) | You allowed mou to change mouse events. | `tccutil reset All local.mou.app` |
| Permission entries for Bluetooth or for controlling other apps | Only if you use the battery level of a Bluetooth mouse, or a shell command that controls an app. | The same command |
| `/var/folders/…/C/local.mou.app/` (the exact folder is `$(getconf DARWIN_USER_CACHE_DIR)local.mou.app`) | Cache of the graphics system for drawing windows. | Delete the folder; macOS also empties it by itself. |
| Launch Services entry | macOS remembers every app it has seen, here `dist/mou.app`. | Goes away by itself after the app is deleted. |
| `~/Library/Preferences/local.mou.app.plist` | macOS writes this empty file when mou quits. | Delete the file. |
| `~/Library/Caches/local.mou.app/`, `~/Library/Saved Application State/local.mou.app.savedState/`, `~/Library/HTTPStorages/local.mou.app/` | macOS may create them for any app. mou switches window restoration off. | Delete these exact paths if they exist. |
| `~/Library/Logs/DiagnosticReports/mou-*.ips` | Only after a crash. | Open the file, check that it names `local.mou.app`, and delete it. |

### What cannot be removed selectively

- Lines in the unified log of macOS (Console) that mention mou. They expire on their own.
- Copies in Time Machine backups.

### Inside of the project folder

`.tools/` (Rust, the signing certificate in its own keychain), `.build/` (compiled files, test data), and
`dist/` (local app and release packages). Deleting the project folder removes them. The search list for keychains is the same as before.
