<div align="center">

<img src="assets/icon.svg" width="112" alt="">

# RemoteNest

**All your remote computers in one place, a double-click away.**

A small, fast Remote Desktop connection manager for Windows.

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/details-dark.png">
  <img src="assets/screenshots/details-light.png" width="860" alt="RemoteNest with a list of saved computers on the left and the selected one on the right">
</picture>

</div>

## Why RemoteNest

- **Find any computer quickly.** Search by name, host or group, and reopen recent ones from Home.
- **Sign in without typing.** Passwords stay in Windows Credential Manager, never in RemoteNest's files.
- **Start the day connected.** Pick the connections that open by themselves when RemoteNest starts.
- **Set up each connection your way.** Choose the display, sound, clipboard, drives and printers, and add notes.
- **Bring what you have.** Import your `.rdp` files, or move your list to another PC with one export (passwords stay behind).
- **Light and dark.** Switch themes with one click.
- **In your language.** English, Deutsch, Español, Français, Italiano, Português (Brasil) and Português (Portugal).

Sessions open in Remote Desktop Connection, which is already part of Windows.

## Getting started

**[Download RemoteNest](https://github.com/xp3z41x/RemoteNest/releases/latest/download/RemoteNest-Setup.exe)** for 64-bit Windows 10 (version 2004) or later.

The installer lets you choose between just you, which needs no administrator rights, and everyone on the PC. It is not signed, so Windows may warn you the first time: choose **More info**, then **Run anyway**.

1. Press **+** and enter a name and the computer's address.
2. Add a username and password, or leave the password empty to be asked each time.
3. Double-click the connection to open it.

<div align="center">
<br>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/editor-dark.png">
  <img src="assets/screenshots/editor-light.png" width="760" alt="The form for editing a connection">
</picture>
</div>

## Shortcuts

| Key | Action |
| :-- | :-- |
| `Ctrl` + `N` | New connection |
| `Ctrl` + `F` | Search, then `Enter` to select the first match |
| `↑` `↓` | Move through the list |
| `Enter` | Connect |
| `Ctrl` + `E` | Edit |
| `Delete` | Delete |

Right-click a connection for more actions.

## Good to know

<details>
<summary><b>Changing the language</b></summary>
<br>

RemoteNest uses the Windows display language, or English if it is not available. Choose another one under **Language** in Settings (the gear button).

</details>

<details>
<summary><b>Opening connections at start</b></summary>
<br>

Edit a connection and turn on **Open when RemoteNest starts**. To have this happen when you sign in, also turn on **Start with Windows** in Settings (the gear button).

Connections open one after another, once the network is available or after 30 seconds.

</details>

<details>
<summary><b>Importing and exporting</b></summary>
<br>

**Export** on Home saves every connection to one file, without passwords. **Export** on a connection saves it as an `.rdp` file.

**Import** on Home reads both kinds and skips connections you already have. Imported connections never open by themselves until you turn that on.

Drives are shared only if the `.rdp` file shares all of them. Files that need a Remote Desktop gateway or open a single remote app are not supported.

</details>

<details>
<summary><b>Hiding Windows security warnings</b></summary>
<br>

Windows may show a warning before each connection. Clipboard, drives and printers are then shared only if you also tick them there.

**Hide Windows security warnings** in Settings turns off:

- the warning about `.rdp` files, for the whole PC (this needs administrator approval)
- the introduction Windows shows the first time an `.rdp` file is opened
- the question about shared devices, for each computer you connect to from RemoteNest
- the warning about servers whose identity cannot be verified, for connections opened from RemoteNest

**These warnings protect you from harmful `.rdp` files and fake servers. Hide them only if you trust the computers you connect to.**

Turning the switch off puts the previous Windows settings back. Do this before uninstalling RemoteNest or deleting `settings.json`, which keeps the previous values.

</details>

<details>
<summary><b>Where your data is kept</b></summary>
<br>

Connections and settings are in `%APPDATA%\RemoteNestApp`, in `connections.json` and `settings.json`. Set `REMOTENEST_DATA_DIR` to use another folder. If `settings.json` is damaged, RemoteNest renames it to `settings.json.bad` and starts with the default settings.

Passwords are in Windows Credential Manager under `RemoteNest/<connection id>`. While a session is open, its password is also available to Remote Desktop as `TERMSRV/<host>`. That entry is removed when the session ends or RemoteNest closes, or at the next start if Windows shut down first.

Connections to the same host share that entry, so let one finish signing in before you open another with a different account.

Uninstalling RemoteNest keeps your connections, settings and saved passwords.

</details>

<details>
<summary><b>Processor or graphics card</b></summary>
<br>

RemoteNest looks the same either way. The processor is the default: it uses less memory and works on any PC, virtual machine or remote session. **Drawing** in Settings switches between them immediately, and the processor takes over if the graphics card is missing or stops responding.

</details>

## Build it yourself

Install [Rust](https://rustup.rs) and the Visual Studio C++ build tools, then run this in the project folder:

```powershell
cargo build --release
```

The app is a single file: `target\release\remotenest.exe`.

## License

[MIT](LICENSE)
