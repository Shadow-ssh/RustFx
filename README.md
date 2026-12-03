# RustFx

A native Linux audio enhancer and parametric equalizer built on PipeWire and Rust.

RustFx creates a virtual PipeWire sink (`RustFx`), processes system audio in real time through a zero-allocation DSP pipeline, and forwards the stereo output to your chosen physical audio device.

## Features

- Native PipeWire virtual sink: intercepts desktop audio via `pipewire-rs` and routes processed output to any physical or virtual sink, with one-click default sink setup on the Devices page.
- Real-time safe DSP engine: uses zero heap allocations, no mutexes, and no blocking calls inside the PipeWire audio callback. UI-to-RT communication uses lock-free SPSC ring buffers (`rtrb`).
- DSP processing chain:
  - Multi-band parametric equalizer: 5, 10 (standard ISO 31.5 Hz to 16 kHz octave grid), 15, 20, or 31 bands using `f64` Transposed Direct Form II Audio EQ Cookbook biquads, pole-matched 5 ms clickless smoothing, adjustable center frequencies (5/10-band mode), Filter Q, and a live frequency-response curve.
  - Bass Boost: 2nd-order Low-Shelf (`85 Hz`) paired with a parallel peak-normalized upper-harmonic psychoacoustic exciter (`<= 95 Hz` pre-LPF -> `H2/H3` -> `120–280 Hz` disjoint post-BPF).
  - Clarity: 2nd-order High-Shelf presence boost (`3.5 kHz`) combined with an alias-free peak-normalized polynomial air/presence harmonic exciter (`2.2–4.5 kHz` 4th-order pre-LPF -> `H2/H3` -> `5.8–15.5 kHz` disjoint post-BPF; exciter auto-bypasses below `32 kHz`).
  - Surround Sound: Mid/Side stereo widener applying a Side-only 2nd-order `200 Hz` High-Shelf while keeping sub-bass mono-tight and Mid at exact unity (`1.0`) for 100% mono compatibility.
  - Ambience: compact sample-rate-invariant stereo reverb (4 parallel lowpass-comb + 2 series allpass per channel, unity dry path, physically calibrated RT60/damping, and 15 ms clickless wet fade-out).
  - Dynamic Boost: zero-latency stereo-linked RMS compressor and noise-floor-gated (`-55 dBFS`) auto-makeup (`150 Hz` HPF sidechain) with instantaneous upward-makeup peak guarding.
  - Volume Leveling & Post-FX Output Stage: per-sample `120 Hz`-sidechain bidirectional loudness leveler with smooth continuous onset, smoothed post-FX Master Gain and Stereo Balance, plus an optional stereo-linked zero-latency peak-hold safety limiter (`0.990` linear passthrough knee, `0.999` ceiling, `CLIP` on `> 0 dBFS` overs).
- Real-time FFT spectrum analyzer: 4096-point Hann-ENBW-normalized 10-band ISO octave spectrum visualizer (`rustfft`) with 4th-order Butterworth decimation at `96/192 kHz`, strict Nyquist masking, configurable 30/60 FPS cap, and automatic idle suspension.
- Presets and AutoEq: 15 built-in factory presets (10 core profiles + 5 RustFx originals), unlimited custom user presets, A/B comparison, per-device auto-preset binding, JSON export/import, and multi-line AutoEq (`GraphicEQ` and `ParametricEQ` with `Preamp`) import.
- Native desktop integration: Wayland and X11 GUI (`iced`), Dark / Light / System themes, `Ctrl+K` Command Palette, and D-Bus `StatusNotifierItem` system tray (`ksni`) with close-to-tray support.

## Requirements

- Linux with PipeWire (`>= 0.3.49`)
- Rust `1.88+` (Edition 2024)
- Build dependencies:
  - Debian / Ubuntu:
    ```
    sudo apt install libpipewire-0.3-dev libclang-dev pkg-config libdbus-1-dev libxkbcommon-dev
    ```
  - Fedora:
    ```
    sudo dnf install pipewire-devel clang-devel pkgconf-pkg-config dbus-devel libxkbcommon-devel
    ```
  - Arch Linux:
    ```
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

Note: RustFx keeps its PipeWire virtual sink active while running so client applications can route into it without stalling.

## Keyboard shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Space` / `Ctrl+Space` | Toggle audio processing (Active / Bypassed) |
| `Ctrl+K` | Open Command Palette |
| `Ctrl+1` to `Ctrl+4` | Switch pages (Audio, Presets, Devices, Settings) |
| `Ctrl+,` | Open Settings |
| `Ctrl+B` | Toggle compact sidebar |
| `Ctrl+S` | Save current user preset (or Save As for built-in) |
| `Ctrl+Shift+S` | Save preset as new |
| `Ctrl+Shift+A` | Toggle A/B comparison slot |
| `Ctrl+Q` | Quit RustFx |
| `Esc` | Close active dialog, palette, or panel |

## Configuration

RustFx stores settings and user presets under `$XDG_CONFIG_HOME/rustfx/` (default `~/.config/rustfx/`):

- `settings.json`: Application preferences and per-device preset bindings
- `presets/*.json`: Custom user presets
- `exports/*.json`: Exported preset snapshots

## License

Licensed under the GNU General Public License v3.0 ([LICENSE](LICENSE)).
