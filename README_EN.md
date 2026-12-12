# ElegantClipboard

[中文](README.md) · [Download](https://github.com/Y-ASLant/ElegantClipboard/releases) · [Changelog](docs/CHANGELOG.md) · [Report an issue](https://github.com/Y-ASLant/ElegantClipboard/issues)

A native clipboard manager for Windows, macOS, and Linux. History stays on your device unless you enable WebDAV sync.

## Quick start

- Press `Alt+C` in the target app, type to search, then use `↑` / `↓` and `Enter` to paste. Opening history from the tray lets you copy but not paste back.
- Select several entries to paste them together or in selection order. During sequence paste, press `Ctrl+Shift+G` for the next entry.
- Change key bindings or assign quick-paste slots in **Settings → Shortcuts**.

## Features

- **Clipboard history:** Search text, links, rich text, images, and file paths. Organize entries with groups, favorites, pins, and notes. Hover to preview.
- **Capture filters:** Choose content types or filter by source app. Search running apps and add several rules at once.
- **Translation and tasks:** Translate selected text, write Markdown tasks, and set reminders. Drag a task out of the panel to create a desktop note.
- **Backups and migration:** Open **Settings → Storage** to find your data folder, export a backup, or import a legacy ZIP from version 1.2.10.

File entries store paths, not copies. History cannot recover a file you move or delete. Editing an HTML entry saves it as plain text.

## Platform differences

| Platform | Notes |
| --- | --- |
| Windows | Installer or portable ZIP. Drag a text card to the desktop to create a `.txt` file. |
| macOS | Automatic paste requires Accessibility permission. |
| Linux X11 | Requires a graphical session and Vulkan driver. Automatic paste uses XTEST. |
| Linux Wayland | Capture requires compositor support for data-control. Global shortcuts, automatic paste, source app detection, and precise positioning are unavailable. |

## Run from source

Use Rust 1.100+ with MSVC on Windows or Xcode Command Line Tools on macOS. See the [Ubuntu build configuration](.github/workflows/gpui.yml) for Linux dependencies.

```sh
cargo run -p ElegantClipboard --locked
```

[Engineering docs](docs/README.md) · [Build and verification](docs/WINDOWS_MVP.md#验证命令) · [MIT license](LICENSE)
