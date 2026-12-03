#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
TOOLS_DIR="$APP_DIR/.cache/tools"
BUILD_DIR="$APP_DIR/target/appimage"
APPDIR="$BUILD_DIR/RustFx.AppDir"
OUTPUT_APPIMAGE="$APP_DIR/RustFx-x86_64.AppImage"

mkdir -p "$TOOLS_DIR" "$BUILD_DIR"

echo "==> Building release binary (fat LTO, stripped)..."
cargo build --release --manifest-path "$APP_DIR/Cargo.toml"
BIN_PATH="$APP_DIR/target/release/rustfx"

download_and_extract() {
    local name="$1"
    local url="$2"
    local expected_sha256="${3:-}"
    local tool_dir="$TOOLS_DIR/$name"
    local img_path="$TOOLS_DIR/${name}.AppImage"

    if [[ ! -x "$tool_dir/AppRun" ]]; then
        if [[ ! -f "$img_path" ]]; then
            if [[ -z "$expected_sha256" && "${ALLOW_UNVERIFIED_DOWNLOAD:-0}" != "1" ]]; then
                echo "Error: $name not found in PATH and no SHA-256 checksum provided." >&2
                echo "Install $name locally, set ${name^^}_SHA256, or re-run with ALLOW_UNVERIFIED_DOWNLOAD=1." >&2
                exit 1
            fi
            echo "==> Downloading $name..."
            curl -fsSL --retry 3 -o "$img_path" "$url"
            chmod +x "$img_path"
        fi
        if [[ -n "$expected_sha256" ]]; then
            echo "$expected_sha256  $img_path" | sha256sum -c -
        fi
        echo "==> Extracting $name (no FUSE required)..."
        rm -rf "$tool_dir" "$TOOLS_DIR/squashfs-root"
        (
            cd "$TOOLS_DIR"
            "$img_path" --appimage-extract >/dev/null
            mv squashfs-root "$name"
        )
    fi
}

LINUXDEPLOY_BIN="$(command -v linuxdeploy || true)"
if [[ -z "$LINUXDEPLOY_BIN" ]]; then
    download_and_extract \
        "linuxdeploy" \
        "https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-x86_64.AppImage" \
        "${LINUXDEPLOY_SHA256:-}"
    LINUXDEPLOY_BIN="$TOOLS_DIR/linuxdeploy/AppRun"
fi

APPIMAGETOOL_BIN="$(command -v appimagetool || true)"
if [[ -z "$APPIMAGETOOL_BIN" ]]; then
    download_and_extract \
        "appimagetool" \
        "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage" \
        "${APPIMAGETOOL_SHA256:-}"
    APPIMAGETOOL_BIN="$TOOLS_DIR/appimagetool/AppRun"
fi

echo "==> Preparing AppDir..."
rm -rf "$APPDIR"
mkdir -p \
    "$APPDIR/usr/bin" \
    "$APPDIR/usr/share/applications" \
    "$APPDIR/usr/share/icons/hicolor/scalable/apps" \
    "$APPDIR/usr/share/icons/hicolor/256x256/apps"

cp "$APP_DIR/assets/rustfx.desktop" "$APPDIR/usr/share/applications/rustfx.desktop"
cp "$APP_DIR/assets/rustfx.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/rustfx.svg"

# Generate 256x256 PNG icon matching assets/rustfx.svg (5-bar Violet equalizer mark).
python3 - "$APPDIR/usr/share/icons/hicolor/256x256/apps/rustfx.png" <<'PYEOF'
import math, struct, sys, zlib

out_path = sys.argv[1]
size = 256
cx = cy = size * 0.5
bars = [
    (13.0 / 64.0, 27.0 / 64.0, 5.0 / 64.0, 10.0 / 64.0, False),
    (21.0 / 64.0, 19.0 / 64.0, 5.0 / 64.0, 26.0 / 64.0, True),
    (29.5 / 64.0, 13.0 / 64.0, 5.0 / 64.0, 38.0 / 64.0, True),
    (38.0 / 64.0, 21.0 / 64.0, 5.0 / 64.0, 22.0 / 64.0, True),
    (46.0 / 64.0, 25.0 / 64.0, 5.0 / 64.0, 14.0 / 64.0, False),
]
raw = bytearray()

for y in range(size):
    raw.append(0)
    py = y + 0.5
    for x in range(size):
        px = x + 0.5
        bx = abs(px - cx) - (size * 0.45 - 32.0)
        by = abs(py - cy) - (size * 0.45 - 32.0)
        sdf = math.hypot(max(bx, 0.0), max(by, 0.0)) + min(max(bx, by), 0.0) - 32.0
        a = int(max(0.0, min(1.0, 1.0 - sdf)) * 255)
        r, g, b = 0x0E, 0x0F, 0x14

        for bx0, by0, bw, bh, is_violet in bars:
            x0, y0 = bx0 * size, by0 * size
            w, h = bw * size, bh * size
            rad = w * 0.5
            dx = abs(px - (x0 + w * 0.5)) - (w * 0.5 - rad)
            dy = abs(py - (y0 + h * 0.5)) - (h * 0.5 - rad)
            bsdf = math.hypot(max(dx, 0.0), max(dy, 0.0)) + min(max(dx, dy), 0.0) - rad
            if bsdf <= 0.0:
                if is_violet:
                    r, g, b = 0x9D, 0x7F, 0xEA
                else:
                    r, g, b = 0xF3, 0xF3, 0xF7
                a = 255
                break

        raw.extend((r, g, b, a))

def chunk(tag, data):
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + chunk(b"IEND", b"")
with open(out_path, "wb") as f:
    f.write(png)
PYEOF

# Exclude core system glibc, kernel/compiler runtime, PipeWire/D-Bus, and GPU/Mesa/display server libraries.
EXCLUDES=(
    --exclude-library="libc.so*"
    --exclude-library="libm.so*"
    --exclude-library="libpthread.so*"
    --exclude-library="libdl.so*"
    --exclude-library="librt.so*"
    --exclude-library="libresolv.so*"
    --exclude-library="ld-linux*"
    --exclude-library="libgcc_s.so*"
    --exclude-library="libstdc++.so*"
    --exclude-library="libpipewire-*"
    --exclude-library="libspa-*"
    --exclude-library="libdbus-1.so*"
    --exclude-library="libGL.so*"
    --exclude-library="libGLX.so*"
    --exclude-library="libGLdispatch.so*"
    --exclude-library="libEGL.so*"
    --exclude-library="libOpenGL.so*"
    --exclude-library="libGLESv2.so*"
    --exclude-library="libvulkan.so*"
    --exclude-library="libdrm.so*"
    --exclude-library="libgbm.so*"
    --exclude-library="libwayland-*"
    --exclude-library="libX11*"
    --exclude-library="libxcb*"
)

echo "==> Bundling non-core libraries with linuxdeploy..."
NO_STRIP=1 "$LINUXDEPLOY_BIN" \
    --appdir "$APPDIR" \
    -e "$BIN_PATH" \
    -d "$APP_DIR/assets/rustfx.desktop" \
    -i "$APP_DIR/assets/rustfx.svg" \
    -i "$APPDIR/usr/share/icons/hicolor/256x256/apps/rustfx.png" \
    "${EXCLUDES[@]}"

# Safety pass: enforce exclusion of glibc & Mesa/GPU libs inside AppDir/usr/lib
if [[ -d "$APPDIR/usr/lib" ]]; then
    find "$APPDIR/usr/lib" -maxdepth 1 \( \
        -name "libc.so*" -o -name "libm.so*" -o -name "libpthread.so*" -o \
        -name "libdl.so*" -o -name "librt.so*" -o -name "ld-linux*" -o \
        -name "libGL*" -o -name "libEGL*" -o -name "libvulkan*" -o \
        -name "libdrm*" -o -name "libgbm*" \
    \) -delete
fi

# Remove linuxdeploy's AppRun symlink before writing our wrapper so usr/bin/rustfx is never overwritten!
rm -f "$APPDIR/AppRun"
cp "$APPDIR/usr/share/icons/hicolor/256x256/apps/rustfx.png" "$APPDIR/rustfx.png"
ln -sf "rustfx.png" "$APPDIR/.DirIcon"

cat > "$APPDIR/AppRun" <<'EOF'
#!/usr/bin/env bash
HERE="$(dirname "$(readlink -f "$0")")"
export PATH="$HERE/usr/bin:$PATH"
export LD_LIBRARY_PATH="$HERE/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export XDG_DATA_DIRS="$HERE/usr/share:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
exec "$HERE/usr/bin/rustfx" "$@"
EOF
chmod +x "$APPDIR/AppRun"

echo "==> Packing $OUTPUT_APPIMAGE with appimagetool..."
rm -f "$OUTPUT_APPIMAGE"
RUNTIME_ARGS=()
if [[ -f "$TOOLS_DIR/runtime-x86_64" ]]; then
    RUNTIME_ARGS=(--runtime-file ".cache/tools/runtime-x86_64")
elif [[ -x "$TOOLS_DIR/appimagetool.AppImage" ]]; then
    OFFSET="$("$TOOLS_DIR/appimagetool.AppImage" --appimage-offset 2>/dev/null || true)"
    if [[ "$OFFSET" =~ ^[0-9]+$ && "$OFFSET" -gt 0 ]]; then
        head -c "$OFFSET" "$TOOLS_DIR/appimagetool.AppImage" > "$TOOLS_DIR/runtime-x86_64"
        RUNTIME_ARGS=(--runtime-file ".cache/tools/runtime-x86_64")
    fi
fi
(cd "$APP_DIR" && ARCH=x86_64 "$APPIMAGETOOL_BIN" "${RUNTIME_ARGS[@]}" "target/appimage/RustFx.AppDir" "RustFx-x86_64.AppImage")
chmod +x "$OUTPUT_APPIMAGE"

echo "==> Done: $OUTPUT_APPIMAGE ($(du -h "$OUTPUT_APPIMAGE" | cut -f1))"
