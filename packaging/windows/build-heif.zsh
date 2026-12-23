#!/bin/zsh
# Builds the photo libraries Cove for Windows links in: libheif with
# libde265 (reads HEIC), aom (reads AVIF) and kvazaar (writes HEIC).
# Windows itself reads HEIC only with an extension sold in its store.
#
#   packaging/windows/build-heif.zsh OUT
#
# Runs on a Mac with cmake, ninja and llvm-mingw's compilers on the PATH.
# Leaves OUT/lib/*.a and the licences.
set -eu -o pipefail

out="$(mkdir -p "$1" && cd "$1" && pwd)"
host=x86_64-w64-mingw32

libheif=1.23.7
libheif_sha=f7483e818503ea6224c8863e4a56ac02c7089021a98472c811c12aa19faf2475
libde265=1.1.3
libde265_sha=554228bd17788c99a7e63b37ab5634722190e6e2bf60c1dcb01cef328e133905
aom=3.15.1
aom_sha=8ca0c52746174603500f0adb6f2a215d69c9ca2aab2acb3caa06fb791d8d01bf
kvazaar=2.3.2
kvazaar_sha=b95d2e20f2b0d8d7ed320055740be2e7a730abe28b153b5a788cfca371cc38b2
nasm=2.16.03
nasm_sha=1412a1c760bbd05db026b6c0d1657affd6631cd0a63cddb6f73cc6d4aa616148

versions="$libheif $libde265 $aom $kvazaar"
if [[ "$(cat "$out/versions" 2>/dev/null)" == "$versions" ]]; then
  print "already built: $versions"
  exit 0
fi

# aom's build cannot take a path with spaces.
work="$(mktemp -d /private/tmp/cove-heif.XXXXXX)"
trap 'result=$?; rm -rf "$work"; exit $result' EXIT
prefix="$work/prefix"
mkdir -p "$prefix/lib"

fetch() {
  local file="$work/${1:t}"
  curl -fsSL -o "$file" "$1"
  print "$2  $file" | shasum -a 256 -c --quiet
  tar -xf "$file" -C "$work"
}
fetch https://storage.googleapis.com/aom-releases/libaom-$aom.tar.gz $aom_sha &
fetch https://github.com/strukturag/libde265/releases/download/v$libde265/libde265-$libde265.tar.gz $libde265_sha &
fetch https://github.com/strukturag/libheif/releases/download/v$libheif/libheif-$libheif.tar.gz $libheif_sha &
fetch https://github.com/ultravideo/kvazaar/releases/download/v$kvazaar/kvazaar-$kvazaar.tar.gz $kvazaar_sha &
wait

# aom and kvazaar have parts written in x86 assembly.
if ! command -v nasm >/dev/null; then
  fetch https://www.nasm.us/pub/nasm/releasebuilds/$nasm/nasm-$nasm.tar.xz $nasm_sha
  (cd "$work/nasm-$nasm" && CC=/usr/bin/clang ./configure -q && make -s -j8 nasm)
  export PATH="$work/nasm-$nasm:$PATH"
fi

common=(
  -G Ninja -Wno-dev
  -DCMAKE_BUILD_TYPE=Release
  -DCMAKE_SYSTEM_NAME=Windows -DCMAKE_SYSTEM_PROCESSOR=x86_64
  -DCMAKE_C_COMPILER=$host-clang -DCMAKE_CXX_COMPILER=$host-clang++ -DCMAKE_RC_COMPILER=$host-windres
  -DCMAKE_AR="$(command -v llvm-ar)" -DCMAKE_RANLIB="$(command -v llvm-ranlib)"
  -DCMAKE_FIND_ROOT_PATH="$prefix" -DCMAKE_FIND_ROOT_PATH_MODE_LIBRARY=ONLY
  -DCMAKE_FIND_ROOT_PATH_MODE_INCLUDE=ONLY -DCMAKE_FIND_ROOT_PATH_MODE_PACKAGE=ONLY
  -DCMAKE_INSTALL_PREFIX="$prefix" -DCMAKE_PREFIX_PATH="$prefix"
  -DBUILD_SHARED_LIBS=OFF
)
# Every function in a section of its own, so the linker keeps only what is used.
lean="-ffunction-sections -fdata-sections -march=x86-64-v2"
common+=(-DCMAKE_C_FLAGS="$lean" -DCMAKE_CXX_FLAGS="$lean -DLIBDE265_STATIC_BUILD -DLIBHEIF_STATIC_BUILD -DKVZ_STATIC_LIB")
export PKG_CONFIG_LIBDIR="$prefix/lib/pkgconfig"

build() {
  local name="$1" source="$2"
  shift 2
  cmake -S "$source" -B "$work/build-$name" "${common[@]}" "$@"
  cmake --build "$work/build-$name"
  cmake --install "$work/build-$name"
}

build aom "$work/libaom-$aom" -DAOM_TARGET_CPU=x86_64 -DCONFIG_AV1_ENCODER=0 \
  -DENABLE_DOCS=0 -DENABLE_EXAMPLES=0 -DENABLE_TESTS=0 -DENABLE_TOOLS=0 &
aom_job=$!
build de265 "$work/libde265-$libde265" -DENABLE_DECODER=OFF -DENABLE_ENCODER=OFF -DENABLE_SDL=OFF &
de265_job=$!
(
  cd "$work/kvazaar-$kvazaar"
  CC=$host-clang AR=llvm-ar RANLIB=llvm-ranlib CFLAGS="-O2 $lean -DKVZ_STATIC_LIB" \
    ./configure -q --host=$host --prefix="$prefix" --disable-shared --enable-static
  make -s -j8 -C src libkvazaar.la
  cp src/.libs/libkvazaar.(a|lib)([1]) "$prefix/lib/libkvazaar.a"
  mkdir -p "$prefix/include" "$prefix/lib/pkgconfig"
  cp src/kvazaar.h "$prefix/include"
  cp src/kvazaar.pc "$prefix/lib/pkgconfig"
) &
kvazaar_job=$!
for job in $aom_job $de265_job $kvazaar_job; do wait $job; done

build heif "$work/libheif-$libheif" -DENABLE_PLUGIN_LOADING=OFF \
  -DWITH_LIBDE265=ON -DWITH_AOM_DECODER=ON -DWITH_KVAZAAR=ON -DWITH_KVAZAAR_PLUGIN=OFF \
  -DWITH_AOM_ENCODER=OFF -DWITH_X265=OFF -DWITH_X264=OFF -DWITH_OpenH264_DECODER=OFF \
  -DWITH_LIBSHARPYUV=OFF -DWITH_EXAMPLES=OFF -DWITH_GDK_PIXBUF=OFF \
  -DBUILD_TESTING=OFF -DBUILD_DOCUMENTATION=OFF

mkdir -p "$out/lib" "$out/licences"
for name in heif de265 aom kvazaar; do
  found=("$prefix"/lib/(lib|)$name.a(N))
  cp "$found[1]" "$out/lib/lib$name.a"
done
cp "$work/libheif-$libheif/COPYING" "$out/licences/libheif.txt"
cp "$work/libde265-$libde265/COPYING" "$out/licences/libde265.txt"
cp "$work/libaom-$aom/LICENSE" "$out/licences/aom.txt"
cp "$work/libaom-$aom/PATENTS" "$out/licences/aom-patents.txt"
cp "$work/kvazaar-$kvazaar/LICENSE" "$out/licences/kvazaar.txt"
print -r -- "$versions" > "$out/versions"
ls -l "$out/lib"
