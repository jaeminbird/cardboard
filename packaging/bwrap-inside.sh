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
cp /packaging/bwrap.sh /packaging/bwrap-inside.sh "$whole/"
cp COPYING /out/licenses/bubblewrap.txt

# The two libraries are Alpine's packages. Each says from which commit of Alpine's recipes it was built, and the
# recipe names the source and its checksum.
alpine=$(cut -d. -f1,2 /etc/alpine-release)
source_of() {
    recipe=$(awk -v RS= -v FS='\n' -v package="P:$1" '$1 == package || index("\n" $0 "\n", "\n" package "\n") {
        for (i = 1; i <= NF; i++) if ($i ~ /^c:/) print substr($i, 3) }' /lib/apk/db/installed)
    test -n "$recipe" || { echo "$1 does not say from what it was built"; exit 1; }
    # From the recipes' copy on GitHub: Alpine's own server turns machines in data centres away.
    test -d /tmp/aports || git init -q /tmp/aports
    git -C /tmp/aports fetch -q --depth 1 --filter=blob:none https://github.com/alpinelinux/aports "$recipe"
    git -C /tmp/aports config remote.origin.url https://github.com/alpinelinux/aports
    git -C /tmp/aports config remote.origin.promisor true
    git -C /tmp/aports archive "$recipe" "main/$2" | tar -x -C "$whole" --strip-components=1
    (
        cd "$whole/$2"
        set +eu
        . ./APKBUILD
        set -eu
        for one in $source; do
            file=${one%%::*}
            case "$one" in
                *://*) curl -fsSL --retry 5 -o "${file##*/}" \
                    "https://distfiles.alpinelinux.org/distfiles/v$alpine/${file##*/}" ;;
            esac
        done
        echo "$sha512sums" | sed '/^[[:space:]]*$/d; s/^[[:space:]]*//' > /tmp/sums
        sha512sum -c /tmp/sums > /dev/null || { echo "the source of $2 is not what Alpine built"; exit 1; }
        mkdir /tmp/one
        tar -xf "$(ls "$2"-*.tar.* | head -1)" -C /tmp/one --strip-components=1
        cp "/tmp/one/$3" "/out/licenses/$2.txt"
        rm -r /tmp/one
    )
}
source_of libcap-static libcap License
source_of musl-dev musl COPYRIGHT

cat > "$whole/README" <<END
The source of the bubblewrap that a released cardboard carries: bubblewrap $version (commit $commit), unchanged,
and the two libraries that are linked into it, libcap and musl, each as Alpine $alpine built it, with Alpine's recipe.
bwrap.sh, with bwrap-inside.sh beside it, built the program from these versions. It fetches them again itself.

To let cardboard use a bubblewrap that you changed, build it and name it:

    CARDBOARD_BWRAP=/path/to/bwrap cargo build --release
END
tar -czf /out/bubblewrap-source.tar.gz -C /tmp bubblewrap-source
cp build/bwrap /out/
chmod -R a+rX /out/bwrap /out/licenses /out/bubblewrap-source.tar.gz
