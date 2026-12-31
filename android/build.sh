#!/usr/bin/env bash
# Builds the Android app into target/android/.
# Usage: android/build.sh [arm64-v8a|x86_64] [full|low]
# arm64-v8a is what phones have, x86_64 is for the emulator. "low" leaves out the
# files of the quality levels Medium and High, which are more than half of the app.
#
# Needs ANDROID_HOME (platform and build-tools), ANDROID_NDK_HOME, a JDK, zip,
# cargo-ndk, and Rust's target for the processor.
set -euo pipefail
cd "$(dirname "$(dirname "$(readlink -f "$0")")")"

abi=${1:-arm64-v8a}
case $abi in
    arm64-v8a) target=aarch64-linux-android libs=aarch64-linux-android ;;
    x86_64) target=x86_64-linux-android libs=x86_64-linux-android ;;
    *) echo "unknown processor type $abi" >&2; exit 2 ;;
esac
files=${2:-full}
min_sdk=26
tools=$(find "$ANDROID_HOME/build-tools" -mindepth 1 -maxdepth 1 | sort -V | tail -1)
platform=$(find "$ANDROID_HOME/platforms" -maxdepth 1 -name 'android-[0-9][0-9]' | sort -V | tail -1)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
code=$(git rev-list --count HEAD)
work=$PWD/target/android/$abi
out=$PWD/target/android/sortie-$version-android-$abi-$files.apk
rm -rf "$work" && mkdir -p "$work"/{lib/"$abi",classes,dex,java}

# Pages of 16 KB, which new phones have.
export RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-Wl,-z,max-page-size=16384"
cargo ndk -t "$abi" -P "$min_sdk" build --release --locked -p sortie-android
cp "target/$target/release/libmain.so" "$work/lib/$abi/"
sdl=$(find "target/$target/release/build" -path '*sdl2-sys*/out/lib/libSDL2.so' -printf '%T@ %p\n' | sort -n | tail -1 | cut -d' ' -f2-)
cp "$sdl" "$work/lib/$abi/"
prebuilt=$(echo "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*)
cp "$prebuilt/sysroot/usr/lib/$libs/libc++_shared.so" "$work/lib/$abi/"
"$prebuilt/bin/llvm-strip" "$work/lib/$abi/"*.so

# SDL's Java side comes from the same crate as the library.
sdl_src=$(cargo metadata --format-version 1 --locked | python3 -c '
import json, os, sys
print(next(os.path.dirname(p["manifest_path"]) for p in json.load(sys.stdin)["packages"] if p["name"] == "sdl2-sys"))')
cp -r "$sdl_src/SDL/android-project/app/src/main/java/." android/java/. "$work/java/"

mkdir -p "$work/assets"
cp -r data "$work/assets/data"
if [ "$files" = low ]; then
    find "$work/assets/data" -name '*_high*' -type f -delete
fi
(cd "$work/assets" && find data -type f -printf '%s\t%p\n' | sort -k2 > "$work/files")
{ (cd "$work/assets" && find data -type f -print0 | sort -z | xargs -0 sha256sum) | sha256sum | cut -c1-32; cat "$work/files"; } > "$work/assets/data.list"

"$tools/aapt2" compile --dir android/res -o "$work/res.zip"
"$tools/aapt2" link -o "$work/base.apk" -I "$platform/android.jar" --manifest android/AndroidManifest.xml \
    --min-sdk-version "$min_sdk" --target-sdk-version 35 --version-code "$code" --version-name "$version" \
    -A "$work/assets" --java "$work/java" "$work/res.zip"
find "$work/java" -name '*.java' > "$work/sources"
javac -nowarn -Xlint:-options -source 11 -target 11 -classpath "$platform/android.jar" -d "$work/classes" "@$work/sources"
find "$work/classes" -name '*.class' -print0 | xargs -0 "$tools/d8" --release --lib "$platform/android.jar" --min-api "$min_sdk" --output "$work/dex"
(cd "$work" && zip -q base.apk -r lib && cd dex && zip -q ../base.apk classes.dex)
"$tools/zipalign" -f -p 4 "$work/base.apk" "$work/aligned.apk"
# This key is no secret. It only lets one test build replace another; a real
# release needs a key of its own.
"$tools/apksigner" sign --ks android/test.keystore --ks-pass pass:android --out "$out" "$work/aligned.apk"
rm -f "$out.idsig"
ls -l "$out"
