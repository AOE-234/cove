#!/bin/bash
# Builds the program that people get, or one for trials, on a Mac set up as the README says.
#
#   packaging/windows/build.sh program|trial OUT.exe
#
# NOT_IN_PROGRAM names files, as Git's patterns, whose changes make no new program necessary:
# this looks that the program was built from none of them.
set -euo pipefail
cd "$(dirname "$0")/../.."
case $1 in
  program) export PREV_PRODUCTION=1; extra= ;;
  # With switches that take its graphics card away and make it crash. Any PREV_PRODUCTION at all, even an empty
  # one, would let it loose on the installed Cove's own settings and files.
  trial) unset PREV_PRODUCTION; extra="--features prev/trials" ;;
  *) echo "program or trial?"; exit 2 ;;
esac
out=$2
target=${CARGO_TARGET_DIR:-target}/x86_64-pc-windows-gnullvm/release
cargo build --release -p prev --locked --target x86_64-pc-windows-gnullvm $extra
# Only Windows' own folder may give it libraries: see crates/prev/build.rs.
grep -q 'DependentLoadFlags: 0x800' <<< "$(llvm-readobj --coff-load-config "$target/prev.exe")"
if [[ -n ${NOT_IN_PROGRAM:-} ]]; then
  # One file of this folder to a line, with every "folder/.." taken out.
  used=$(sed 's/\\ /?/g' "$target/prev.d" | tr ' ' '\n' | sed -E -e 's/\?/ /g' -e ':a' -e 's#/[^/]+/\.\.(/|$)#\1#' -e 'ta' \
    | grep -F "$PWD/" | cut -c $((${#PWD} + 2))- | sort -u)
  for one in crates/prev-app/src/lib.rs WHATS_NEW.md; do
    grep -qxF "$one" <<< "$used" || { echo "Cargo did not say that it read $one"; exit 1; }
  done
  set -f
  after_all=$(git -c core.quotePath=false ls-files -- $NOT_IN_PROGRAM | sort | comm -12 - <(echo "$used"))
  [[ -z $after_all ]] || { echo "part of the program after all, so not for NOT_IN_PROGRAM: $after_all"; exit 1; }
fi
mkdir -p "$(dirname "$out")"
cp "$target/prev.exe" "$out"
ls -l "$out"
