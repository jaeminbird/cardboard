#!/bin/sh
# Installs the prebuilt cardboard for this machine:
#
#   curl -fsSL https://raw.githubusercontent.com/JaeMinBird/cardboard/main/install.sh | sh
#
# It downloads one release file, checks it against its checksum and puts one program in a folder. Nothing else is
# written and nothing needs root. What it reads from the environment:
#
#   CARDBOARD_VERSION   a release tag such as v0.1.0. The latest release unless given
#   CARDBOARD_BIN       the folder for the program. ~/.local/bin unless given
#   CARDBOARD_FROM      where the release files are, for a mirror. GitHub unless given
set -eu

REPO=https://github.com/JaeMinBird/cardboard

fail() {
    echo "install.sh: $1" >&2
    exit 1
}

main() {
    [ "$(uname -s)" = Linux ] || fail "cardboard runs on Linux only. On Windows, run this inside WSL 2"
    case "$(uname -m)" in
        x86_64 | amd64) arch=x86_64 ;;
        aarch64 | arm64) arch=aarch64 ;;
        *) fail "there is no prebuilt program for $(uname -m). Build it: cargo install --locked --git $REPO" ;;
    esac
    for tool in curl tar sha256sum; do
        command -v "$tool" > /dev/null || fail "$tool is needed and was not found. Install it and run this again"
    done

    version=${CARDBOARD_VERSION:-}
    if [ -z "$version" ]; then
        # The page of the latest release redirects to its tag.
        version=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "$REPO/releases/latest" | sed 's|.*/tag/||') \
            || fail "could not ask $REPO for its latest release. Name one: CARDBOARD_VERSION=v0.1.0"
        case "$version" in
            v[0-9]*) ;;
            *) fail "could not read the latest release's tag. Name one: CARDBOARD_VERSION=v0.1.0" ;;
        esac
    fi
    from=${CARDBOARD_FROM:-$REPO/releases/download/$version}
    bin=${CARDBOARD_BIN:-$HOME/.local/bin}
    name="cardboard-$version-$arch-unknown-linux-musl"

    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    curl -fsSL -o "$tmp/$name.tar.gz" "$from/$name.tar.gz" \
        || fail "could not download $from/$name.tar.gz"
    curl -fsSL -o "$tmp/$name.tar.gz.sha256" "$from/$name.tar.gz.sha256" \
        || fail "could not download the checksum of $name.tar.gz"
    (cd "$tmp" && sha256sum -c "$name.tar.gz.sha256" > /dev/null 2>&1) \
        || fail "$name.tar.gz is not the file its checksum names. Nothing was installed"
    tar -xzf "$tmp/$name.tar.gz" -C "$tmp"
    mkdir -p "$bin"
    install -m 755 "$tmp/$name/cardboard" "$bin/cardboard"

    echo "cardboard $version is at $bin/cardboard"
    case ":$PATH:" in
        *":$bin:"*) ;;
        *) echo "note: $bin is not on your PATH. Add it: export PATH=\"$bin:\$PATH\"" ;;
    esac
    echo "next: cardboard machine                         says what this machine has and lacks for boxes"
    echo "      cardboard make try --image alpine:3.25      puts a box up; cardboard in try -- sh is a shell in it"
}

# Everything is in a function that is called on the last line, so that a download cut short runs nothing.
main "$@"
