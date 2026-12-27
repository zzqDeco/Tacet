#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?usage: package-linux.sh <vX.Y.Z> <BINARY_PATH> <OUT_DIR>}"
BINARY_PATH="${2:?usage: package-linux.sh <vX.Y.Z> <BINARY_PATH> <OUT_DIR>}"
OUT_DIR="${3:?usage: package-linux.sh <vX.Y.Z> <BINARY_PATH> <OUT_DIR>}"

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
WORK_DIR="$(mktemp -d /tmp/tacet-linux-pkg-XXXXXX)"
trap 'rm -rf "$WORK_DIR"' EXIT

mkdir -p "$OUT_DIR"

STAGE_NAME="tacet-${VERSION}-linux-x86_64"
STAGE_DIR="$WORK_DIR/$STAGE_NAME"
mkdir -p "$STAGE_DIR"

install -m 755 "$BINARY_PATH" "$STAGE_DIR/tacet"
cp "$ROOT_DIR/README.md" "$ROOT_DIR/LICENSE" "$ROOT_DIR/assets/fonts/OFL-Bravura.txt" "$ROOT_DIR/assets/fonts/OFL-Petaluma.txt" "$STAGE_DIR/"

# Generate high-res PNG icon from the embedded Bravura G-clef rasterizer.
ICONSET_DIR="$WORK_DIR/Tacet.iconset"
"$BINARY_PATH" --generate-iconset "$ICONSET_DIR"
cp "$ICONSET_DIR/icon_256x256.png" "$STAGE_DIR/tacet.png"

cat > "$STAGE_DIR/tacet.desktop" <<DESKTOP
[Desktop Entry]
Name=Tacet
Comment=Live WYSIWYM sheet music studio
Exec=tacet %f
Icon=tacet
Terminal=false
Type=Application
Categories=AudioVideo;Music;Graphics;
MimeType=application/x-tacet;application/vnd.recordare.musicxml+xml;application/vnd.recordare.musicxml;text/vnd.abc;audio/midi;
DESKTOP

cat > "$STAGE_DIR/install-linux.sh" <<'INSTALLER'
#!/usr/bin/env bash
set -euo pipefail
PREFIX="${1:-$HOME/.local}"
DIR="$(cd "$(dirname "$0")" && pwd)"
install -Dm755 "$DIR/tacet" "$PREFIX/bin/tacet"
install -Dm644 "$DIR/tacet.png" "$PREFIX/share/icons/hicolor/256x256/apps/tacet.png"
install -Dm644 "$DIR/tacet.desktop" "$PREFIX/share/applications/tacet.desktop"
echo "Installed Tacet to $PREFIX/bin/tacet"
INSTALLER
chmod +x "$STAGE_DIR/install-linux.sh"

TAR_NAME="${STAGE_NAME}.tar.gz"
tar -C "$WORK_DIR" -czf "$OUT_DIR/$TAR_NAME" "$STAGE_NAME"
(cd "$OUT_DIR" && sha256sum "$TAR_NAME" > SHA256SUMS-linux.txt)
echo "Packaged $OUT_DIR/$TAR_NAME"
