# ElegantClipboard development guide

ElegantClipboard is a Rust-only GPUI application for Windows, macOS, and Linux. Do not add Tauri, React, TypeScript, Node.js, WebView, or frontend build dependencies.

## Workspace

- `crates/clipboard-core`: platform-neutral data and business logic (SQLite, query, retention, backup, preferences)
- `crates/clipboard-platform`: the shared `Service` plus per-OS integration
- `crates/clipboard-gpui` (package `ElegantClipboard`): GPUI application and interface
- `docs`: design decisions and verification evidence; `docs/README.md` maps modules to responsibilities
- `scripts`: packaging, smoke, measurement, and the source-size check

Dependency direction is `clipboard-gpui -> clipboard-platform -> clipboard-core`; `clipboard-gpui` also uses `clipboard-core` directly. Core must not depend on GPUI or any OS API. The tray lives in `clipboard-gpui`; the platform crate supplies the OS integration behind it.

Version and distribution steps are in [the release guide](docs/README.md#发布).

## Runtime shape

`clipboard-platform/src/service/` holds the one `Service`, command protocol, queue, and worker shared by all three platforms. `Command::Copy { id, mode, purpose }` and `Command::Merge { ids, purpose }` are the copy protocol; `CopyPurpose` distinguishes a plain copy from a numbered paste-back, and there are no paired `*ForPaste` commands. `Service.initial_preferences` carries the core `PreferenceSnapshot` loaded at startup.

Platform integration is compiled per target, not selected at runtime: `windows/` for Win32 clipboard fidelity, hotkeys, OLE drag, and DWM; `macos/` for Carbon hotkeys, AppKit drag, Accessibility paste, and LaunchAgent; `linux/` for X11/XRes/XTEST/XDND and XDG autostart. Wayland needs the compositor's data-control protocol and does not silently fall back to XWayland capture.

`clipboard-gpui/src/main.rs` dispatches to `windows/` or `unix/`; window code splits further into `macos/` and `linux/`, with shared popup geometry in `popup_geometry.rs`. `ui/`, `state.rs`, `visual.rs`, and `window_effect.rs` are shared across platforms and must not call Win32 directly. `design_system.rs` holds theme tokens; `PasteCoordinator` owns paste targets, requests, and the sequence queue so entry points update it through transitions instead of writing its fields.

## UI components

The UI uses GPUI Kit. For every UI component provided in the [official GPUI Kit component catalog](https://gpui-kit.com/zh-CN/component), use the official component rather than implementing or introducing a replacement. Use GPUI primitives for layout and application-specific content that the catalog does not provide; do not add another component library. Check the catalog before adding or replacing UI controls.

Use the component that matches the interaction, not just its appearance. Do not mount transient operation feedback inside any clipboard window: send it with `show_desktop_notice` so the OS shows a desktop toast (Windows bottom-right). Do not call `WindowExt::push_notification`. Reserve inline `Alert` for contextual conditions that remain actionable. Successful automatic background queries should update their displayed data silently; do not overwrite unrelated errors with success banners.

## Code quality and test policy

- Prefer direct, responsibility-focused code and the existing dependency boundaries. Do not add abstractions, forwarding layers, compatibility aliases, or configuration without a current consumer.
- Rust files have no fixed physical line-count limit. Split modules by cohesive responsibility and keep protocol, state, rendering, and system calls separate. `scripts/check-source-size.ps1` (run by `just check` and CI) reports the Rust source inventory but does not block builds. Never use numbered fragments, `include!` indirection, test-only relocation, or widened visibility to game a size check. One module = one reason to change. Full wording: `docs/README.md` §模块边界与维护约束.
- Add a permanent regression test only for a plausible consumer-visible bug or uncertain contract: behavior, boundaries, state transitions, precedence, invalid input, persistence, concurrency, or safety invariants.
- Do not add tests that merely repeat source text, labels, static URLs/constants, incidental defaults, widget wiring, forwarding, or mock outputs. Bare “does not throw”, non-empty, and duplicate same-path assertions are not sufficient.
- Remove existing implementation/wording-pinning tests instead of updating expected strings after a refactor. In mixed tests, retain meaningful behavior checks; do not delete persistence, rollback, compatibility, or isolation coverage merely to reduce test count.
- Use temporary smoke scripts for straightforward wiring and visual checks; delete the scripts after verification. UI changes require running the actual native surface and observing its behavior, not only passing unit tests.
- Delete dead code, unused imports, and obsolete test-only helpers only with reference evidence. Update affected documentation; avoid unrelated cleanup and do not suppress compiler or Clippy warnings.

## Commands

Recipes live in [`.justfile`](.justfile):

```powershell
just check    # source-size, rustfmt, cargo check, clippy -D warnings
just test     # cargo test --workspace --locked
just build    # cargo build -p ElegantClipboard --release --locked
just run      # cargo run -p ElegantClipboard --locked
just format
```

Run one test by name:

```powershell
cargo test -p clipboard-core --lib file_copy_cleanup --locked
cargo test -p clipboard-platform --locked hotkey_change_is_acknowledged -- --test-threads=8
```

Build packages on the matching OS. See [build and verification](docs/README.md#构建与验证) for platform prerequisites, packaging, and isolated smoke tests.

Tests must use isolated temporary data and must not write to the user's real clipboard unless the test explicitly documents and contains that scope.
