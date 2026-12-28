#!/usr/bin/env bash
set -euo pipefail

# Automates Apple Developer ID Application CSR preparation, PKCS#12 packaging,
# local Keychain / notarytool profile registration, and GitHub Actions Secrets sync.
# All private key material is kept strictly outside the repository under ~/.config/tacet-signing/.

SIGNING_DIR="${TACET_SIGNING_DIR:-$HOME/.config/tacet-signing}"
KEY_PATH="$SIGNING_DIR/developer_id.key"
CSR_PATH="$SIGNING_DIR/Tacet-DeveloperID.certSigningRequest"
P12_PATH="$SIGNING_DIR/developer_id.p12"
PASS_PATH="$SIGNING_DIR/p12_password.txt"
DEFAULT_EMAIL="${TACET_APPLE_EMAIL:-thermotics@icloud.com}"
DEFAULT_CN="${TACET_APPLE_CN:-Ziqian Zhao}"
DEFAULT_TEAM_ID="${TACET_APPLE_TEAM_ID:-92ULR275Z5}"
DEFAULT_REPO="${TACET_GITHUB_REPO:-zzqDeco/Tacet}"

usage() {
    cat <<'EOF'
Usage:
  scripts/setup-apple-signing.sh --prepare-csr [--force]
  scripts/setup-apple-signing.sh --import <developerID_application.cer> \
      [--p8 <AuthKey_XXXX.p8> --key-id <KEY_ID> --issuer-id <ISSUER_UUID>] \
      [--team-id <TEAM_ID>] [--repo <OWNER/REPO>] [--sync-github]
EOF
}

MODE=""
FORCE=0
CER_PATH=""
P8_PATH=""
KEY_ID=""
ISSUER_ID=""
TEAM_ID="$DEFAULT_TEAM_ID"
REPO="$DEFAULT_REPO"
SYNC_GITHUB=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --prepare-csr)
            MODE="prepare"
            shift
            ;;
        --force)
            FORCE=1
            shift
            ;;
        --import)
            MODE="import"
            CER_PATH="${2:?--import requires a .cer file path}"
            shift 2
            ;;
        --p8)
            P8_PATH="${2:?--p8 requires an AuthKey .p8 path}"
            shift 2
            ;;
        --key-id)
            KEY_ID="${2:?--key-id requires a value}"
            shift 2
            ;;
        --issuer-id)
            ISSUER_ID="${2:?--issuer-id requires a UUID}"
            shift 2
            ;;
        --team-id)
            TEAM_ID="${2:?--team-id requires a value}"
            shift 2
            ;;
        --repo)
            REPO="${2:?--repo requires OWNER/REPO}"
            shift 2
            ;;
        --sync-github)
            SYNC_GITHUB=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            usage >&2
            exit 1
            ;;
    esac
done

if [[ -z "$MODE" ]]; then
    MODE="prepare"
fi

mkdir -p -m 700 "$SIGNING_DIR"

if [[ "$MODE" == "prepare" ]]; then
    if [[ ! -f "$KEY_PATH" || "$FORCE" == "1" ]]; then
        openssl genrsa -out "$KEY_PATH" 2048 2>/dev/null
        chmod 600 "$KEY_PATH"
    fi
    if [[ ! -f "$CSR_PATH" || "$FORCE" == "1" ]]; then
        openssl req -new \
            -key "$KEY_PATH" \
            -subj "/emailAddress=${DEFAULT_EMAIL}/CN=${DEFAULT_CN}/C=CN" \
            -out "$CSR_PATH"
        chmod 644 "$CSR_PATH"
    fi
    openssl req -in "$CSR_PATH" -noout -subject -verify
    cat <<EOF

CSR ready at:
  $CSR_PATH

Next steps (Team $TEAM_ID):
  1. Open https://developer.apple.com/account/resources/certificates/add
     Choose "Developer ID Application", upload the CSR above, and download developerID_application.cer.
  2. Open https://appstoreconnect.apple.com/access/integrations/api
     Generate an App Store Connect API Key (Developer or Admin), download AuthKey_<KEY_ID>.p8,
     and copy the Key ID and Issuer ID.
  3. Run:
     ./scripts/setup-apple-signing.sh --import ~/Downloads/developerID_application.cer \\
       --p8 ~/Downloads/AuthKey_<KEY_ID>.p8 --key-id <KEY_ID> --issuer-id <ISSUER_UUID> --sync-github
EOF
    exit 0
fi

# --import flow
[[ -f "$KEY_PATH" ]] || { echo "Missing private key $KEY_PATH; run --prepare-csr first." >&2; exit 1; }
[[ -f "$CER_PATH" ]] || { echo "Certificate file not found: $CER_PATH" >&2; exit 1; }

WORK_DIR="$(mktemp -d /tmp/tacet-cert-XXXXXX)"
trap 'rm -rf "$WORK_DIR"' EXIT

PEM_CERT="$WORK_DIR/cert.pem"
if openssl x509 -inform DER -in "$CER_PATH" -out "$PEM_CERT" 2>/dev/null; then
    :
elif openssl x509 -inform PEM -in "$CER_PATH" -out "$PEM_CERT" 2>/dev/null; then
    :
else
    echo "Failed to parse $CER_PATH as DER or PEM X.509 certificate." >&2
    exit 1
fi

IDENTITY_CN="$(openssl x509 -in "$PEM_CERT" -noout -subject -nameopt RFC2253 \
    | sed -n 's/.*CN=\([^,]*\).*/\1/p')"
if [[ -z "$IDENTITY_CN" ]]; then
    echo "Could not extract Common Name (CN) from $CER_PATH" >&2
    exit 1
fi
echo "Parsed certificate identity: $IDENTITY_CN"

# Verify that the certificate matches our local RSA private key
CERT_PUB_HASH="$(openssl x509 -in "$PEM_CERT" -pubkey -noout | openssl sha256)"
KEY_PUB_HASH="$(openssl pkey -in "$KEY_PATH" -pubout | openssl sha256)"
if [[ "$CERT_PUB_HASH" != "$KEY_PUB_HASH" ]]; then
    echo "Error: $CER_PATH does not match private key $KEY_PATH." >&2
    exit 1
fi

if [[ ! -f "$PASS_PATH" ]]; then
    openssl rand -base64 32 | tr -d '\n' > "$PASS_PATH"
    chmod 600 "$PASS_PATH"
fi

# Prefer macOS system LibreSSL (/usr/bin/openssl) for PKCS#12 export so macOS Keychain
# `security import` always accepts the cipher/MAC; fall back to `-legacy` on OpenSSL 3+.
P12_OPENSSL="openssl"
P12_LEGACY_FLAG=()
if [[ -x /usr/bin/openssl ]] && /usr/bin/openssl version 2>/dev/null | grep -q '^LibreSSL'; then
    P12_OPENSSL="/usr/bin/openssl"
elif openssl version 2>/dev/null | grep -qE '^OpenSSL [3-9]\.'; then
    P12_LEGACY_FLAG=(-legacy)
fi

# Bundle Apple Developer ID Certification Authority intermediate CA chain when present so
# ephemeral CI macOS keychains can always build the full trust chain to Apple Root CA.
CA_CHAIN="$WORK_DIR/ca_chain.pem"
CERTFILE_ARGS=()
if security find-certificate -a -c "Developer ID Certification Authority" -p > "$CA_CHAIN" 2>/dev/null \
    && [[ -s "$CA_CHAIN" ]]; then
    CERTFILE_ARGS=(-certfile "$CA_CHAIN")
fi

"$P12_OPENSSL" pkcs12 -export ${P12_LEGACY_FLAG[@]+"${P12_LEGACY_FLAG[@]}"} \
    -inkey "$KEY_PATH" \
    -in "$PEM_CERT" \
    ${CERTFILE_ARGS[@]+"${CERTFILE_ARGS[@]}"} \
    -out "$P12_PATH" \
    -passout "file:$PASS_PATH"
chmod 600 "$P12_PATH"

# Import into local macOS login keychain for codesign
P12_PASS="$(cat "$PASS_PATH")"
security import "$P12_PATH" \
    -k "$HOME/Library/Keychains/login.keychain-db" \
    -P "$P12_PASS" \
    -T /usr/bin/codesign \
    -T /usr/bin/security >/dev/null
unset P12_PASS

echo "Imported signing identity into login.keychain-db:"
security find-identity -v -p codesigning | grep "Developer ID Application" || true

# Store local notarytool profile if App Store Connect API Key was supplied
if [[ -n "$P8_PATH" ]]; then
    [[ -f "$P8_PATH" ]] || { echo "API key file not found: $P8_PATH" >&2; exit 1; }
    [[ -n "$KEY_ID" && -n "$ISSUER_ID" ]] || { echo "--p8 requires both --key-id and --issuer-id" >&2; exit 1; }
    xcrun notarytool store-credentials "tacet-notary" \
        --key "$P8_PATH" \
        --key-id "$KEY_ID" \
        --issuer "$ISSUER_ID" \
        --validate
    echo "Stored validated notarytool keychain profile: tacet-notary"
fi

# Upload secrets to GitHub Actions via stdin (never passing secrets on argv or echoing to stdout)
if [[ "$SYNC_GITHUB" == "1" ]]; then
    base64 -i "$P12_PATH" | tr -d '\n' | gh secret set APPLE_CERTIFICATE_P12_BASE64 --repo "$REPO"
    gh secret set APPLE_CERTIFICATE_PASSWORD --repo "$REPO" < "$PASS_PATH"
    printf '%s' "$IDENTITY_CN" | gh secret set APPLE_SIGNING_IDENTITY --repo "$REPO"
    printf '%s' "$TEAM_ID" | gh secret set APPLE_TEAM_ID --repo "$REPO"
    if [[ -n "$P8_PATH" ]]; then
        printf '%s' "$KEY_ID" | gh secret set APPLE_API_KEY_ID --repo "$REPO"
        printf '%s' "$ISSUER_ID" | gh secret set APPLE_API_ISSUER_ID --repo "$REPO"
        base64 -i "$P8_PATH" | tr -d '\n' | gh secret set APPLE_API_KEY_P8_BASE64 --repo "$REPO"
    fi
    echo "Synced Apple signing secrets to GitHub repository $REPO:"
    gh secret list --repo "$REPO"
fi
