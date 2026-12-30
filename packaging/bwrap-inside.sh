#!/bin/sh
# What bwrap.sh runs in a container of Alpine: builds bubblewrap at $commit and writes it, the licences and the
# source into /out.
set -eu
apk add --no-cache build-base meson libcap-dev libcap-static linux-headers git curl tar xz > /dev/null
git clone -q --depth 1 --branch "$version" https://github.com/containers/bubblewrap /src
cd /src
test "$(git rev-parse HEAD)" = "$commit" || { echo "$version is no longer $commit"; exit 1; }
meson setup build --buildtype=release --prefer-static -Dc_link_args=-static \
    -Dselinux=disabled -Dman=disabled -Dtests=false -Dbash_completion=disabled -Dzsh_completion=disabled \
    > /out/meson.log 2>&1 || { tail -30 /out/meson.log; exit 1; }
ninja -C build bwrap >> /out/meson.log 2>&1 || { tail -30 /out/meson.log; exit 1; }
strip build/bwrap

whole=/tmp/bubblewrap-source
mkdir -p "$whole/bubblewrap" /out/licenses
git archive HEAD | tar -x -C "$whole/bubblewrap"
cp /packaging/bwrap.sh /packaging/bwrap-inside.sh /packaging/source-of.sh "$whole/"
cp COPYING /out/licenses/bubblewrap.txt

. /packaging/source-of.sh
source_of libcap-static libcap License
source_of musl-dev musl COPYRIGHT

cat > "$whole/README" <<END
The source of the bubblewrap that a released cardboard carries: bubblewrap $version (commit $commit), unchanged,
and the two libraries that are linked into it, libcap and musl, each as Alpine $alpine built it, with Alpine's recipe.
bwrap.sh, with bwrap-inside.sh and source-of.sh beside it, built the program from these versions. It fetches them again itself.

To let cardboard use a bubblewrap that you changed, build it and name it:

    CARDBOARD_BWRAP=/path/to/bwrap cargo build --release
END
tar -czf /out/bubblewrap-source.tar.gz -C /tmp bubblewrap-source
cp build/bwrap /out/
chmod -R a+rX /out/bwrap /out/licenses /out/bubblewrap-source.tar.gz
