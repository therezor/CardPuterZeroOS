#!/bin/bash
# WPE WebKit for the Browser, cut to what a 512 MB device without a GPU
# uses (docs/browser.md). Runs in os/webkit/Dockerfile's container.
#   build.sh configure|build|package
# SRC holds the repo, WORK the source, the build and ccache, OUT the result.
set -euo pipefail

SRC=${SRC:-/src} WORK=${WORK:-/work} OUT=${OUT:-/out}
here=$SRC/os/webkit
lock=$SRC/os/lock.json
prefix=/usr/lib/gh0st-webkit
version=$(jq -r .webkit.version "$lock")
tree=$WORK/wpewebkit-$version
build=$WORK/build
export CCACHE_DIR=$WORK/ccache CCACHE_MAXSIZE=2G CCACHE_COMPILERCHECK=content CCACHE_BASEDIR=$WORK
export CCACHE_SLOPPINESS=pch_defines,time_macros

unpack() {
    [ -d "$tree" ] && return
    url=$(jq -r .webkit.url "$lock")
    tar=$WORK/$(basename "$url")
    [ -f "$tar" ] || curl -fsSL --retry 3 -o "$tar" "$url"
    echo "$(jq -r .webkit.sha256 "$lock")  $tar" | sha256sum -c --quiet
    tar -C "$WORK" -xf "$tar"
    # What pages spend the CPU on is built fast; the rest is built small.
    for t in Source/ThirdParty/skia:Skia Source/JavaScriptCore:JavaScriptCore Source/WebCore:WebCore \
        Source/WTF/wtf:WTF Source/bmalloc:bmalloc; do
        echo "target_compile_options(${t#*:} PRIVATE -O2)" >> "$tree/${t%:*}/CMakeLists.txt"
    done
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
    flags="-mtune=cortex-a53 -ffunction-sections -fdata-sections -g0"
    cmake -S "$tree" -B "$build" -G Ninja -DPORT=WPE -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_C_COMPILER=clang -DCMAKE_CXX_COMPILER=clang++ \
        -DCMAKE_C_COMPILER_LAUNCHER=ccache -DCMAKE_CXX_COMPILER_LAUNCHER=ccache \
        -DCMAKE_C_FLAGS="$flags" -DCMAKE_CXX_FLAGS="$flags" \
        -DCMAKE_C_FLAGS_RELEASE="-Os -DNDEBUG" -DCMAKE_CXX_FLAGS_RELEASE="-Os -DNDEBUG" \
        -DCMAKE_SHARED_LINKER_FLAGS="-fuse-ld=lld -Wl,--gc-sections,--icf=safe,-z,pack-relative-relocs" \
        -DCMAKE_EXE_LINKER_FLAGS="-fuse-ld=lld -Wl,--gc-sections,-z,pack-relative-relocs" \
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

case ${1:?configure, build or package} in
configure) configure ;;
build)
    [ -f "$build/build.ninja" ] || configure
    # A CI job ends at six hours: stop before that, so the ccache is saved
    # and the next run goes on from here.
    # It takes hours, so one run shows every error.
    timeout "${BUILD_SECS:-100000}" ninja -k 0 -C "$build" ${JOBS:+-j "$JOBS"}
    ;;
package)
    rm -rf "$WORK/stage"
    DESTDIR=$WORK/stage ninja -C "$build" install > /dev/null
    find "$WORK/stage" -type f \( -name '*.so*' -o -path '*/libexec/*' \) -exec llvm-strip --strip-unneeded {} +
    mkdir -p "$OUT"
    tar -C "$WORK/stage" -I 'xz -T0' -cf "$OUT/gh0st-webkit-$version-arm64.tar.xz" .
    du -h "$WORK/stage$prefix"/lib/*.so* "$OUT"/*.tar.xz
    ;;
*) echo "error: configure, build or package" >&2; exit 2 ;;
esac
