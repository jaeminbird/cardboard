# source_of PACKAGE RECIPE LICENCE: puts the source of a library that Alpine built, with Alpine's recipe for it, into the folder
# $whole, and its licence into /out/licenses. Read by the scripts that build what a release carries.
#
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
