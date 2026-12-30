#!/bin/sh
# A first hour with cardboard on systems on which nothing was prepared: containers of ten Linux systems with nothing
# installed but curl, and in each a user who installs this build with install.sh, puts boxes up, installs a package as
# root in one, and takes a file out of another. For a machine with Docker, as GitHub's runners are:
#
#     sh packaging/clean-systems.sh DIST [IMAGE...]
#
# DIST has a release's archive for this machine, cardboard-VERSION-ARCH-unknown-linux-musl.tar.gz, and its .sha256.
# The containers are privileged, since an ordinary one lets nobody make a sandbox.
set -eu

inside() {
    cd "$HOME"
    CARDBOARD_FROM=file:///dist CARDBOARD_VERSION=$1 sh /install.sh > installed || { cat installed; exit 1; }
    PATH=$HOME/.local/bin:$PATH
    cardboard doctor > machine || { cat machine; exit 1; }
    cardboard create try --image mirror.gcr.io/library/alpine:3.25
    test "$(cardboard exec try -- sh -c 'echo "$(whoami) in $(hostname)"')" = "user in try"
    cardboard exec try --as-root --allow '*' -- apk add -q jq
    test "$(cardboard exec try -- jq -n 1+1)" = 2
    mkdir app && echo one > app/file
    cardboard create work --dir app
    cardboard exec work -- sh -c 'echo two > file && echo more > new'
    test "$(cat app/file)" = one
    cardboard status work
    cardboard unpack work
    test "$(cat app/file app/new | tr '\n' ' ')" = "two more "
    cardboard rm try work
    test -z "$(cardboard list)"
}

if [ "$1" = inside ]; then
    inside "$2"
    exit 0
fi

dist=$(cd "$1" && pwd)
shift
here=$(cd "$(dirname "$0")/.." && pwd)
version=$(basename "$(ls "$dist"/cardboard-v*-unknown-linux-musl.tar.gz | head -1)" | sed 's/^cardboard-\(v[^-]*\)-.*/\1/')
of_docker=mirror.gcr.io/library
[ $# -gt 0 ] || set -- "$of_docker/ubuntu:26.04" "$of_docker/ubuntu:24.04" "$of_docker/debian:13" "$of_docker/debian:12" \
    quay.io/fedora/fedora:43 quay.io/centos/centos:stream10 quay.io/rockylinux/rockylinux:9 "$of_docker/archlinux:latest" \
    registry.opensuse.org/opensuse/tumbleweed:latest "$of_docker/alpine:3.25"

failed=
for image; do
    echo "== $image"
    for again in 1 2 3; do docker pull -q "$image" > /dev/null && break || sleep $((again * 10)); done
    home=$(mktemp -d) && chmod 755 "$home"
    docker run --rm --privileged -v "$home:/home" -v "$dist:/dist:ro" -v "$here/install.sh:/install.sh:ro" \
        -v "$here/packaging/clean-systems.sh:/clean-systems.sh:ro" "$image" sh -c '
            command -v curl > /dev/null || {
                if command -v apt-get; then apt-get update -q && apt-get install -y -q curl
                elif command -v apk; then apk add -q curl
                elif command -v pacman; then pacman -Sy --noconfirm curl
                elif command -v zypper; then zypper -n install curl
                else dnf install -y -q curl; fi
            } > /tmp/curl 2>&1 || { tail -5 /tmp/curl; exit 1; }
            mkdir /home/me
            { useradd -d /home/me me || adduser -D -h /home/me me; } 2> /dev/null
            chown me /home/me
            export HOME=/home/me
            if command -v su > /dev/null; then su me -s /bin/sh -c "sh /clean-systems.sh inside $1"
            else chroot --userspec=me / /bin/sh /clean-systems.sh inside "$1"; fi' sh "$version" \
        && echo "passed: $image" || failed="$failed $image"
done
test -z "$failed" || { echo "failed:$failed"; exit 1; }
