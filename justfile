# Sortie developer tasks. `just --list` shows them all.
#
# Reference renderer for screenshots and benchmarks is Mesa llvmpipe
# (LIBGL_ALWAYS_SOFTWARE=1) through SDL's offscreen video driver, which needs
# no display or GPU, so `shots` and `bench` also run in CI.

set shell := ["bash", "-euo", "pipefail", "-c"]

headless := "SDL_VIDEODRIVER=offscreen LIBGL_ALWAYS_SOFTWARE=1"
sortie := "./target/release/sortie"

default:
    @just --list

# Build every crate (release profile).
build:
    cargo build --workspace --release

# Run the whole test suite.
test:
    cargo test --workspace

# Formatting, clippy with warnings as errors, and dependency policy.
lint:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo deny check

# Reference screenshots on llvmpipe, desktop GL and GLES paths, into target/shots/.
shots:
    cargo build --release -p sortie-app
    mkdir -p target/shots
    {{headless}} {{sortie}} --gl desktop --frames 60 --screenshot target/shots/sky-llvmpipe-gl.png
    {{headless}} {{sortie}} --gl es --frames 60 --screenshot target/shots/sky-llvmpipe-gles.png
    {{headless}} {{sortie}} --gl desktop --size 1920x1080 --frames 60 --screenshot target/shots/sky-llvmpipe-gl-1080p.png

# Frame-cost benchmark (glFinish per frame, vsync off): llvmpipe GL and GLES,
# plus the default hardware driver when a display is available.
bench frames="600":
    cargo build --release -p sortie-app
    {{headless}} {{sortie}} --gl desktop --no-vsync --bench --frames {{frames}} 2>/dev/null
    {{headless}} {{sortie}} --gl es --no-vsync --bench --frames {{frames}} 2>/dev/null
    if [[ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]]; then \
        {{sortie}} --no-vsync --bench --frames {{frames}} 2>/dev/null; \
    else \
        echo "bench: no display, skipping hardware run"; \
    fi

# Run the game.
run *args:
    cargo run --release -p sortie-app -- {{args}}
