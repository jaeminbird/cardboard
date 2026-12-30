#!/bin/sh
# What virtiofsd.sh runs in a container of Alpine: builds virtiofsd at $commit and writes it, the licences and the source into
# /out.
set -eu
apk add --no-cache cargo git curl tar xz musl-dev libseccomp-dev libseccomp-static libcap-ng-dev libcap-ng-static > /dev/null
git -c advice.detachedHead=false clone -q --depth 1 --branch "$version" https://gitlab.com/virtio-fs/virtiofsd.git /src
cd /src
test "$(git rev-parse HEAD)" = "$commit" || { echo "$version is no longer $commit"; exit 1; }
whole=/tmp/virtiofsd-source
mkdir -p "$whole/virtiofsd" /out/licenses
git archive HEAD | tar -x -C "$whole/virtiofsd"
cd "$whole/virtiofsd"
# By a path from here, which is written into the settings: the source is to build wherever it is unpacked.
cargo vendor --locked vendor > /tmp/vendored 2> /tmp/vendor.log || { tail -20 /tmp/vendor.log; exit 1; }
mkdir -p .cargo && cp /tmp/vendored .cargo/config.toml
# The target is named, so that what is asked for here is asked of the program and not of what builds it.
target=$(rustc -vV | sed -n 's/^host: //p')
export LIBSECCOMP_LINK_TYPE=static LIBSECCOMP_LIB_PATH=/usr/lib LIBCAPNG_LINK_TYPE=static LIBCAPNG_LIB_PATH=/usr/lib
export RUSTFLAGS="-C target-feature=+crt-static -C strip=symbols" CARGO_TARGET_DIR=/tmp/built
cargo build --release --frozen --target "$target" > /tmp/build.log 2>&1 || { tail -30 /tmp/build.log; exit 1; }
cp "/tmp/built/$target/release/virtiofsd" /out/

for licence in LICENSE-APACHE LICENSE-BSD-3-Clause; do
    test -f "$licence" && { echo "== $licence"; cat "$licence"; }
done > /out/licenses/virtiofsd.txt
test -s /out/licenses/virtiofsd.txt || { echo "virtiofsd's licences are not where they were: $(ls)"; exit 1; }
find vendor -maxdepth 2 -iname 'licen*' -o -maxdepth 2 -iname 'copying*' | sort | while read -r file; do
    printf '\n== %s\n' "$file"
    cat "$file"
done > /out/licenses/virtiofsd-crates.txt
cp /packaging/virtiofsd.sh /packaging/virtiofsd-inside.sh /packaging/source-of.sh "$whole/"
. /packaging/source-of.sh
source_of libseccomp-static libseccomp LICENSE
source_of libcap-ng-static libcap-ng COPYING.LIB
source_of musl-dev musl COPYRIGHT
rm -f /out/licenses/musl.txt
cat > "$whole/README" <<END
The source of the virtiofsd that a released cardboard carries: virtiofsd $version (commit $commit), unchanged, with the
crates it is built from in its folder vendor, and the libraries that are linked into it, libseccomp, libcap-ng and musl, each as
Alpine $alpine built it, with Alpine's recipe. virtiofsd.sh, with the two scripts beside it, built the program from these.

To let cardboard use a virtiofsd that you changed, build it and name it:

    CARDBOARD_VIRTIOFSD=/path/to/virtiofsd cargo build --release
END
tar -czf /out/virtiofsd-source.tar.gz -C /tmp virtiofsd-source
chmod -R a+rX /out/virtiofsd /out/licenses /out/virtiofsd-source.tar.gz
