# ElegantClipboard

[中文](README.md) · [Download](https://github.com/Y-ASLant/ElegantClipboard/releases) · [Changelog](docs/CHANGELOG.md) · [Report an issue](https://github.com/Y-ASLant/ElegantClipboard/issues)

A native clipboard manager for Windows, macOS, and Linux. Search local history, organize entries into groups, mark favorites, and pin items.

## Quick start

Press `Alt+C` in the target app, type to search, select with `↑` / `↓`, and press `Enter` to paste. Opening history from the tray only copies. Change bindings in **Settings → Shortcuts**.

| Task | How |
| --- | --- |
| Filter by source | Click an app icon or name on a card, or use the filter button inside the search bar. Click `×` to clear. Reopening history resets the source filter. |
| Paste multiple entries | Merge the selection or start sequence paste. Press `Ctrl+Shift+G` to send the next entry in selection order. |
| Drag out | Drag a selected card. Text entries merge in list order; images and files stay separate. Hold `Ctrl` when starting the drag to export each text entry as a `.txt` file. |
| Process text | Right-click to change case, convert to camelCase, or slugify without editing the original. Enable translation to see results under the card. |
| Tasks | Write Markdown, add images, and set reminders. Drag a task out of the panel to create a desktop note. |
| Desktop notifications | All categories are on by default. Notifications appear at the top center. Turn off individual categories in **Settings → Notifications**. Copy and paste sounds are off by default. |

## Data and privacy

- Pause capture from the tray or filter content types and source apps in **Settings → Capture**. File entries store paths, not copies. History cannot recover a moved or deleted file.
- **Back up before upgrading.** Importing a 1.2.10 ZIP or restoring a newer backup under **Settings → Storage** replaces history and media in the current save location and restarts the app.
- WebDAV requires HTTPS by default. On a trusted LAN you can approve HTTP for a specific URL when saving. This can expose login credentials. Digest is preferred over Basic. Upload replaces the remote snapshot. Download merges it into local history.
- Sync uses a separate end-to-end encryption passphrase. Portable settings are opt-in and exclude passwords, API keys, and proxy credentials.
- **1.x is no longer maintained.** If you synced with a legacy or unencrypted preview client, stop those clients and rotate affected passwords and API keys. Import missing history, then delete legacy files in **Settings → Sync**. Clear old versions and trash on the server separately.
- Enable translation and record a selection shortcut in **Settings → Translation**. Select text in another app, then press and release the shortcut. Online translation sends this text to your chosen provider.
- Windows, macOS and X11 read the selection directly first. For apps that only support copying, ElegantClipboard tries a temporary copy and restores the original clipboard. It skips the copy if it cannot back up the clipboard safely. Confirm the preview before sending Linux selections or temporary copies on macOS.

## Platform differences

| Platform | Installation and requirements |
| --- | --- |
| Windows x64 | Run the `-setup.exe` installer or extract the entire ZIP. Drag plain text to the desktop to create a `.txt` file. |
| macOS | Open the DMG and drag the app into Applications. Automatic paste and selection translation require Accessibility permission. |
| Linux X11 | DEB, RPM, and tar.gz packages. Requires a Vulkan driver. Selection translation uses XRes to verify ownership. Temporary copy (`Ctrl+Insert`) and automatic paste require XTEST. |
| Linux Wayland | Capture requires data-control. Selection translation also requires primary selection support and approval through the GlobalShortcuts portal. Use the shortcut assigned by your desktop. Drag-out is file-only. Simulated copy, automatic paste, a global panel shortcut, source app detection and precise positioning are unavailable. |

Windows packages are also available through WinGet or Scoop:

```powershell
winget install --id Y-ASLant.ElegantClipboard -e
```

```powershell
scoop bucket add elegantclipboard https://github.com/Y-ASLant/ElegantClipboard
scoop install elegantclipboard
```

[Build and verification](docs/README.md#构建与验证) · [MIT license](LICENSE)
