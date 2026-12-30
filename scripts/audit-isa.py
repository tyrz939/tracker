#!/usr/bin/env python3
"""Fails if a 32-bit x86 binary holds an instruction a Pentium III does not have.

    audit-isa.py [--objdump OBJDUMP] BINARY

Everything from SSE2 on: the double and integer instructions of the xmm registers by name and by
operand, SSE3 to SSE4.2, AVX and anything on ymm or zmm, and the plain ones that came later
(popcnt, lzcnt, movbe, rdrand...). What the P3 does have, SSE1 and the integer instructions it
brought to the MMX registers, passes. So does `tzcnt`, which is counted apart: its bytes are
`rep bsf`, which a P3 runs as `bsf`, and LLVM writes it for any x86 where the operand is known not
to be zero, for which the two agree.
"""
import argparse
import collections
import re
import subprocess
import sys

LATER = set("""
addpd addsd andnpd andpd clflush cmppd comisd cvtdq2pd cvtdq2ps cvtpd2dq cvtpd2pi cvtpd2ps cvtpi2pd
cvtps2dq cvtps2pd cvtsd2si cvtsd2ss cvtsi2sd cvtss2sd cvttpd2dq cvttpd2pi cvttps2dq cvttsd2si divpd
divsd lfence maskmovdqu maxpd maxsd mfence minpd minsd movapd movdq2q movdqa movdqu movhpd movlpd
movmskpd movntdq movnti movntpd movq2dq movupd mulpd mulsd orpd paddq pmuludq pshufd pshufhw pshuflw
pslldq psrldq psubq punpckhqdq punpcklqdq shufpd sqrtpd sqrtsd subpd subsd ucomisd unpckhpd unpcklpd
xorpd
addsubpd addsubps haddpd haddps hsubpd hsubps lddqu movddup movshdup movsldup fisttp fisttpl
fisttpll monitor mwait
pabsb pabsw pabsd palignr pshufb phaddw phaddd phsubw phsubd pmaddubsw pmulhrsw psignb psignw psignd
crc32 crc32b crc32l popcnt lzcnt movbe rdrand rdseed andn bextr blsi blsmsk blsr bzhi pdep pext
rorx sarx shlx shrx mulx cmpxchg16b xgetbv endbr32
""".split())
# On an xmm register, an integer or double operation whatever its name.
XMM = re.compile(r"^(p(?!refetch)[a-z]+\d*[a-z]*|movd|movq|movsd|cmp\w*[sp]d|round\w+|blend\w+|dp[sp]\w|"
                 r"insert\w+|extract\w+|ptest|aes\w+|sha\w+)$")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--objdump", default="objdump")
    ap.add_argument("binary")
    a = ap.parse_args()
    run = subprocess.run([a.objdump, "-d", "--no-show-raw-insn", "-M", "intel", a.binary],
                         capture_output=True, text=True, check=True)
    total, sse, bsf, bad, where = 0, 0, 0, collections.Counter(), ""
    for line in run.stdout.splitlines():
        if line.endswith(">:"):
            where = line.split("<", 1)[1][:-2]
            continue
        parts = line.split("\t")
        if len(parts) < 2 or not parts[1].strip():
            continue
        ins = parts[1].split("#")[0].strip()
        words = [w for w in ins.split() if w not in ("lock", "rep", "repz", "repnz", "bnd", "notrack")]
        if not words:
            continue
        op, xmm = words[0], "xmm" in ins
        total += 1
        sse += xmm
        bsf += op == "tzcnt"
        if (op in LATER or "ymm" in ins or "zmm" in ins or (xmm and (op[0] == "v" or XMM.match(op)))):
            bad[f"{ins}   in {where}"] += 1
    if total == 0:
        sys.exit(f"{a.binary}: nothing to read")
    print(f"{a.binary}: {total} instructions, {sse} on SSE registers, "
          f"{sum(bad.values())} later than a Pentium III ({bsf} rep bsf)")
    for ins, n in bad.most_common(20):
        print(f"  {n} x {ins}")
    sys.exit(bool(bad))


main()
