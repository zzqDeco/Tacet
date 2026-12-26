#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?usage: package-macos.sh <vX.Y.Z> <BINARY_PATH> <OUT_DIR>}"
BINARY_PATH="${2:?usage: package-macos.sh <vX.Y.Z> <BINARY_PATH> <OUT_DIR>}"
OUT_DIR="${3:?usage: package-macos.sh <vX.Y.Z> <BINARY_PATH> <OUT_DIR>}"

SHORT_VER="${VERSION#v}"
ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
WORK_DIR="$(mktemp -d /tmp/tacet-pkg-XXXXXX)"
trap 'rm -rf "$WORK_DIR"' EXIT

mkdir -p "$OUT_DIR"

APP_DIR="$WORK_DIR/Tacet.app"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

# 1. Install executable
install -m 755 "$BINARY_PATH" "$APP_DIR/Contents/MacOS/tacet"

# 2. Generate crisp Bravura G-clef macOS .icns icon
ICONSET_DIR="$WORK_DIR/Tacet.iconset"
"$BINARY_PATH" --generate-iconset "$ICONSET_DIR"
/usr/bin/iconutil -c icns "$ICONSET_DIR" -o "$APP_DIR/Contents/Resources/Tacet.icns"

# 3. Write Info.plist with file associations (.tacet, .abc, .musicxml, .xml, .mxl, .mid, .midi)
cat > "$APP_DIR/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleExecutable</key>
    <string>tacet</string>
    <key>CFBundleIconFile</key>
    <string>Tacet</string>
    <key>CFBundleIdentifier</key>
    <string>dev.tacet.studio</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>Tacet</string>
    <key>CFBundleDisplayName</key>
    <string>Tacet</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${SHORT_VER}</string>
    <key>CFBundleVersion</key>
    <string>${SHORT_VER}</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key>
            <string>Tacet Score Document</string>
            <key>CFBundleTypeExtensions</key>
            <array>
                <string>tacet</string>
            </array>
            <key>CFBundleTypeRole</key>
            <string>Editor</string>
            <key>LSHandlerRank</key>
            <string>Owner</string>
        </dict>
        <dict>
            <key>CFBundleTypeName</key>
            <string>MusicXML Score</string>
            <key>CFBundleTypeExtensions</key>
            <array>
                <string>musicxml</string>
                <string>xml</string>
                <string>mxl</string>
            </array>
            <key>CFBundleTypeRole</key>
            <string>Editor</string>
            <key>LSHandlerRank</key>
            <string>Alternate</string>
        </dict>
        <dict>
            <key>CFBundleTypeName</key>
            <string>ABC Notation Score</string>
            <key>CFBundleTypeExtensions</key>
            <array>
                <string>abc</string>
            </array>
            <key>CFBundleTypeRole</key>
            <string>Editor</string>
            <key>LSHandlerRank</key>
            <string>Alternate</string>
        </dict>
        <dict>
            <key>CFBundleTypeName</key>
            <string>Standard MIDI File</string>
            <key>CFBundleTypeExtensions</key>
            <array>
                <string>mid</string>
                <string>midi</string>
            </array>
            <key>CFBundleTypeRole</key>
            <string>Viewer</string>
            <key>LSHandlerRank</key>
            <string>Alternate</string>
        </dict>
    </array>
</dict>
</plist>
PLIST

# 4. Ad-hoc sign bundle
xattr -cr "$APP_DIR"
/usr/bin/codesign --force --deep --sign - "$APP_DIR"

# 5. Build compressed DMG installer
DMG_STAGE="$WORK_DIR/dmg"
mkdir -p "$DMG_STAGE"
cp -R "$APP_DIR" "$DMG_STAGE/Tacet.app"
ln -s /Applications "$DMG_STAGE/Applications"
DMG_NAME="Tacet-${VERSION}-macos-arm64.dmg"
/usr/bin/hdiutil create -volname "Tacet ${VERSION}" -srcfolder "$DMG_STAGE" -ov -format UDZO "$OUT_DIR/$DMG_NAME" >/dev/null

# 6. Also emit CLI + app bundle tarball archive
TAR_STAGE="$WORK_DIR/tacet-${VERSION}-macos-arm64"
mkdir -p "$TAR_STAGE"
cp "$BINARY_PATH" "$TAR_STAGE/tacet"
cp -R "$APP_DIR" "$TAR_STAGE/Tacet.app"
cp "$ROOT_DIR/README.md" "$ROOT_DIR/LICENSE" "$ROOT_DIR/assets/fonts/OFL-Bravura.txt" "$ROOT_DIR/assets/fonts/OFL-Petaluma.txt" "$TAR_STAGE/"
TAR_NAME="tacet-${VERSION}-macos-arm64.tar.gz"
tar -C "$WORK_DIR" -czf "$OUT_DIR/$TAR_NAME" "tacet-${VERSION}-macos-arm64"

# 7. Emit SHA-256 checksums for both artifacts
(cd "$OUT_DIR" && shasum -a 256 "$DMG_NAME" "$TAR_NAME" > SHA256SUMS.txt)
echo "Packaged $OUT_DIR/$DMG_NAME and $OUT_DIR/$TAR_NAME"
