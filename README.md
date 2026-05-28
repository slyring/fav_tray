FavTray — Windows system tray helper

This small Rust project provides a Windows system-tray scaffold to store and quickly run favorite applications.

Features
- Tray-mode scaffold (use `--tray`) — shows a tray icon and menu (basic)
- Tray UI: `Manage` (opens a resizable DOS-styled window to Add/Remove favorites), `Install` (self-install to user profile and autorun), `Uninstall` (remove install and autorun), and `Exit`.
- Store list of application shortcuts in the user environment (HKCU\\Environment value `FAV_TRAY_APPS` as JSON)
- CLI helpers to add/remove/list/run shortcuts
- Autorun install/uninstall (HKCU Run key)

Quick start

1. Build:

```powershell
cd fav_tray
cargo build --release
```

2. Run in tray mode:

```powershell
cargo run -- --tray
```

3. CLI examples:

```powershell
# add a shortcut
cargo run -- add "C:\\Program Files\\MyApp\\myapp.exe"

# list
cargo run -- list

# remove by index
cargo run -- remove 0

# self-install (copy exe to %LOCALAPPDATA% and create Start Menu shortcut + uninstall entry)
cargo run -- install

# self-uninstall (remove installed files and uninstall entry)
cargo run -- uninstall

# create and trust a local code-signing cert and sign the EXE
cargo run -- selfsign

# run a saved shortcut by index
cargo run -- run 0
```

Notes and improvements
- The tray menu uses `tray-item` crate; depending on platform you might need to provide an icon. Place a `icon.ico` at `assets/icon.ico` next to the built executable (or in the project `assets` folder when running via `cargo run`) and the app will use it.
- Environment changes are written to HKCU\\Environment; new processes will see the updated value. The app broadcasts `WM_SETTINGCHANGE` after updates so newly started processes will pick up the changed environment immediately (best-effort).

Icon embedding (recommended)
- Place a Windows `.ico` at `assets/icon.ico`. The project contains a build script `build.rs` which uses `winres` to embed that icon into the compiled executable on Windows. When embedded, the tray will use the exe's icon resource automatically.

Build note
- `build.rs` runs automatically during `cargo build`. If you add or change `assets/icon.ico`, rebuild the project to embed the updated icon.

If you want, I can:
- update the README examples to reference a renamed repository directory (if you rename the folder),
- add a small contributor/developer guide for testing the installer/uninstaller,
- or update the SelfSign instructions to include `signtool` path hints.
