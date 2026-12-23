<img src=".github/readme/banner.svg" width="100%" alt="NvidiaColorProfile: NVIDIA desktop color profiles with global hotkeys. Rust, Win32, NVAPI, Windows.">

Saves NVIDIA desktop color settings as profiles and switches between them with a hotkey, even while a game is in the foreground. It changes the same settings as **Adjust desktop color settings** in NVIDIA Control Panel, so the panel always shows the values in use.

<p align="center"><img src=".github/readme/app.png" width="760" alt="Main window: profile list on the left, brightness, contrast, gamma and digital vibrance sliders on the right."></p>

<img src=".github/readme/features.svg" width="100%" alt="Features: profiles, hotkeys, in sync with NVIDIA Control Panel, monitor choice, tray, start with Windows, native and small.">

## Usage

1. Run `NvidiaColorProfile.exe`
2. Click **New profile**, set the sliders and an optional hotkey, then **Save**
3. Click **Apply**, tick the box next to the profile, or press its hotkey
4. Press the hotkey of the active profile again, or **Remove**, to get the original colors back
5. Minimize the window to keep it in the tray: hotkeys work as long as the app is running

UI in Italian, English and Spanish: it starts in the language of Windows, and the button at the bottom left changes it.

A hotkey is taken over system-wide, so pick a key the game does not use.

Profiles live in `%LOCALAPPDATA%\NvidiaColorProfile`.

## Build

```
cargo build --release
```

The executable is `target/release/NvidiaColorProfile.exe`. The build needs the GNU toolchain (`stable-x86_64-pc-windows-gnu`) and `windres` on `PATH` (e.g. `winget install BrechtSanders.WinLibs.POSIX.UCRT`), which embeds the icon and the manifest.

```
cargo test                 # logic
cargo test -- --ignored    # writes to the real driver and restores it, the screen changes for a moment
```

## How it works

- Brightness, contrast and gamma are written where NVIDIA Control Panel keeps them (`HKCU\Software\NVIDIA Corporation\Global\NVTweak\Devices\<id>\Color`) and applied through NVAPI. Digital vibrance goes through NVAPI only.
- Some of these NVAPI calls are undocumented, so a driver update may break them. Tested on Windows 11 with driver 621.40.
- Hotkeys use `RegisterHotKey`: no keyboard hook, and nothing touches the game process.

The gamma call and the panel's color curve were worked out by [nvBrightness](https://github.com/pbatard/nvBrightness).

Not affiliated with NVIDIA.

## Author

- [@Cristiaaaaan](https://github.com/Cristiaaaaan)

## License

GPL-3.0-or-later; see [LICENSE](LICENSE). The gamma call and the color curve come from nvBrightness, Copyright © 2025 Pete Batard, under the same license.
