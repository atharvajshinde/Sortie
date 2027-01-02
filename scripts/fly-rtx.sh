#!/bin/sh
# Linux laptop profile. PRIME offload keeps the desktop on the integrated GPU.
set -eu
cd "$(dirname "$0")/.."
export __NV_PRIME_RENDER_OFFLOAD=1 __GLX_VENDOR_LIBRARY_NAME=nvidia
if [ -n "${DISPLAY:-}" ]; then export SDL_VIDEODRIVER="${SDL_VIDEODRIVER:-x11}"; fi
export SORTIE_RTX="${SORTIE_RTX:-1}" SORTIE_DLSS="${SORTIE_DLSS:-1}"
exec ./target/release/sortie --fullscreen --size 1920x1080 --no-vsync \
    --fps-limit 144 --tier high --render-scale 1 --motion-blur off --cinema off "$@"
