#!/bin/sh
# Builds rt93-p3 for a Pentium III: one static musl binary with SSE1 and nothing newer, which is
# then taken apart to make sure (scripts/audit-isa.py).
#
#   scripts/build-p3.sh [--no-strip] [output, default target/rt93-p3]
#   scripts/build-p3.sh --lib [output, default target/librt93.a]    for include/rt93.h
#
# P3_CC is an i686 musl gcc to link with; P3_LINUX a p3-linux checkout to find Buildroot's in
# (default ../../p3-linux). `rustup target add i586-unknown-linux-musl` is all Rust needs: that
# target's standard library is already built without SSE.
set -eu
cd "$(dirname "$0")/.."

lib=no strip=yes
if [ "${1:-}" = --lib ]; then lib=yes; shift; fi
if [ "${1:-}" = --no-strip ]; then strip=no; shift; fi
out=${1:-target/rt93-p3}
target=i586-unknown-linux-musl

cc=${P3_CC:-${P3_LINUX:-../../p3-linux}/output/host/bin/i686-buildroot-linux-musl-gcc}
command -v "$cc" >/dev/null || {
    echo "no linker $cc: set P3_CC to an i686 musl gcc, or P3_LINUX to a built p3-linux" >&2
    exit 1
}
case $cc in */*) cc=$(cd "$(dirname "$cc")" && pwd)/$(basename "$cc") ;; esac
prefix=${cc%gcc}

export CARGO_TARGET_I586_UNKNOWN_LINUX_MUSL_LINKER="$cc"
export CARGO_TARGET_I586_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C target-cpu=pentium3 \
-C target-feature=+sse,-sse2,+crt-static --remap-path-prefix=$PWD=. \
--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo"
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
if [ "$lib" = yes ]; then
    out=${1:-target/librt93.a}
    cargo rustc --locked --profile p3 --no-default-features --features p3 --lib \
        --crate-type staticlib --target "$target"
    lib=${CARGO_TARGET_DIR:-target}/$target/p3/libtracker.a
    # All of the archive, the standard library's parts that nothing here calls among it.
    python3 scripts/audit-isa.py --objdump "${prefix}objdump" "$lib"
    # And that a C program links with every function of the header, and what is in that.
    tmp=$(mktemp -d)
    trap 'rm -r "$tmp"' EXIT
    echo 'int main(void) { return 0; }' >"$tmp/main.c"
    "$cc" -march=pentium3 -static -o "$tmp/all" "$tmp/main.c" -Wl,--gc-sections \
        $(sed -n 's/^\(int\|void\|const.*\|rt93_player\) \**\(rt93_[a-z_]*\)(.*/-Wl,-u,\2/p' include/rt93.h) "$lib"
    python3 scripts/audit-isa.py --objdump "${prefix}objdump" "$tmp/all"
    mkdir -p "$(dirname "$out")"
    cp "$lib" "$out"
    echo "$out: $(wc -c <"$out") bytes"
    exit
fi
cargo build --locked --profile p3 --no-default-features --features p3 --bin rt93-p3 --target "$target"
bin=${CARGO_TARGET_DIR:-target}/$target/p3/rt93-p3

python3 scripts/audit-isa.py --objdump "${prefix}objdump" "$bin"
if "${prefix}readelf" -ld "$bin" | grep -E 'INTERP|NEEDED'; then
    echo "$bin is not static" >&2
    exit 1
fi
mkdir -p "$(dirname "$out")"
if [ "$strip" = yes ]; then "${prefix}strip" -o "$out" "$bin"; else cp "$bin" "$out"; fi
echo "$out: $(wc -c <"$out") bytes, static"
