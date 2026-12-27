#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?usage: generate-homebrew-cask.sh <vX.Y.Z> <DMG_SHA256> <OUT_PATH>}"
SHA256="${2:?usage: generate-homebrew-cask.sh <vX.Y.Z> <DMG_SHA256> <OUT_PATH>}"
OUT_PATH="${3:?usage: generate-homebrew-cask.sh <vX.Y.Z> <DMG_SHA256> <OUT_PATH>}"
SHORT_VER="${VERSION#v}"

cat > "$OUT_PATH" <<RUBY
cask "tacet" do
  version "${SHORT_VER}"
  sha256 "${SHA256}"

  url "https://github.com/zzqDeco/Tacet/releases/download/v#{version}/Tacet-v#{version}-macos-arm64.dmg"
  name "Tacet"
  desc "Live WYSIWYM sheet music studio with pluggable authoring dialects"
  homepage "https://github.com/zzqDeco/Tacet"

  depends_on arch: :arm64
  depends_on macos: ">= :ventura"

  app "Tacet.app"
  binary "#{appdir}/Tacet.app/Contents/MacOS/tacet"

  zap trash: [
    "~/Library/Application Support/Tacet",
    "~/Library/Logs/Tacet",
  ]
end
RUBY
echo "Generated Homebrew Cask -> $OUT_PATH"
