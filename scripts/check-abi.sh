#!/bin/sh
# Compares the kernel structures and requests rt93-p3 declares by hand with what a C compiler
# makes of the kernel's own headers, for the same target; and the snapshot with include/rt93.h.
#
#   scripts/check-abi.sh <linux source> <rt93-p3> <cc> [emulator]
#
# e.g. scripts/check-abi.sh ../../p3-linux/output/build/linux-6.12.119 target/rt93-p3 \
#          ../../p3-linux/output/host/bin/i686-buildroot-linux-musl-gcc qemu-i386-static
set -eu
include=$(cd "$(dirname "$0")/../include" && pwd)
[ $# -ge 3 ] || { sed -n 2,10p "$0" >&2; exit 2; }
linux=$1 bin=$2 cc=$3 run=${4:-}
dir=$(mktemp -d)
trap 'rm -r "$dir"' EXIT
$run "$bin" abi >"$dir/ours"

mkdir "$dir/sound"
for h in asound emu10k1; do
    sed 's/__user//g; s/__packed/__attribute__((packed))/g' "$linux/include/uapi/sound/$h.h" >"$dir/sound/$h.h"
done
{
    printf '#include <stddef.h>\n#include <stdio.h>\n#include <time.h>\n#include <sys/ioctl.h>\n'
    printf '#include <sound/asound.h>\n#include <sound/emu10k1.h>\n#include <rt93.h>\nint main(void) {\n'
    awk '{
        v = $1
        if ($1 == "sizeof") v = "sizeof(struct " $2 ")"
        if ($1 == "offsetof") { split($2, p, "."); v = "offsetof(struct " p[1] ", " p[2] ")" }
        name = $1; if (NF == 3) name = $1 " " $2
        printf "printf(\"%s %%zu\\n\", (size_t)(%s));\n", name, v
    }' "$dir/ours"
    echo 'return 0; }'
} >"$dir/abi.c"
$cc -static -I"$dir" -I"$include" -o "$dir/abi" "$dir/abi.c"
$run "$dir/abi" >"$dir/theirs"
diff "$dir/theirs" "$dir/ours"
echo "$(wc -l <"$dir/ours") sizes, offsets and requests agree with the headers"
