#!/bin/bash
# WPE WebKit for the Browser, cut to what a 512 MB device without a GPU
# uses (docs/browser.md). Runs in os/webkit/Dockerfile's container.
#   build.sh configure|build|package|train [URL...]
# SRC holds the repo, WORK the source, the build and ccache, OUT the result.
# A profile, pinned in lock.json, says what pages run: that is built for
# speed, and the rest for size. To make one for a new version:
#   TRAIN=1 build.sh build, TRAIN=1 build.sh package, build.sh train
# It lands in OUT. PROFILE names one to use in place of the pinned one.
set -euo pipefail

SRC=${SRC:-/src} WORK=${WORK:-/work} OUT=${OUT:-/out}
here=$SRC/os/webkit
lock=$SRC/os/lock.json
prefix=/usr/lib/gh0st-webkit
version=$(jq -r .webkit.version "$lock")
tree=$WORK/wpewebkit-$version
build=$WORK/build${TRAIN:+-train}
stage=$WORK/stage${TRAIN:+-train}
profile=${PROFILE:-$WORK/webkit.profdata}
export CCACHE_DIR=$WORK/ccache CCACHE_MAXSIZE=2G CCACHE_COMPILERCHECK=content CCACHE_BASEDIR=$WORK
export CCACHE_SLOPPINESS=pch_defines,time_macros

# The pin's file, in WORK. fetch PIN
fetch() {
    local url file
    url=$(jq -r "$1.url" "$lock")
    file=$WORK/$(basename "$url")
    [ -f "$file" ] || curl -fsSL --retry 3 -o "$file" "$url"
    echo "$(jq -r "$1.sha256" "$lock")  $file" | sha256sum -c --quiet
    echo "$file"
}

unpack() {
    [ -d "$tree" ] && return
    tar=$(fetch .webkit)
    tar -C "$WORK" -xf "$tar"
    # WebKit's processes leave with _exit, so a training build writes its
    # counts as it goes.
    cat >> "$tree/Source/WTF/wtf/Threading.cpp" <<'EOF'
#ifdef __LLVM_INSTR_PROFILE_GENERATE
#include <thread>
#include <unistd.h>
extern "C" int __llvm_profile_write_file(void);
__attribute__((constructor)) static void writeCounts()
{
    std::thread([] {
        for (;;) {
            sleep(3);
            __llvm_profile_write_file();
        }
    }).detach();
}
#endif
EOF
    # The check for GStreamer asks for its optional parts as if they were
    # needed: gst-gl brings Mesa, and mpegts all of plugins-bad.
    sed -i '/GSTREAMER_OPTIONAL_COMPONENTS mpegts gl/d' "$tree/Source/cmake/GStreamerChecks.cmake"
    for p in "$here"/patches/*.patch; do
        [ -e "$p" ] && patch -d "$tree" -p1 < "$p"
    done
    return 0
}

configure() {
    unpack
    # The chip has no crypto or LSE instructions, so not -mcpu, and atomics
    # inline. Its two errata need code worked around.
    flags="-march=armv8-a+crc -mtune=cortex-a53 -mno-outline-atomics -mfix-cortex-a53-835769"
    flags="$flags -ffunction-sections -fdata-sections -g0"
    link="-fuse-ld=lld -Wl,--gc-sections,-z,pack-relative-relocs,--fix-cortex-a53-843419"
    counts=()
    if [ -n "${TRAIN:-}" ]; then
        counts=(-DENABLE_LLVM_PROFILE_GENERATION=ON)
    else
        if [ -z "${PROFILE:-}" ]; then
            packed=$(fetch .webkit.profile)
            xz -dc "$packed" > "$profile"
        fi
        counts=(-DUSE_PGO_PROFILE=ON -DPGO_PROFILE_PATH="$profile")
        flags="$flags -mllvm -pgo-cold-func-opt=optsize"
        # What never ran goes to pages of its own, which then stay on the card.
        link="$link,-z,keep-text-section-prefix"
    fi
    cmake -S "$tree" -B "$build" -G Ninja -DPORT=WPE -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_C_COMPILER=clang -DCMAKE_CXX_COMPILER=clang++ \
        -DCMAKE_C_COMPILER_LAUNCHER=ccache -DCMAKE_CXX_COMPILER_LAUNCHER=ccache \
        -DCMAKE_C_FLAGS="$flags" -DCMAKE_CXX_FLAGS="$flags" \
        -DCMAKE_C_FLAGS_RELEASE="-O2 -DNDEBUG" -DCMAKE_CXX_FLAGS_RELEASE="-O2 -DNDEBUG" \
        -DCMAKE_SHARED_LINKER_FLAGS="$link -Wl,--icf=safe" -DCMAKE_EXE_LINKER_FLAGS="$link" "${counts[@]}" \
        -DCMAKE_INSTALL_PREFIX=$prefix -DCMAKE_INSTALL_LIBDIR=lib -DCMAKE_INSTALL_LIBEXECDIR=libexec \
        -DCMAKE_INSTALL_RPATH=$prefix/lib \
        -DENABLE_WPE_PLATFORM=ON -DENABLE_WPE_LEGACY_API=OFF \
        -DENABLE_WPE_PLATFORM_DRM=OFF -DENABLE_WPE_PLATFORM_WAYLAND=OFF -DENABLE_WPE_PLATFORM_HEADLESS=ON \
        -DUSE_GBM=OFF -DUSE_LIBDRM=OFF -DUSE_GSTREAMER_GL=OFF -DUSE_GSTREAMER_WEBRTC=OFF -DENABLE_WEBGL=OFF \
        -DENABLE_BUBBLEWRAP_SANDBOX=ON \
        -DENABLE_VIDEO=ON -DENABLE_WEB_AUDIO=ON -DENABLE_ENCRYPTED_MEDIA=OFF \
        -DENABLE_DOCUMENTATION=OFF -DENABLE_INTROSPECTION=OFF -DENABLE_JOURNALD_LOG=OFF \
        -DENABLE_WEBDRIVER=OFF -DENABLE_MINIBROWSER=OFF -DENABLE_API_TESTS=OFF -DENABLE_LAYOUT_TESTS=OFF \
        -DENABLE_SPEECH_SYNTHESIS=OFF -DENABLE_SPELLCHECK=OFF -DENABLE_GAMEPAD=OFF \
        -DUSE_FLITE=OFF -DUSE_ATK=OFF -DUSE_JPEGXL=OFF -DUSE_LIBHYPHEN=OFF -DUSE_LIBBACKTRACE=OFF \
        -DUSE_SYSPROF_CAPTURE=OFF -DUSE_SYSTEM_SYSPROF_CAPTURE=OFF
}

case ${1:?configure, build, package or train} in
configure) configure ;;
build)
    [ -f "$build/build.ninja" ] || configure
    # A CI job ends at six hours: stop before that, so the ccache is saved
    # and the next run goes on from here.
    # It takes hours, so one run shows every error.
    timeout "${BUILD_SECS:-100000}" ninja -k 0 -C "$build" ${JOBS:+-j "$JOBS"}
    ;;
package)
    rm -rf "$stage"
    DESTDIR=$stage ninja -C "$build" install > /dev/null
    find "$stage" -type f \( -name '*.so*' -o -path '*/libexec/*' \) -exec llvm-strip --strip-unneeded {} +
    mkdir -p "$OUT"
    tar -C "$stage" -I 'xz -T0' -cf "$OUT/gh0st-webkit-$version-arm64.tar.xz" .
    du -h "$stage$prefix"/lib/*.so* "$OUT"/*.tar.xz
    ;;
train)
    # The Browser's helper on the counting build opens the pages.
    rm -rf "$WORK/counts" "$WORK/webd"
    ln -sfn "$WORK/stage-train$prefix" "$prefix"
    PKG_CONFIG_PATH=$prefix/lib/pkgconfig make -s -C "$SRC/crates/gh0st-browser/webd" \
        O="$WORK/webd" CC=clang CXX=clang++
    mkdir -p /usr/lib/gh0st-browser "$OUT"
    cp -r "$WORK"/webd/{libEGL.so.1,ext} /usr/lib/gh0st-browser/
    python3 "$here/train.py" "$WORK/webd/gh0st-webd" "$WORK/counts" "${@:2}"
    llvm-profdata merge -o "$WORK/counts.profdata" "$WORK"/counts/*.profdata
    rm -r "$WORK/counts"
    xz -T0 -c "$WORK/counts.profdata" > "$OUT/webkit.profdata.xz"
    llvm-profdata show "$WORK/counts.profdata"
    ;;
*) echo "error: configure, build, package or train" >&2; exit 2 ;;
esac
