#!/usr/bin/env bash
# Installs the app on the connected phone or emulator, opens the menu and a
# mission, and keeps pictures and logs in shots/. Fails if the game stops.
set -euo pipefail
app=io.github.atharvajshinde.sortie
own=/sdcard/Android/data/$app/files
mkdir -p shots
trap 'adb logcat -d > shots/logcat.txt; adb pull "$own" shots/own > /dev/null || true' EXIT

# start <name> <text the log must have> <seconds after it> [options of the game]
start() {
    local name=$1 text=$2 rest=$3 options=${4:-}
    adb shell am force-stop "$app"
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
    tail -n 5 "shots/$name.log"
    grep -q "$text" "shots/$name.log"
    adb shell pidof "$app" > /dev/null
}

adb install -r "$1"
start menu "loaded aircraft" 20
start flight "bombing range at" 30 "--mission 07_pair"
