# The container WebKit builds in: Debian trixie arm64, as the device runs.
# Its own image, since the build takes hours and shares nothing with the
# OS image's tools. The base is pinned by digest in lock.json. The last two
# lines of packages are for `build.sh train`, which opens pages.
ARG BASE
FROM ${BASE}
ENV DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8
RUN apt-get update && apt-get install -y --no-install-recommends \
        clang lld llvm libclang-rt-dev ccache cmake ninja-build pkg-config make \
        perl python3 ruby gperf unifdef gettext xz-utils curl ca-certificates jq dpkg-dev \
        bubblewrap xdg-dbus-proxy \
        libglib2.0-dev libsoup-3.0-dev libharfbuzz-dev libicu-dev libfreetype-dev libfontconfig-dev \
        libjpeg62-turbo-dev libpng-dev libwebp-dev libavif-dev libwoff-dev liblcms2-dev \
        libepoxy-dev libgcrypt20-dev libtasn1-6-dev libxkbcommon-dev libxml2-dev libxslt1-dev \
        libsqlite3-dev zlib1g-dev libseccomp-dev \
        libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
        glib-networking gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
        fonts-dejavu-core fonts-liberation \
    && rm -rf /var/lib/apt/lists/*
