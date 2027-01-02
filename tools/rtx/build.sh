#!/bin/sh
set -eu
cd "$(dirname "$0")"
: "${OPTIX_INCLUDE:?Set OPTIX_INCLUDE to the OptiX SDK include directory}"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
nvcc -std=c++17 -I"$OPTIX_INCLUDE" --ptx shadow.cu -o "$tmp/shadow.ptx"
{
    echo 'static const char ptx[] = R"ptx('
    cat "$tmp/shadow.ptx"
    echo ')ptx";'
} > "$tmp/ptx.h"
mkdir -p ../../target/release
nvcc -std=c++17 -O3 -arch=all-major -I"$OPTIX_INCLUDE" -I"$tmp" bake.cu -ldl -o ../../target/release/sortie-rtx
