#!/bin/sh
# Builds the bubblewrap that a released cardboard carries, for the systems whose own is older than 0.11 or missing:
# upstream's release as it is, at a commit that is written here, linked statically against musl so that it starts on
# any Linux. Needs docker. Writes into the folder that is named:
#
#   bwrap                       the program
#   licenses/                   the licences of bubblewrap and of the two libraries that are linked into it
#   bubblewrap-source.tar.gz    the source of all three as they were built, with these scripts, which is what
#                               bubblewrap's licence, the LGPL, asks of whoever hands the program on
#
#   sh packaging/bwrap.sh DIR && CARDBOARD_BWRAP=DIR/bwrap cargo build --release
set -eu
out=$(mkdir -p "$1" && cd "$1" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
version=v0.13.1
commit=362936aea0d5c6e70f7af75d2d44b5a914cb4ba2
docker run --rm -v "$out:/out" -v "$here:/packaging:ro" -e version="$version" -e commit="$commit" alpine:3.25 \
    sh /packaging/bwrap-inside.sh
"$out/bwrap" --version
