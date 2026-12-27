#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?usage: package-linux.sh <vX.Y.Z> <BINARY_PATH> <OUT_DIR>}"
BINARY_PATH="${2:?usage: package-linux.sh <vX.Y.Z> <BINARY_PATH> <OUT_DIR>}"
OUT_DIR="${3:?usage: package-linux.sh <vX.Y.Z> <BINARY_PATH> <OUT_DIR>}"

SHORT_VER="${VERSION#v}"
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

cat > "$STAGE_DIR/dev.tacet.studio.desktop" <<DESKTOP
[Desktop Entry]
Name=Tacet
Comment=Live WYSIWYM sheet music studio
Exec=tacet %f
Icon=tacet
Terminal=false
Type=Application
Categories=AudioVideo;Music;Graphics;
MimeType=application/x-tacet;application/vnd.recordare.musicxml+xml;application/vnd.recordare.musicxml;text/vnd.abc;audio/midi;
StartupWMClass=tacet
DESKTOP
cp "$STAGE_DIR/dev.tacet.studio.desktop" "$STAGE_DIR/tacet.desktop"

cat > "$STAGE_DIR/dev.tacet.studio.xml" <<'MIME'
<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="application/x-tacet">
    <comment>Tacet Score Document</comment>
    <sub-class-of type="text/plain"/>
    <glob pattern="*.tacet"/>
  </mime-type>
</mime-info>
MIME

cat > "$STAGE_DIR/dev.tacet.studio.metainfo.xml" <<METAINFO
<?xml version="1.0" encoding="UTF-8"?>
<component type="desktop-application">
  <id>dev.tacet.studio</id>
  <name>Tacet</name>
  <summary>Live WYSIWYM sheet music studio with pluggable authoring dialects</summary>
  <metadata_license>CC0-1.0</metadata_license>
  <project_license>Apache-2.0</project_license>
  <url type="homepage">https://github.com/zzqDeco/Tacet</url>
  <launchable type="desktop-id">dev.tacet.studio.desktop</launchable>
  <description>
    <p>Tacet is a native 120 FPS Rust + GPUI sheet music engraving studio with SMuFL Bravura and Petaluma typography, live WYSIWYM inline measure editing, synchronized Staff + Jianpu Dual View, sandboxed WebAssembly authoring dialects, MusicXML/MIDI/PDF/WAV workflows, and real-time audio playback.</p>
  </description>
  <releases>
    <release version="${SHORT_VER}"/>
  </releases>
</component>
METAINFO

cat > "$STAGE_DIR/install-linux.sh" <<'INSTALLER'
#!/usr/bin/env bash
set -euo pipefail
PREFIX="${1:-$HOME/.local}"
DIR="$(cd "$(dirname "$0")" && pwd)"
install -Dm755 "$DIR/tacet" "$PREFIX/bin/tacet"
install -Dm644 "$DIR/tacet.png" "$PREFIX/share/icons/hicolor/256x256/apps/tacet.png"
install -Dm644 "$DIR/dev.tacet.studio.desktop" "$PREFIX/share/applications/dev.tacet.studio.desktop"
install -Dm644 "$DIR/dev.tacet.studio.xml" "$PREFIX/share/mime/packages/dev.tacet.studio.xml"
install -Dm644 "$DIR/dev.tacet.studio.metainfo.xml" "$PREFIX/share/metainfo/dev.tacet.studio.metainfo.xml"
command -v update-mime-database >/dev/null 2>&1 && update-mime-database "$PREFIX/share/mime" || true
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$PREFIX/share/applications" || true
echo "Installed Tacet to $PREFIX/bin/tacet"
INSTALLER
chmod +x "$STAGE_DIR/install-linux.sh"

TAR_NAME="${STAGE_NAME}.tar.gz"
tar -C "$WORK_DIR" -czf "$OUT_DIR/$TAR_NAME" "$STAGE_NAME"
(cd "$OUT_DIR" && sha256sum "$TAR_NAME" > SHA256SUMS-linux.txt)
echo "Packaged $OUT_DIR/$TAR_NAME"
