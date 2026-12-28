#!/bin/sh
# Builds the bubblewrap that a released cardboard carries, for the systems whose own is older than 0.11 or missing:
# upstream's release as it is, at a commit that is written here, linked statically against musl so that it starts on
# any Linux. Needs docker. Writes `bwrap` and its licence, `COPYING`, into the folder that is named.
#
#   sh packaging/bwrap.sh DIR && CARDBOARD_BWRAP=DIR/bwrap cargo build --release
set -eu
out=$(mkdir -p "$1" && cd "$1" && pwd)
version=v0.13.1
commit=362936aea0d5c6e70f7af75d2d44b5a914cb4ba2
docker run --rm -v "$out:/out" -e version="$version" -e commit="$commit" alpine:3.25 sh -euc '
    apk add --no-cache build-base meson libcap-dev libcap-static linux-headers git > /dev/null
    git clone -q --depth 1 --branch "$version" https://github.com/containers/bubblewrap /src
    cd /src
    test "$(git rev-parse HEAD)" = "$commit" || { echo "$version is no longer $commit"; exit 1; }
    meson setup build --buildtype=release --prefer-static -Dc_link_args=-static \
        -Dselinux=disabled -Dman=disabled -Dtests=false -Dbash_completion=disabled -Dzsh_completion=disabled \
        > /out/meson.log 2>&1 || { tail -30 /out/meson.log; exit 1; }
    ninja -C build bwrap >> /out/meson.log 2>&1 || { tail -30 /out/meson.log; exit 1; }
    strip build/bwrap
    cp build/bwrap COPYING /out/
    chmod a+r /out/*
'
"$out/bwrap" --version
