#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?usage: package-macos.sh <vX.Y.Z> <BINARY_PATH> <OUT_DIR> [ARCH]}"
BINARY_PATH="${2:?usage: package-macos.sh <vX.Y.Z> <BINARY_PATH> <OUT_DIR> [ARCH]}"
OUT_DIR="${3:?usage: package-macos.sh <vX.Y.Z> <BINARY_PATH> <OUT_DIR> [ARCH]}"
ARCH="${4:-${TACET_MACOS_ARCH:-arm64}}"

SHORT_VER="${VERSION#v}"
ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
ENTITLEMENTS_PLIST="$ROOT_DIR/assets/macos/entitlements.plist"
WORK_DIR="$(mktemp -d /tmp/tacet-pkg-XXXXXX)"
trap 'rm -rf "$WORK_DIR"' EXIT

mkdir -p "$OUT_DIR"

APP_DIR="$WORK_DIR/Tacet.app"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

# 1. Install executable (or merge universal binary via lipo when SECOND_BINARY_PATH is supplied)
if [[ -n "${SECOND_BINARY_PATH:-}" ]]; then
    /usr/bin/lipo -create "$BINARY_PATH" "$SECOND_BINARY_PATH" -output "$APP_DIR/Contents/MacOS/tacet"
    chmod 755 "$APP_DIR/Contents/MacOS/tacet"
    ARCH="universal"
else
    install -m 755 "$BINARY_PATH" "$APP_DIR/Contents/MacOS/tacet"
fi

# 2. Generate crisp Bravura G-clef macOS .icns icon
ICONSET_DIR="$WORK_DIR/Tacet.iconset"
"$BINARY_PATH" --generate-iconset "$ICONSET_DIR"
/usr/bin/iconutil -c icns "$ICONSET_DIR" -o "$APP_DIR/Contents/Resources/Tacet.icns"

# 3. Write Info.plist with file associations and exported UTI (dev.tacet.score)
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
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.music</string>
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
            <key>LSItemContentTypes</key>
            <array>
                <string>dev.tacet.score</string>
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
            <string>Guitar Pro Score</string>
            <key>CFBundleTypeExtensions</key>
            <array>
                <string>gp</string>
                <string>gp3</string>
                <string>gp4</string>
                <string>gp5</string>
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
    <key>UTExportedTypeDeclarations</key>
    <array>
        <dict>
            <key>UTTypeIdentifier</key>
            <string>dev.tacet.score</string>
            <key>UTTypeDescription</key>
            <string>Tacet Score Document</string>
            <key>UTTypeConformsTo</key>
            <array>
                <string>public.data</string>
                <string>public.content</string>
            </array>
            <key>UTTypeTagSpecification</key>
            <dict>
                <key>public.filename-extension</key>
                <array>
                    <string>tacet</string>
                </array>
                <key>public.mime-type</key>
                <array>
                    <string>application/x-tacet</string>
                </array>
            </dict>
        </dict>
    </array>
</dict>
</plist>
PLIST

# 4. Sign app bundle (Developer ID + Hardened Runtime when configured; ad-hoc fallback otherwise)
SIGNING_ID="${APPLE_SIGNING_IDENTITY:-}"
if [[ -z "$SIGNING_ID" && "${TACET_AUTO_SIGN:-0}" == "1" ]]; then
    SIGNING_ID="$(security find-identity -v -p codesigning 2>/dev/null \
        | grep -o '"Developer ID Application: [^"]*"' \
        | head -n1 \
        | tr -d '"' || true)"
fi

xattr -cr "$APP_DIR"
if [[ -n "$SIGNING_ID" ]]; then
    echo "Signing Tacet.app with Developer ID identity: $SIGNING_ID"
    /usr/bin/codesign --force --options runtime --timestamp \
        --entitlements "$ENTITLEMENTS_PLIST" \
        --sign "$SIGNING_ID" \
        "$APP_DIR/Contents/MacOS/tacet"
    /usr/bin/codesign --force --options runtime --timestamp \
        --entitlements "$ENTITLEMENTS_PLIST" \
        --sign "$SIGNING_ID" \
        "$APP_DIR"
    /usr/bin/codesign --verify --deep --strict --verbose=2 "$APP_DIR"
else
    echo "Notice: APPLE_SIGNING_IDENTITY not set; using ad-hoc codesign (-)"
    /usr/bin/codesign --force --deep --sign - "$APP_DIR"
fi

# 5. Build compressed DMG installer
DMG_STAGE="$WORK_DIR/dmg"
mkdir -p "$DMG_STAGE"
cp -R "$APP_DIR" "$DMG_STAGE/Tacet.app"
ln -s /Applications "$DMG_STAGE/Applications"
DMG_NAME="Tacet-${VERSION}-macos-${ARCH}.dmg"
/usr/bin/hdiutil create -volname "Tacet ${VERSION}" -srcfolder "$DMG_STAGE" -ov -format UDZO "$OUT_DIR/$DMG_NAME" >/dev/null

# 6. Sign, notarize, and staple DMG when Developer ID + notary credentials are present
if [[ -n "$SIGNING_ID" ]]; then
    /usr/bin/codesign --force --timestamp --sign "$SIGNING_ID" "$OUT_DIR/$DMG_NAME"
    NOTARIZED=0
    if [[ -n "${APPLE_NOTARY_PROFILE:-}" ]]; then
        echo "Submitting $DMG_NAME for Apple Notarization via Keychain profile '$APPLE_NOTARY_PROFILE'..."
        xcrun notarytool submit "$OUT_DIR/$DMG_NAME" \
            --keychain-profile "$APPLE_NOTARY_PROFILE" \
            --wait
        NOTARIZED=1
    elif [[ -n "${APPLE_API_KEY_PATH:-}" && -n "${APPLE_API_KEY_ID:-}" && -n "${APPLE_API_ISSUER_ID:-}" ]]; then
        echo "Submitting $DMG_NAME for Apple Notarization via App Store Connect API Key..."
        xcrun notarytool submit "$OUT_DIR/$DMG_NAME" \
            --key "$APPLE_API_KEY_PATH" \
            --key-id "$APPLE_API_KEY_ID" \
            --issuer "$APPLE_API_ISSUER_ID" \
            --wait
        NOTARIZED=1
    else
        echo "Notice: Signed with Developer ID, skipping Apple Notarization (no API key or keychain profile set)."
    fi

    if [[ "$NOTARIZED" == "1" ]]; then
        xcrun stapler staple "$OUT_DIR/$DMG_NAME"
        xcrun stapler validate "$OUT_DIR/$DMG_NAME"
        /usr/sbin/spctl -a -vvv -t open --context context:primary-signature "$OUT_DIR/$DMG_NAME" || true
    fi
fi

# 7. Also emit CLI + app bundle tarball archive (reusing the signed Tacet.app binary)
TAR_STAGE="$WORK_DIR/tacet-${VERSION}-macos-${ARCH}"
mkdir -p "$TAR_STAGE"
cp "$APP_DIR/Contents/MacOS/tacet" "$TAR_STAGE/tacet"
cp -R "$APP_DIR" "$TAR_STAGE/Tacet.app"
cp "$ROOT_DIR/README.md" "$ROOT_DIR/LICENSE" "$ROOT_DIR/assets/fonts/OFL-Bravura.txt" "$ROOT_DIR/assets/fonts/OFL-Petaluma.txt" "$TAR_STAGE/"
TAR_NAME="tacet-${VERSION}-macos-${ARCH}.tar.gz"
tar -C "$WORK_DIR" -czf "$OUT_DIR/$TAR_NAME" "tacet-${VERSION}-macos-${ARCH}"

# 8. Emit SHA-256 checksums AFTER signing & stapling (stapler modifies DMG bytes)
(cd "$OUT_DIR" && shasum -a 256 "$DMG_NAME" "$TAR_NAME" > SHA256SUMS.txt)
echo "Packaged $OUT_DIR/$DMG_NAME and $OUT_DIR/$TAR_NAME"
