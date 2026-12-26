#!/usr/bin/env bash
# Installs the app on the connected phone or emulator, opens the menu and a
# mission, and keeps pictures and logs in shots/. Fails if the game stops.
set -euo pipefail
app=io.github.atharvajshinde.sortie
own=/sdcard/Android/data/$app/files
mkdir -p shots
# An emulator that has stopped would keep adb waiting for ever.
adb() { command timeout 90 adb "$@"; }

# What a person needs who can read the job's log but not fetch its files.
finish() {
    adb logcat -d > shots/logcat.txt
    echo "--- the phone's log"
    grep -E ' (Sortie|SDL|SDL/APP|AndroidRuntime|DEBUG|linker) *:' shots/logcat.txt | tail -n 80 | cut -c1-240
    for f in shots/*.png; do
        convert "$f" -resize 960x -quality 60 "${f%.png}.jpg" && echo "PICTURE $f $(base64 -w0 "${f%.png}.jpg")"
    done
}
trap finish EXIT

# start <name> <text the log must have> <seconds after it> [options of the game]
start() {
    local name=$1 text=$2 rest=$3 options=${4:-}
    echo "--- starting: $name $(date +%T)"
    adb shell am force-stop "$app"
    sleep 3
    adb shell rm -f "$own/log.txt"
    adb shell "am start -W -n $app/.SortieActivity --es args '$options'"
    for _ in $(seq 60); do
        sleep 3
        if adb shell cat "$own/log.txt" 2> /dev/null | grep -q "$text"; then
            break
        fi
    done
    sleep "$rest"
    adb exec-out screencap -p > "shots/$name.png"
    adb shell cat "$own/log.txt" > "shots/$name.log" || true
    echo "--- the game's log: $name"
    tail -n 30 "shots/$name.log" | cut -c1-240
    grep -q "$text" "shots/$name.log"
    adb shell pidof "$app" > /dev/null
}

adb install -r "$1"
start menu "loaded aircraft" 20
start flight "bombing range at" 30 "--mission 07_pair --camera chase"

# Fingers: the stick to the right for some seconds, then the row of rarer
# buttons, then the back key, which opens the pause page.
size=$(adb shell wm size | grep -oE '[0-9]+x[0-9]+' | tail -1)
h=${size%x*} w=${size#*x}
adb shell input swipe $((w / 6)) $((h * 3 / 4)) $((w / 4)) $((h * 3 / 4)) 6000 &
sleep 4
adb exec-out screencap -p > shots/stick.png
wait $!
adb shell input keyevent BACK
sleep 6
adb exec-out screencap -p > shots/pause.png
adb shell pidof "$app" > /dev/null
