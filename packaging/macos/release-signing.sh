# Sourced by .github/workflows/release.yml. Puts the release certificate in a
# temporary keychain and proves codesign can use it. A practice run has no
# access to the real certificate, so it makes a throwaway one with the same
# name and takes the same path.
if [[ "${GITHUB_ACTIONS:-}" != true ]]; then
    echo 'This changes the keychain search list. It only runs on GitHub.' >&2
    exit 1
fi
export PREV_SIGN_IDENTITY='Cove Release Signing'
export PREV_SIGN_KEYCHAIN="$RUNNER_TEMP/cove.keychain-db"
export PREV_SIGN_KEYCHAIN_PASSWORD="$(openssl rand -hex 32)"
signing=$(mktemp -d "$RUNNER_TEMP/signing.XXXXXX")
trap 'security delete-keychain "$PREV_SIGN_KEYCHAIN"; rm -rf "$signing"' EXIT

if [[ "$GITHUB_REF" == refs/tags/* ]]; then
    : "${CERTIFICATE:?the release certificate is missing}" "${PASSWORD:?its password is missing}"
    printf '%s' "$CERTIFICATE" | base64 -D > "$signing/signing.p12"
else
    PASSWORD=practice
    printf '%s\n' '[req]' 'distinguished_name=name' 'x509_extensions=use' 'prompt=no' \
        '[name]' "CN=$PREV_SIGN_IDENTITY" '[use]' 'basicConstraints=critical,CA:FALSE' \
        'keyUsage=critical,digitalSignature' 'extendedKeyUsage=critical,codeSigning' > "$signing/practice.cnf"
    /usr/bin/openssl req -x509 -newkey rsa:3072 -nodes -days 2 -config "$signing/practice.cnf" \
        -keyout "$signing/key.pem" -out "$signing/cert.pem" 2>/dev/null
    /usr/bin/openssl pkcs12 -export -inkey "$signing/key.pem" -in "$signing/cert.pem" \
        -name "$PREV_SIGN_IDENTITY" -passout "pass:$PASSWORD" -out "$signing/signing.p12"
fi

security create-keychain -p "$PREV_SIGN_KEYCHAIN_PASSWORD" "$PREV_SIGN_KEYCHAIN"
security unlock-keychain -p "$PREV_SIGN_KEYCHAIN_PASSWORD" "$PREV_SIGN_KEYCHAIN"
security import "$signing/signing.p12" -k "$PREV_SIGN_KEYCHAIN" -P "$PASSWORD" -T /usr/bin/codesign
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$PREV_SIGN_KEYCHAIN_PASSWORD" "$PREV_SIGN_KEYCHAIN" >/dev/null
unset CERTIFICATE PASSWORD

# GitHub's macOS 26 reported "no identity found" with codesign --keychain
# alone, so the keychain also joins the search list.
keychains=("$PREV_SIGN_KEYCHAIN")
while IFS= read -r line; do
    line="${line#*\"}"
    keychains+=("${line%\"*}")
done < <(security list-keychains -d user)
security list-keychains -d user -s "${keychains[@]}"

cp /usr/bin/true "$signing/probe"
if ! codesign --force --sign "$PREV_SIGN_IDENTITY" --keychain "$PREV_SIGN_KEYCHAIN" --timestamp=none "$signing/probe"; then
    security find-identity -p codesigning "$PREV_SIGN_KEYCHAIN" >&2
    exit 1
fi
codesign --verify --strict "$signing/probe"
signer=$(security find-certificate -c "$PREV_SIGN_IDENTITY" -p "$PREV_SIGN_KEYCHAIN" | openssl x509 -outform DER | shasum -a 256 | cut -d' ' -f1)
