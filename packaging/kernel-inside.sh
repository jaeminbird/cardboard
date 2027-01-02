#!/bin/sh
# What kernel.sh runs in a container of Ubuntu: builds Linux at $tag, whose source has the checksum $sum.
set -eu
export DEBIAN_FRONTEND=noninteractive
apt-get update -q > /dev/null
apt-get install -y -q --no-install-recommends bc bison ca-certificates curl flex gcc libc6-dev libelf-dev libssl-dev make perl python3 > /tmp/apt.log 2>&1 ||
    { tail -5 /tmp/apt.log; exit 1; }
whole=/tmp/linux-source
mkdir -p "$whole" /src
curl -fsSL --retry 8 --retry-delay 30 -o "$whole/linux.tar.gz" "https://codeload.github.com/cloud-hypervisor/linux/tar.gz/refs/tags/$tag"
echo "$sum  $whole/linux.tar.gz" | sha256sum -c - > /dev/null || { echo "the source of $tag is no longer what it was: $(sha256sum "$whole/linux.tar.gz")"; exit 1; }
tar -xzf "$whole/linux.tar.gz" -C /src --strip-components 1
cd /src
# The same bytes each time: nothing of when, where and by whom it was built is in it.
export KBUILD_BUILD_TIMESTAMP='2026-12-23' KBUILD_BUILD_USER=cardboard KBUILD_BUILD_HOST=cardboard
make ch_defconfig > /dev/null
sed -n 's/^\([+-]\)\([A-Z0-9_]*\).*/\1 \2/p' /packaging/kernel-settings > /tmp/settings
while read -r how name; do
    case $how in +) ./scripts/config -e "$name" ;; -) ./scripts/config -d "$name" ;; esac
done < /tmp/settings
make olddefconfig > /dev/null
# A setting that another one needs is not had by asking: what is written there has to be so.
while read -r how name; do
    case $how in
        +) grep -qx "CONFIG_$name=y" .config || echo "$name is not on" ;;
        -) ! grep -qx "CONFIG_$name=y" .config || echo "$name is still on, selected by: $(grep -rlE "select $name( |\$)" --include='Kconfig*' . | tr '\n' ' ')" ;;
    esac
done < /tmp/settings > /tmp/not-so
test ! -s /tmp/not-so || { cat /tmp/not-so; exit 1; }
case $(uname -m) in
    x86_64) made=vmlinux ;;
    aarch64) made=Image ;;
esac
make -j"$(nproc)" "$made" > /tmp/build.log 2>&1 || { grep -iE -A6 "error|undefined" /tmp/build.log | head -40; exit 1; }
case $made in
    vmlinux) strip -o /tmp/kernel vmlinux ;;
    Image) cp arch/arm64/boot/Image /tmp/kernel ;;
esac
gzip -9n < /tmp/kernel > /out/kernel.gz
cp .config /out/kernel.config
cp .config "$whole/kernel.config"
cp /packaging/kernel.sh /packaging/kernel-inside.sh /packaging/kernel-settings "$whole/"
cat > "$whole/README" <<END
The source of the kernel that a box of cardboard's has with \`--boundary vm\`: Cloud Hypervisor's Linux at the tag $tag, unchanged, and
what makes its settings. kernel.sh, with the two files beside it, built the kernel from these, on x86-64 and on ARM64 alike; kernel.config
is what it made of the settings on $(uname -m).

To use a kernel that you changed, unpack what kernel.sh writes, \`gunzip -c kernel.gz > DIR/kernel\`, put the two other parts of a machine
beside it, and name the folder in CARDBOARD_VM.
END
tar -czf /out/linux-source.tar.gz -C /tmp linux-source
chmod -R a+rX /out/kernel.gz /out/kernel.config /out/linux-source.tar.gz
