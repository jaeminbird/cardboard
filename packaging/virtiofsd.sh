#!/bin/sh
# Builds the server of files that a released cardboard carries for boxes with a kernel of their own: upstream's release as it
# is, at a commit that is written here, linked statically so that it starts in a sandbox with nothing else in it. Needs docker.
# Writes into the folder that is named:
#
#   virtiofsd                   the program
#   licenses/                   its licences, and those of the libraries that are linked into it
#   virtiofsd-source.tar.gz     the source of all of it as it was built, with these scripts, which is what the licence of two of
#                               the libraries, the LGPL, asks of whoever hands the program on
#
#   sh packaging/virtiofsd.sh DIR && CARDBOARD_VIRTIOFSD=DIR/virtiofsd cargo build --release
set -eu
out=$(mkdir -p "$1" && cd "$1" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
version=v1.15.0
commit=697f63cebc85d7fa06995599116e0e15b4591d7c
docker run --rm -v "$out:/out" -v "$here:/packaging:ro" -e version="$version" -e commit="$commit" alpine:3.25 \
    sh /packaging/virtiofsd-inside.sh
"$out/virtiofsd" --version
