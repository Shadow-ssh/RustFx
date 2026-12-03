<div align="center">

<img src="assets/rustfx.svg" alt="RustFx logo" width="96" height="96">

# RustFx

Native Linux audio enhancer and parametric equalizer built on PipeWire and Rust.

![Platform](https://img.shields.io/badge/platform-Linux-191C24?style=flat-square&logo=linux&logoColor=white)
![PipeWire](https://img.shields.io/badge/PipeWire-%3E%3D%200.3.49-7C3AED?style=flat-square)
![Rust](https://img.shields.io/badge/Rust-1.88%2B-191C24?style=flat-square&logo=rust&logoColor=white)
![License](https://img.shields.io/badge/license-GPL--3.0-7C3AED?style=flat-square)

[Download](#download) · [Features](#features) · [Screenshots](#screenshots) · [Requirements](#requirements) · [Build and run](#build-and-run) · [Usage](#usage) · [Shortcuts](#keyboard-shortcuts)

</div>

RustFx creates a virtual PipeWire sink (`RustFx`), processes system audio in real time through a zero-allocation DSP pipeline, and forwards the stereo output to your chosen physical audio device.

<div align="center">
  <img src="assets/screenshots/audio.jpg" alt="RustFx Audio page with live spectrum analyzer and parametric equalizer" width="840">
</div>

## Features

- System-wide PipeWire audio: routes desktop audio through RustFx to any output device, with one-click default sink setup on the Devices page.
- Parametric equalizer: 5, 10, 15, 20, or 31 bands with adjustable center frequencies, Filter Q, and a live frequency-response curve.
- Audio effects: Bass Boost, Clarity, Surround Sound, Ambience (reverb), Dynamic Boost, Volume Leveling, Stereo Balance, Master Gain, and an optional safety limiter to prevent clipping.
- Live spectrum analyzer: real-time 10-band visualizer with a 30 or 60 FPS cap that pauses automatically when audio is idle.
- Presets and AutoEq: 15 built-in presets, custom user presets, A/B comparison, per-device automatic switching, JSON import/export, and AutoEq (`GraphicEQ` and `ParametricEQ`) import.
- Desktop integration: native Wayland and X11 app with Dark, Light, and System themes, a `Ctrl+K` command palette, and system tray support with close-to-tray.

## Screenshots

| Presets | Devices |
| :---: | :---: |
| <img src="assets/screenshots/presets-page.jpg" alt="RustFx Presets page" width="420"> | <img src="assets/screenshots/devices.jpg" alt="RustFx Devices page" width="420"> |

| Quick preset switcher | Expanded sidebar |
| :---: | :---: |
| <img src="assets/screenshots/presets.jpg" alt="RustFx quick preset selector" width="420"> | <img src="assets/screenshots/audio-sidebar.jpg" alt="RustFx Audio page with expanded sidebar" width="420"> |

<div align="center">
  <p><strong>Settings</strong></p>
  <img src="assets/screenshots/settings.jpg" alt="RustFx Settings page" width="520">
</div>

## Download

Prebuilt x86_64 AppImage binaries are available on [GitHub Releases](https://github.com/Shadow-ssh/RustFX/releases/latest):

```bash
chmod +x RustFx-x86_64.AppImage
./RustFx-x86_64.AppImage
```

## Requirements

- Linux with PipeWire (`>= 0.3.49`)
- Rust `1.88+` (Edition 2024)

Install the build dependencies for your distribution:

Debian / Ubuntu:
```bash
sudo apt install libpipewire-0.3-dev libclang-dev pkg-config libdbus-1-dev libxkbcommon-dev
```

Fedora:
```bash
sudo dnf install pipewire-devel clang-devel pkgconf-pkg-config dbus-devel libxkbcommon-devel
```

Arch Linux:
```bash
sudo pacman -S pipewire clang pkgconf dbus libxkbcommon
```

## Build and run

```bash
cargo build --release
./target/release/rustfx
```

### Portable AppImage

```bash
./scripts/build_appimage.sh
```

The script uses system-installed `linuxdeploy` and `appimagetool` if available. If downloading them automatically, provide `LINUXDEPLOY_SHA256` and `APPIMAGETOOL_SHA256` (or pass `ALLOW_UNVERIFIED_DOWNLOAD=1`).

## Usage

1. Launch `rustfx`.
2. Open the Devices page (`Ctrl+3`) and click "Set RustFx as Default Sink" (or select `RustFx` in your desktop sound settings).
3. Select your target physical output device (or leave it on "Auto (Default)" to follow your PipeWire default physical sink).

> [!NOTE]
> RustFx keeps its PipeWire virtual sink active while running so client applications can route into it without stalling.

## Keyboard shortcuts

| Shortcut | Action |
| :--- | :--- |
| <kbd>Space</kbd> / <kbd>Ctrl</kbd>+<kbd>Space</kbd> | Toggle audio processing (Active / Bypassed) |
| <kbd>Ctrl</kbd>+<kbd>K</kbd> | Open Command Palette |
| <kbd>Ctrl</kbd>+<kbd>1</kbd> to <kbd>Ctrl</kbd>+<kbd>4</kbd> | Switch pages (Audio, Presets, Devices, Settings) |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | Open Settings |
| <kbd>Ctrl</kbd>+<kbd>B</kbd> | Toggle compact sidebar |
| <kbd>Ctrl</kbd>+<kbd>S</kbd> | Save current user preset (or Save As for built-in) |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>S</kbd> | Save preset as new |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>A</kbd> | Toggle A/B comparison slot |
| <kbd>Ctrl</kbd>+<kbd>Q</kbd> | Quit RustFx |
| <kbd>Esc</kbd> | Close active dialog, palette, or panel |

## Configuration

RustFx stores settings and user presets under `$XDG_CONFIG_HOME/rustfx/` (default `~/.config/rustfx/`):

| Path | Contents |
| :--- | :--- |
| `settings.json` | Application preferences and per-device preset bindings |
| `presets/*.json` | Custom user presets |
| `exports/*.json` | Exported preset snapshots |

## License

Licensed under the GNU General Public License v3.0 ([LICENSE](LICENSE)).
