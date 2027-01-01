#!/usr/bin/env bash
# Builds the release files of Sortie into target/dist/, for this processor type.
# Usage: packaging/package.sh [archive] [setup] [deb] [appimage] [flatpak]    (default: archive)
#
# Files run on systems whose C library is as new as the one here, or newer. The
# release workflow therefore builds on an old Ubuntu. The same commit and tools
# give the same archive: dates come from the commit, paths are left out.
#
# appimage needs `appimagetool` in PATH, flatpak needs the freedesktop
# runtime and SDK, version 25.08.
set -euo pipefail
cd "$(dirname "$(dirname "$(readlink -f "$0")")")"
[[ $# -gt 0 ]] || set -- archive

id=io.github.atharvajshinde.Sortie
flatpak_runtime=25.08
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
arch=$(uname -m)
platform=linux-$arch
name=sortie-$version-$platform
root=$PWD dist=$PWD/target/dist work=$PWD/target/package
stage=$work/stage
export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct)}

# The folders of whoever builds do not belong in the programs.
cargo_home=${CARGO_HOME:-$HOME/.cargo}
map="-ffile-prefix-map=$cargo_home=/cargo -ffile-prefix-map=$root=/sortie"
export CFLAGS="${CFLAGS:-} $map" CXXFLAGS="${CXXFLAGS:-} $map"
export RUSTFLAGS="--remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$root=/sortie"
export CARGO_PROFILE_RELEASE_STRIP=symbols
cargo build --release --locked --target-dir "$work/build" -p sortie-app -p sortie-net -p sortie-setup

rm -rf "$stage"
mkdir -p "$dist"
packaging/install.sh "$work/build/release" "$stage/usr"

# pack <compressor> <file> <folder> <entries...>: a tar that does not depend on who made it.
pack() {
    local with=$1 file=$2 from=$3
    shift 3
    tar -C "$from" --sort=name --mtime="@$SOURCE_DATE_EPOCH" --owner=0 --group=0 --numeric-owner \
        --mode=u+rwX,go+rX,go-w -I "$with" -cf "$file" "$@"
}

prepare_portable() {
    local to=$1
    rm -rf "$to"
    mkdir -p "$to"
    cp "$stage"/usr/bin/* "$work/build/release/sortie-setup" "$to/"
    cp -r "$stage/usr/share/sortie" "$to/data"
    cp -r "$stage/usr/share/licenses/sortie" "$to/licences"
    cp packaging/README.txt "$to/"
}

make_setup() {
    local to=$work/$name
    prepare_portable "$to"
    "$work/build/release/sortie-setup" --pack-release "$to" "$dist" "$version" "$platform"
    cp "$work/build/release/sortie-setup" "$dist/$name-setup"
    chmod +x "$dist/$name-setup"
    rm -rf "$to"
}

make_archive() {
    local to=$work/$name
    prepare_portable "$to"
    if [[ ! -f "$dist/sortie-$platform.manifest" ]]; then
        "$work/build/release/sortie-setup" --pack-release "$to" "$dist" "$version" "$platform"
    fi
    cp "$dist/sortie-$platform.manifest" "$to/.sortie-manifest"
    pack "zstd -19 -T0" "$dist/$name.tar.zst" "$work" "$name"
    rm -rf "$to"
}

make_deb() {
    local deb=$work/deb glibc debarch
    debarch=$([[ $arch == aarch64 ]] && echo arm64 || echo amd64)
    glibc=$(cat "$stage"/usr/bin/* | grep -ao 'GLIBC_[0-9.]*' | sort -Vu | tail -1 | cut -d_ -f2)
    rm -rf "$deb"
    mkdir -p "$deb"
    cp -r "$stage" "$deb/data"
    mkdir -p "$deb/data/usr/share/doc"
    mv "$deb/data/usr/share/licenses/sortie" "$deb/data/usr/share/doc/sortie"
    rmdir "$deb/data/usr/share/licenses"
    cat "$deb/data/usr/share/doc/sortie/"{NOTICE,LICENSE-MIT,LICENSE-APACHE} > "$deb/data/usr/share/doc/sortie/copyright"
    # SDL opens the display and sound libraries itself, so nothing links them.
    cat > "$deb/control" <<END
Package: sortie
Version: $version
Architecture: $debarch
Maintainer: The Sortie contributors <atharvajshinde@users.noreply.github.com>
Installed-Size: $(du -sk "$deb/data" | cut -f1)
Depends: libc6 (>= $glibc), libgcc-s1, libegl1, libgl1, libgles2, libx11-6, libxext6, libxcursor1, libxi6, libxfixes3, libxrandr2, libxss1, libwayland-client0, libwayland-cursor0, libwayland-egl1, libxkbcommon0
Recommends: libpulse0 | libasound2 | libasound2t64, libudev1, libgl1-mesa-dri
Section: games
Priority: optional
Homepage: https://github.com/atharvajshinde/Sortie
Description: Modern jet combat simulator for slow computers
 Fly six modern jets over the Sierra Nevada, Nordland and the Himalayas with a
 full flight model, working 3D cockpits, weapons, missions and online dogfights.
END
    echo 2.0 > "$deb/debian-binary"
    pack "gzip -9n" "$deb/control.tar.gz" "$deb" ./control
    pack "xz -6 -T0" "$deb/data.tar.xz" "$deb/data" .
    rm -f "$dist/sortie_${version}_$debarch.deb"
    (cd "$deb" && ar rcD "$dist/sortie_${version}_$debarch.deb" debian-binary control.tar.gz data.tar.xz)
    rm -rf "$deb"
}

make_appimage() {
    local dir=$work/Sortie.AppDir
    rm -rf "$dir"
    cp -r "$stage" "$dir"
    ln -s usr/bin/sortie "$dir/AppRun"
    cp "packaging/$id.desktop" "packaging/$id.svg" "$dir/"
    ln -s "$id.svg" "$dir/.DirIcon"
    ARCH=$arch appimagetool --no-appstream ${APPIMAGE_RUNTIME:+--runtime-file "$APPIMAGE_RUNTIME"} \
        "$dir" "$dist/$name.AppImage"
    rm -rf "$dir"
}

make_flatpak() {
    local dir=$work/flatpak
    rm -rf "$dir" "$work/repo"
    flatpak build-init "$dir" "$id" org.freedesktop.Sdk org.freedesktop.Platform "$flatpak_runtime"
    cp -r "$stage"/usr/* "$dir/files/"
    # All devices, because joysticks and throttles are more than the graphics chip.
    flatpak build-finish "$dir" --command=sortie --socket=wayland --socket=fallback-x11 --share=ipc \
        --socket=pulseaudio --share=network --device=all
    flatpak build-export "$work/repo" "$dir"
    flatpak build-bundle "$work/repo" "$dist/$name.flatpak" "$id" \
        --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo
}

for kind in "$@"; do
    case $kind in
        archive | setup | deb | appimage | flatpak) "make_$kind" ;;
        *) echo "unknown package: $kind" >&2; exit 2 ;;
    esac
done
ls -l "$dist"
