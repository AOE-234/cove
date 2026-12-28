#!/bin/bash
# Builds Cove.app on macOS: the release binary, its icon, and an
# Info.plist that declares the files Cove opens, so Finder offers it in
# Open With and hands it files through the app delegate. The app is
# signed ad hoc, which Apple Silicon needs to run it at all, unless
# given a Developer ID.
#
#   packaging/macos/bundle.sh [--arch arm64|x86_64] [--dmg] [--out DIR]
#
# The app is for Apple Silicon (arm64) or Intel Macs (x86_64), this
# Mac's kind by default; for the other kind it is cross-compiled, with
# the Rust target added (rustup target add x86_64-apple-darwin).
#
# PREV_PRODUCTION=1 makes a release build, as in CI; without it the app
# is the development build, with its own settings and data.
#
# PREV_SIGN_IDENTITY signs the app and the
# disk image with that identity, the hardened runtime and a secure
# timestamp, as notarization asks, from the keychain PREV_SIGN_KEYCHAIN
# when given, unlocked with PREV_SIGN_KEYCHAIN_PASSWORD.
# PREV_NOTARY_KEY, an App Store Connect API key's .p8 file, with
# PREV_NOTARY_KEY_ID and PREV_NOTARY_ISSUER, has the app and the disk
# image notarized and their tickets stapled to them.
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
target=${CARGO_TARGET_DIR:-$root/target}
export CARGO_TARGET_DIR="$target"
out="$target/macos"
arch=$(uname -m)
dmg=false
while [ $# -gt 0 ]; do
    case "$1" in
        --arch) arch=$2; shift ;;
        --dmg) dmg=true ;;
        --out) out=$2; shift ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done
case $arch in
    arm64) triple=aarch64-apple-darwin ;;
    x86_64) triple=x86_64-apple-darwin ;;
    *) echo "unknown architecture: $arch" >&2; exit 2 ;;
esac

network_usage=$(cat "$root/packaging/macos/local-network.txt")
read -r version build _ < "$root/crates/prev/COVE_VERSION"
if [ -n "${PREV_PRODUCTION:-}" ]; then
    name=Cove; id=io.github.aoe234.cove
else
    name=Cove-dev; id=io.github.aoe234.cove.dev
fi

# bindgen, for MuPDF's bindings, needs libclang: the Command Line Tools'
# or Xcode's.
if [ -z "${LIBCLANG_PATH:-}" ]; then
    developer=$(xcode-select -p)
    for dir in "$developer/usr/lib" "$developer/Toolchains/XcodeDefault.xctoolchain/usr/lib"; do
        if [ -e "$dir/libclang.dylib" ]; then
            export LIBCLANG_PATH=$dir
            break
        fi
    done
fi
# Strip build-host paths from binaries so public release artifacts stay reproducible and private.
export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }--remap-path-prefix=$root=/cove --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=${RUSTUP_HOME:-$HOME/.rustup}=/rustup --remap-path-prefix=$HOME=/home"
export CFLAGS="${CFLAGS:+$CFLAGS }-ffile-prefix-map=$root=/cove -ffile-prefix-map=${CARGO_HOME:-$HOME/.cargo}=/cargo -ffile-prefix-map=$HOME=/home"
features=()
kind=local
if [[ ${COVE_PUBLIC_UPDATES:-} == 1 ]]; then
    [[ ${PREV_PRODUCTION:-} == 1 && "$arch" == arm64 && -n ${COVE_UPDATE_KEYS:-} ]]
    features=(--features public-updates)
    kind=public
fi
if [ "$arch" = "$(uname -m)" ]; then
    cargo build --release --locked -p prev ${features[@]+"${features[@]}"} --manifest-path "$root/Cargo.toml"
    binary="$target/release/prev"
else
    cargo build --release --locked -p prev ${features[@]+"${features[@]}"} --manifest-path "$root/Cargo.toml" --target "$triple"
    binary="$target/$triple/release/prev"
fi

app="$out/$name.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/prev"

icons="$root/packaging/macos/icon"
cp "$icons/Assets.car" "$app/Contents/Resources/"
cp "$icons/Cove.icns" "$app/Contents/Resources/"

cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CoveBuildKind</key><string>$kind</string>
    <key>CFBundleName</key><string>$name</string>
    <key>CFBundleDisplayName</key><string>$name</string>
    <key>CFBundleIdentifier</key><string>$id</string>
    <key>CFBundleExecutable</key><string>prev</string>
    <key>CFBundleIconFile</key><string>Cove</string>
    <key>CFBundleIconName</key><string>AppIcon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$build</string>
    <key>LSMinimumSystemVersion</key><string>26.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSHumanReadableCopyright</key><string>AGPL-3.0-or-later</string>
    <key>NSLocalNetworkUsageDescription</key><string></string>
    <!-- An Assistant server on the reader's own network has no certificate. -->
    <key>NSAppTransportSecurity</key>
    <dict><key>NSAllowsLocalNetworking</key><true/></dict>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key><string>PDF document</string>
            <key>CFBundleTypeRole</key><string>Editor</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key><array><string>com.adobe.pdf</string></array>
        </dict>
        <dict>
            <key>CFBundleTypeName</key><string>Image</string>
            <key>CFBundleTypeRole</key><string>Editor</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>public.png</string>
                <string>public.jpeg</string>
                <string>com.compuserve.gif</string>
                <string>org.webmproject.webp</string>
                <string>public.avif</string>
                <string>public.heic</string>
                <string>public.heif</string>
                <string>public.heics</string>
                <string>public.tiff</string>
                <string>com.microsoft.bmp</string>
                <string>com.microsoft.ico</string>
                <string>public.jpeg-2000</string>
                <string>public.camera-raw-image</string>
                <string>public.svg-image</string>
            </array>
        </dict>
        <dict>
            <key>CFBundleTypeName</key><string>Markdown document</string>
            <key>CFBundleTypeRole</key><string>Editor</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key><array><string>net.daringfireball.markdown</string></array>
        </dict>
    </array>
    <key>UTImportedTypeDeclarations</key>
    <array>
        <dict>
            <key>UTTypeIdentifier</key><string>net.daringfireball.markdown</string>
            <key>UTTypeDescription</key><string>Markdown document</string>
            <key>UTTypeConformsTo</key><array><string>public.plain-text</string></array>
            <key>UTTypeTagSpecification</key>
            <dict>
                <key>public.filename-extension</key>
                <array>
                    <string>md</string><string>markdown</string>
                    <string>mdown</string><string>mkd</string><string>mkdn</string>
                </array>
            </dict>
        </dict>
    </array>
</dict>
</plist>
EOF
plutil -replace NSLocalNetworkUsageDescription -string "$network_usage" "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist" >/dev/null

licenses="$app/Contents/Resources/licenses"
mkdir -p "$licenses"
cp "$root/LICENSE" "$licenses/LICENSE-COVE-AGPL-3.0.txt"
cp "$root/docs/THIRD-PARTY.md" "$licenses/THIRD-PARTY.md"
# The exact license texts of the fonts and icons inside the program.
fonts="$root/crates/prev/assets/fonts"
cp "$fonts/OFL.txt" "$licenses/OFL-RobotoFlex.txt"
cp "$fonts/OFL-DancingScript.txt" "$fonts/LICENSE-MaterialSymbols.txt" "$licenses/"
cp "$root/packaging/licenses/"*.txt "$licenses/"
cp "$root/vendor/scramble-ui/vendor/iced_graphics/LICENSE" "$licenses/LICENSE-iced-MIT.txt"
# The notices and terms of the libraries in vendor/, as they stand there.
while read -r file text; do
    cp "$root/vendor/$file" "$licenses/$text.txt"
done <<'EOF'
mupdf-sys/mupdf/COPYING LICENSE-MuPDF-AGPL-3.0
mupdf-sys/mupdf/thirdparty/freetype/LICENSE.TXT LICENSE-FreeType
mupdf-sys/mupdf/thirdparty/freetype/docs/FTL.TXT LICENSE-FreeType-FTL
mupdf-sys/mupdf/thirdparty/gumbo-parser/COPYING LICENSE-gumbo-parser-Apache-2.0
mupdf-sys/mupdf/thirdparty/harfbuzz/COPYING LICENSE-HarfBuzz
mupdf-sys/mupdf/thirdparty/harfbuzz/src/ms-use/COPYING LICENSE-HarfBuzz-Microsoft-MIT
mupdf-sys/mupdf/thirdparty/jbig2dec/LICENSE LICENSE-jbig2dec
mupdf-sys/mupdf/thirdparty/lcms2/LICENSE LICENSE-LittleCMS-MIT
mupdf-sys/mupdf/thirdparty/libjpeg-turbo/LICENSE.md LICENSE-libjpeg-turbo
mupdf-sys/mupdf/thirdparty/libjpeg-turbo/README.ijg README-IJG
mupdf-sys/mupdf/thirdparty/mujs/COPYING LICENSE-MuJS-ISC
mupdf-sys/mupdf/thirdparty/openjpeg/LICENSE LICENSE-OpenJPEG-BSD-2-Clause
mupdf-sys/mupdf/thirdparty/zlib/LICENSE LICENSE-zlib
cosmic-text/LICENSE-MIT LICENSE-cosmic-text-MIT
resvg/LICENSE-MIT LICENSE-resvg-usvg-MIT
scramble-ui/LICENSE-MIT LICENSE-scramble-ui-MIT
simplecss/LICENSE-MIT LICENSE-simplecss-MIT
winit/LICENSE LICENSE-winit-Apache-2.0
EOF

# Extended attributes would break the signature's seal.
xattr -cr "$app"
identity=${PREV_SIGN_IDENTITY:--}
sign=(--force --sign "$identity")
if [[ "$identity" == 'Cove Release Signing' ]]; then
    sign+=(--timestamp=none)
elif [ "$identity" != - ]; then
    sign+=(--options runtime --timestamp)
fi
if [ -n "${PREV_SIGN_KEYCHAIN:-}" ]; then
    security unlock-keychain -p "${PREV_SIGN_KEYCHAIN_PASSWORD:-}" "$PREV_SIGN_KEYCHAIN"
    sign+=(--keychain "$PREV_SIGN_KEYCHAIN")
fi
codesign "${sign[@]}" "$app"
codesign --verify --strict --deep "$app"

# Submits $1 for notarization and staples the ticket to $2.
notarize() {
    local result status submission attempt staple
    result=$(xcrun notarytool submit "$1" "${notary[@]}" --wait --output-format json) || true
    status=$(plutil -extract status raw -o - - <<<"$result" 2>/dev/null || echo none)
    if [ "$status" != Accepted ]; then
        echo "notarization of $1: $status" >&2
        echo "$result" >&2
        submission=$(plutil -extract id raw -o - - <<<"$result" 2>/dev/null || true)
        if [ -n "$submission" ]; then
            xcrun notarytool log "$submission" "${notary[@]}" >&2 || true
        fi
        exit 1
    fi
    # The ticket can take a moment to reach Apple's servers after the
    # submission is accepted, so stapling is tried again before failing.
    for attempt in 1 2 3 4 5; do
        if staple=$(xcrun stapler staple "$2" 2>&1); then
            return
        fi
        if [ "$attempt" = 5 ]; then
            echo "$staple" >&2
            exit 1
        fi
        sleep 30
    done
}

cleanup_dirs=()
trap 'rm -rf -- ${cleanup_dirs[@]+"${cleanup_dirs[@]}"}' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP
if [ -n "${PREV_NOTARY_KEY:-}" ]; then
    notary=(--key "$PREV_NOTARY_KEY" --key-id "${PREV_NOTARY_KEY_ID:?}"
        --issuer "${PREV_NOTARY_ISSUER:?}")
    # The app on its own first, so its ticket goes with it out of the
    # disk image and it opens without asking Apple's servers.
    archive_dir=$(mktemp -d "${TMPDIR:-/private/tmp}/cove-notary.XXXXXX")
    cleanup_dirs+=("$archive_dir")
    archive="$archive_dir/Cove.zip"
    ditto -c -k --keepParent "$app" "$archive"
    notarize "$archive" "$app"
fi
echo "$app"

if $dmg; then
    stage=$(mktemp -d "${TMPDIR:-/private/tmp}/cove-image.XXXXXX")
    cleanup_dirs+=("$stage")
    cp -R "$app" "$stage/"
    ln -s /Applications "$stage/Applications"
    image="$out/$name-$version-$arch.dmg"
    rm -f "$image"
    hdiutil create -volname "$name" -srcfolder "$stage" -ov -format UDZO "$image" >/dev/null
    image_sign=(--force --sign "$identity")
    if [[ "$identity" == 'Cove Release Signing' ]]; then
        image_sign+=(--timestamp=none)
    elif [ "$identity" != - ]; then
        image_sign+=(--timestamp)
    fi
    if [ -n "${PREV_SIGN_KEYCHAIN:-}" ]; then
        image_sign+=(--keychain "$PREV_SIGN_KEYCHAIN")
    fi
    codesign "${image_sign[@]}" "$image"
    if [ -n "${PREV_NOTARY_KEY:-}" ]; then
        notarize "$image" "$image"
    fi
    echo "$image"
fi
