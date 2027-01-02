#!/bin/sh
# Builds the kernel of a box with a kernel of its own: Cloud Hypervisor's Linux and its settings, at a tag that is written here,
# with the changes of packaging/kernel-settings, which says why. Needs docker. Writes into the folder that is named:
#
#   kernel.gz             the kernel, as `cardboard vm pull` fetches it
#   kernel.config         the settings it was built with
#   linux-source.tar.gz   its source, as it was fetched, with the settings and these scripts: the GPL asks that of whoever hands on a
#                         kernel
#
#   sh packaging/kernel.sh DIR
set -eu
out=$(mkdir -p "$1" && cd "$1" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
tag=ch-release-v7.2.8-20261223
sum=978820eb06bba6bbf3f0a7da99dfd58f42744c6bf87a0b0515f74ac8ef7c9c4e
docker run --rm -v "$out:/out" -v "$here:/packaging:ro" -e tag="$tag" -e sum="$sum" ubuntu:26.04 sh /packaging/kernel-inside.sh
