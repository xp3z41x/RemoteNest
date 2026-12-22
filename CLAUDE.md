# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

RemoteNest is a Windows-only Remote Desktop connection manager in Rust (egui). It saves connections and opens them in `mstsc.exe`. User-facing behaviour is described in `README.md`; keep it in step with the app.

## Commands

```powershell
cargo test                                            # all tests
cargo test wheel_scrolls_smoothly                     # one test, by name substring
cargo test raster::                                   # one module
cargo clippy --all-targets -- -D warnings
cargo fmt
cargo build --release                                 # target\release\remotenest.exe; about a minute (LTO)
& "C:\Program Files\Inno Setup 7\ISCC.exe" installer\RemoteNest.iss  # target\installer\RemoteNest-Setup.exe, from the release build
```

The version lives only in `Cargo.toml`; the installer reads it from the built `.exe`. Never change `AppId` in the installer script, or updates install as a separate app. Keep the installer's file name: the README links to it in the latest release.

A running copy locks its `.exe`, so close it before rebuilding the same profile. To run without touching the real data, point the app at another folder (this also gives it its own single-instance lock):

```powershell
$env:REMOTENEST_DATA_DIR = "$env:TEMP\rn-test"; cargo run
```

The data folder isolates only the JSON files. Saved passwords, the Windows startup entry and the warning settings are still the real ones of the signed-in user.

## Project rules

- Core functionality only; keep additions small and avoid new abstractions.
- No code comments. The code has none.
- Docs and UI text describe the app as it is now, with no history or comparisons. UI text is short and plain.
- No UI text in the code: every text is a key in `locales/*.yml`, in all seven languages.
- The app looks the same on every PC: colours, fonts, window frame and glass are drawn in-app and ignore the Windows theme, accent colour and transparency setting. Only display scaling is followed.
- Crisp look: no blurred shadows or glows. Border widths come from `glass::hairline`, which is a whole number of physical pixels at any scale.
- Never present a Direct3D swapchain (so no eframe and no `wgpu::Surface`). Overlays such as NVIDIA's label any process that does as a game.

## Architecture

**Frame path.** `shell.rs` is the winit event loop, using `egui-winit` for input. Each frame calls `App::advance` then `App::show`, tessellates, and gives the result to `Canvas` (`canvas.rs`), which draws off-screen and passes the pixels to `window_frame::show_pixels` (GDI). `Canvas` has two back ends that must produce the same picture; a test in `canvas.rs` compares them:

- `raster.rs`, the default: a multi-threaded CPU rasterizer that hashes the triangles in each 32-row band and redraws only bands that changed. This mode must load no graphics DLLs, which is why `build.rs` delay-loads `dxgi.dll`.
- `Gpu`: `egui-wgpu` on DX12 with readback. If no device is available, or it is lost, the shell carries on with the CPU.

Changing the canvas drops every texture, so anything that holds a `TextureHandle` must be reset in `App::start_canvas`.

`App::advance` also runs while the window is minimized, when no egui pass runs. Background work (connections opened at start, replies from dialogs) belongs there, not in `show`.

**Glass.** `glass::Scenery` draws the background once per size and palette into two images, clear and frosted. A "glass" panel is an ordinary egui rectangle textured with the frosted image, plus a tint and a border. It shows the background, not the widgets beneath it. `theme::Look` holds every colour and material, interpolated by a 0–1 darkness value so themes crossfade. The app always styles egui's `Theme::Dark` slot, in both themes.

**App and side effects.** `App<D: Desktop>` holds all state. UI code returns an `Action`, which `App::perform` applies after drawing. `app.rs` has the main screen and connection operations; `app/system.rs` has startup, import/export and settings. Everything that touches Windows goes through the `Desktop` trait (`desktop.rs`); UI tests in `app/tests.rs` drive the real UI with `egui_kittest` and a fake `Desktop`. Slow operations return an `mpsc::Receiver` kept in `App::waiting`.

Native file dialogs run on their own thread (`dialogs.rs`). Opened from inside a frame they would freeze the window, because winit's handler is borrowed, and timed work stops while one runs on the window's thread.

Dialogs animate through `motion::dialog`, which must be called every frame, also when closed. Shortcuts stay blocked until the fade-out ends (`App::is_covered`).

**Languages.** `rust-i18n` builds `locales/*.yml` into the `.exe`; `t!("key", name = value)` reads the current language. Use whole sentences with `%{name}` gaps, and `language::plural` for keys with `one` and `other`. Tests check that all files have the same keys and gaps and that no key is unused. `Settings.language` is empty until the user picks one; until then `Language::of_windows` decides. The current language is global to the process, so tests must not change it: the fake `Desktop` only records the choice. Label columns are measured (`widgets::widest`), and long dialogs scroll.

**Connecting.** `launch.rs` writes a temporary `.rdp` file, puts the password in Credential Manager as `TERMSRV/<host>` for the session, starts `mstsc`, and removes both when it exits or the app closes; `Launcher::system` cleans up what an interrupted run left behind, unless another copy is running (`remotenest.lock` in the temp folder). A credential that was already there is backed up under `RemoteNest/original/` and restored. Connections to one host share that credential, so automatic launches to the same host are spaced apart. Saved passwords live only in Credential Manager (`RemoteNest/<connection id>`), never in the JSON files or exports.

**Windows warnings.** `warnings.rs` and `app/system.rs` change registry values that belong to Windows. Each previous value is saved to `Settings.changes` before the change and restored only if the current value is still the one RemoteNest wrote. The machine-wide value needs elevation (`reg.exe` with `runas`); the switch counts as on only while that value is really set.

## Testing notes

- Some tests use the real Credential Manager and `HKCU`, under unique `RemoteNestTest` names that they clean up. Keep new ones the same way.
- In `app/tests.rs`, use the `Fixture` helpers (`click`, `fill`, `press`): they let dialog animations settle, and clicks sent earlier miss.
- egui panics in debug builds if a `TexturesDelta` is dropped with unapplied changes; call `clear()` on it.
- When checking the running app, drive it with UI Automation or window messages, not synthetic mouse or keyboard input: the PC is in use.
- To check for game detection, run the app focused for about 10 seconds and look for `game[1]` or `Sent Hotkey Message` with its process id in `C:\ProgramData\NVIDIA Corporation\ShadowPlay\CaptureCore.log`.
