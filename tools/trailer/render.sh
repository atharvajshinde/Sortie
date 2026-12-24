#!/usr/bin/env bash
# Builds the game with the trailer's director, records every shot and cuts them to the music.
#   SIZE=1920x1080 FPS=60 TIER=high JOBS=2 bash tools/trailer/render.sh OUT_DIR
# It works on a copy of the sources in OUT_DIR/game, so the checkout stays as it is. Shots that are done are not made again.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd)
mkdir -p "${1:?folder for the output}"; out=$(cd "$1" && pwd)
export SIZE=${SIZE:-1920x1080} FPS=${FPS:-60} TIER=${TIER:-high} JOBS=${JOBS:-2}
W=${SIZE%x*}; export SHOT_SIZE=${W}x$(( (W * 10 / 24 + 1) / 2 * 2 )) out here
key="$SIZE-$FPS-$TIER"; export shots="$out/shots-$key"; mkdir -p "$shots" "$out/home"

if [[ ! -d $out/game ]]; then
    rm -rf "$out/game.part"; mkdir "$out/game.part"
    git -C "$root" archive "$(cat "$here/base")" | tar -x -C "$out/game.part"
    patch -s -p1 -d "$out/game.part" < "$here/director.patch"
    mv "$out/game.part" "$out/game"
fi
(cd "$out/game" && CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$out/target} cargo build --release -p sortie-app)
export bin=${CARGO_TARGET_DIR:-$out/target}/release/sortie

record() {
    local n=$1 dir=$shots/$1 more=()
    [[ -f $dir/done ]] && { echo "$n: done before"; return; }
    rm -rf "$dir"; mkdir -p "$dir"
    export SDL_VIDEODRIVER=offscreen SDL_AUDIODRIVER=bogus HOME=$out/home XDG_CONFIG_HOME=$out/home/.config RECORD_FPS=$FPS
    if [[ -f $here/shots/$n.cine ]]; then
        export CINE=$here/shots/$n.cine
    else # The airshow's last figure, up to just before it ends.
        export SHOW_FROM=57.2 NOBARS=1; more=(--frames $((FPS * 53 / 10)))
    fi
    local t=$SECONDS args; read -ra args < "$here/shots/$n.args"
    # The jets beside the leader have no motion of their own to blur by.
    local blur=full; [[ $n == 18_five ]] && blur=off
    (cd "$out/game" && "$bin" --size "$SHOT_SIZE" --render-scale 1 --tier "$TIER" --no-vsync --fps-limit 1000 --motion-blur $blur \
        --air-effects vivid "${args[@]}" --record "$dir" "${more[@]}") > "$dir.log" 2>&1 || { tail -5 "$dir.log"; echo "$n FAILED"; return 1; }
    touch "$dir/done"
    echo "$n: $(find "$dir" -name '*.png' | wc -l) pictures in $((SECONDS - t)) s, on $(grep -ao 'quality tier.*' "$dir.log" | head -1 | sed 's/.* on //')"
}
export -f record
for a in "$here"/shots/*.args; do basename "$a" .args; done | xargs -P "$JOBS" -I{} bash -euo pipefail -c 'record {}'

python3 "$here/music.py" "$out/music.wav"
python3 "$here/compose.py" "$shots" "$out/music.wav" "$out/sortie-trailer-$key.mp4" --size "$SIZE" --fps "$FPS" \
    --fonts "$root/data/fonts/src" --logo "$here/logo.png"
echo "$out/sortie-trailer-$key.mp4"
