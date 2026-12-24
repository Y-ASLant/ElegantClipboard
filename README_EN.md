# ElegantClipboard

[中文](README.md) · [Download](https://github.com/Y-ASLant/ElegantClipboard/releases) · [Changelog](docs/CHANGELOG.md) · [Report an issue](https://github.com/Y-ASLant/ElegantClipboard/issues)

A native clipboard manager for Windows, macOS, and Linux. Search local history, organize entries into groups, mark favorites, and pin items.

This guide describes the 2.0 stable release. Download the 2.0.0 packages from the release page; WinGet and Scoop manifests are updated separately on their stable channels.

**Source builds (unreleased):** You can record punctuation shortcuts such as `` Alt+` `` or enter `Alt+Backquote`. Choose a single column or a two- or three-column masonry layout in **Settings → List**. Right-click a narrow card for actions that don't fit. Google and Microsoft web translation support manual source language selection without an API key. See [unreleased changes](docs/CHANGELOG.md#未发布).

## Quick start

Press `Alt+C` in the target app, type to search, select with `↑` / `↓`, and press `Enter` to paste. Opening history from the tray only copies. Change bindings in **Settings → Shortcuts**.

| Task | How |
| --- | --- |
| Filter by source | Click an app icon or name on a card, or use the filter button inside the search bar. Click `×` to clear. Reopening history resets the source filter. |
| View details (source builds) | Use the button on the right of the search bar, right-click an entry, or press `Space` in the history list. Browse with `↑` / `↓` or lock a preview to keep it open when history hides. `Ctrl+C` (`⌘C` on macOS) copies selected text; the title bar copies the entire item. `Esc` closes details. |
| Paste multiple entries | Merge the selection or start sequence paste. Press `Ctrl+Shift+G` to send the next entry in selection order. |
| Drag out | Plain-text selections merge in list order. Mixed selections export separately. Hold `Ctrl` when starting the drag to export files only, with a separate `.txt` for each plain-text entry. |
| Process text | Right-click to change case, convert to camelCase, or slugify without editing the original. Enable translation to see results under the card. |
| Tasks | Write Markdown, add images, and set reminders. Drag a task out of the panel to create a desktop note. |
| Desktop notifications | Adjust categories, styles, and sounds in **Settings → Notifications**. All categories are on by default. Copy and paste sounds are off. |

## Data and privacy

- Pause capture from the tray or filter content types and source apps in **Settings → Capture**. File entries store paths, not copies. History cannot recover a moved or deleted file.
- **Back up before upgrading.** Importing a 1.2.10 ZIP or restoring a newer backup under **Settings → Storage** replaces history and media in the current save location and restarts the app.
- [WebDAV sync](docs/README.md#webdav-安全) requires HTTPS by default and uses a separate encryption passphrase. Upload replaces the remote snapshot. Download merges it into local history. Settings sync is opt-in and excludes login passwords, translation API keys, and proxy credentials.
- **1.x is no longer maintained.** If you synced with a legacy or unencrypted preview client, stop those clients, rotate affected passwords and API keys, and clean server plaintext data following the [migration steps](docs/README.md#旧版同步迁移).
- Enable translation and record a selection shortcut in **Settings → Translation**. Select text in another app, then press and release the shortcut. Online translation sends this text to your chosen provider.
- Windows, macOS and X11 read the selection directly first. For apps that only support copying, ElegantClipboard tries a temporary copy and restores the original clipboard. It skips the copy if it cannot back up the clipboard safely. Confirm the preview before sending Linux selections or temporary copies on macOS.

## Platform differences

| Platform | Installation and requirements |
| --- | --- |
| Windows x64 | Run the `-setup.exe` installer or extract the entire ZIP. Drag plain text to the desktop to create a `.txt` file. |
| macOS | Open the DMG and drag the app into Applications. Automatic paste and selection translation require Accessibility permission. |
| Linux X11 | DEB, RPM, and tar.gz packages. Requires a Vulkan driver. Selection translation uses XRes to verify ownership. Temporary copy (`Ctrl+Insert`) and automatic paste require XTEST. |
| Linux Wayland | Capture requires data-control. Selection translation also requires primary selection support and approval through the GlobalShortcuts portal. Use the shortcut assigned by your desktop. Drag-out is file-only. Simulated copy, automatic paste, a global panel shortcut, source app detection and precise positioning are unavailable. |

[Build and verification](docs/README.md#构建与验证) · [MIT license](LICENSE)
