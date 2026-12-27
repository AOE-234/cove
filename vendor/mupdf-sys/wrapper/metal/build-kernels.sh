#!/bin/sh
# Makes cove_kernels_metallib.h from cove_metal_kernels.metal, for Metal 2.4 on macOS 12 and later. Needs Xcode.
set -e
cd "$(dirname "$0")"
work=$(mktemp -d)
xcrun metal -std=macos-metal2.4 -mmacosx-version-min=12.0 -O3 -fmetal-math-mode=safe -fmetal-math-fp32-functions=precise \
    -c cove_metal_kernels.metal -o "$work/cove_kernels.air"
xcrun metallib "$work/cove_kernels.air" -o "$work/cove_kernels.metallib"
(cd "$work" && xxd -i cove_kernels.metallib) > cove_kernels_metallib.h
rm "$work/cove_kernels.air" "$work/cove_kernels.metallib"
rmdir "$work"
