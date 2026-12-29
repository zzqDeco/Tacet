#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VENV_DIR="${ROOT_DIR}/.runtime/diff-venv"
WITH_LILYPOND=0

for arg in "$@"; do
  case "$arg" in
    --with-lilypond) WITH_LILYPOND=1 ;;
    *)
      echo "Usage: $0 [--with-lilypond]" >&2
      exit 1
      ;;
  esac
done

mkdir -p "${ROOT_DIR}/.runtime"

if [ ! -x "${VENV_DIR}/bin/python" ]; then
  echo "[setup] Creating virtual environment at ${VENV_DIR}..."
  if command -v uv >/dev/null 2>&1; then
    uv venv "${VENV_DIR}"
  else
    python3 -m venv "${VENV_DIR}"
  fi
fi

echo "[setup] Installing verovio and music21 into ${VENV_DIR}..."
if command -v uv >/dev/null 2>&1; then
  uv pip install --python "${VENV_DIR}/bin/python" --upgrade verovio music21
else
  "${VENV_DIR}/bin/pip" install --upgrade verovio music21
fi

if [ "${WITH_LILYPOND}" -eq 1 ] && ! command -v lilypond >/dev/null 2>&1; then
  if command -v brew >/dev/null 2>&1; then
    echo "[setup] Installing GNU LilyPond via Homebrew..."
    HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_ASK=0 brew install lilypond
  else
    echo "[setup] Warning: Homebrew not found; skipping lilypond installation." >&2
  fi
fi

echo "[setup] Verifying installed oracle engines:"
"${VENV_DIR}/bin/python" - <<'PY'
import verovio, music21
print(f"  verovio : {verovio.toolkit().getVersion()}")
print(f"  music21 : {music21.__version__}")
PY
if command -v lilypond >/dev/null 2>&1; then
  echo "  lilypond: $(lilypond --version | head -n 1)"
else
  echo "  lilypond: (not installed — optional; pass --with-lilypond to install)"
fi
