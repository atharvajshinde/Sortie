# Sortie developer tasks. `just --list` shows them all.
#
# Reference renderer for screenshots and benchmarks is Mesa llvmpipe
# (LIBGL_ALWAYS_SOFTWARE=1) through SDL's offscreen video driver, which needs
# no display or GPU, so `shots` and `bench` also run in CI.

set shell := ["bash", "-euo", "pipefail", "-c"]

headless := "SDL_VIDEODRIVER=offscreen LIBGL_ALWAYS_SOFTWARE=1"
sortie := "./target/release/sortie"
tools := "./target/release/sortie-tools"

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

# Reference screenshots on llvmpipe: every verification scene through the
# desktop GL and GLES paths (sortie-tools, offscreen target), plus a live
# 1080p frame from the game binary with the profiler, into target/shots/.
shots:
    cargo build --release -p sortie-app -p sortie-tools
    {{headless}} {{tools}} shots --gl desktop --out target/shots/llvmpipe-gl
    {{headless}} {{tools}} shots --gl es --out target/shots/llvmpipe-gles
    {{headless}} {{sortie}} --gl desktop --size 1920x1080 --time 2 --profiler --screenshot target/shots/game-llvmpipe-1080p.png

# Contact sheets of the sky on every tier (llvmpipe), into target/sky/.
sky:
    cargo build --release -p sortie-tools
    for tier in potato medium high; do \
        {{headless}} {{tools}} sky-views --size 320x180 --tier $tier --out target/sky; \
    done

# Compare every scene with tests/golden/ on llvmpipe (GL and GLES).
golden:
    cargo build --release -p sortie-tools
    {{headless}} {{tools}} golden --gl desktop --out target/golden/gl
    {{headless}} {{tools}} golden --gl es --out target/golden/gles

# Re-render the golden images after an intentional visual change. Look at
# them (and the diff against the old ones) before committing.
golden-update:
    cargo build --release -p sortie-tools
    {{headless}} {{tools}} golden --gl desktop --update

# Frame-cost benchmark (glFinish per frame, vsync off): llvmpipe GL and GLES,
# plus the default hardware driver when a display is available.
bench frames="300" scene="terrain" tier="potato":
    cargo build --release -p sortie-app
    {{headless}} {{sortie}} --scene {{scene}} --tier {{tier}} --gl desktop --no-vsync --bench --frames {{frames}} 2>/dev/null
    {{headless}} {{sortie}} --scene {{scene}} --tier {{tier}} --gl es --no-vsync --bench --frames {{frames}} 2>/dev/null
    if [[ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]]; then \
        {{sortie}} --scene {{scene}} --tier {{tier}} --no-vsync --bench --frames {{frames}} 2>/dev/null; \
    else \
        echo "bench: no display, skipping hardware run"; \
    fi

# Run the game.
run *args:
    cargo run --release -p sortie-app -- {{args}}

# Build the website into target/site/.
site:
    bash scripts/build_site.sh target/site
