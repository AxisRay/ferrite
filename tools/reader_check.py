#!/usr/bin/env python3
"""The RM-08 reader image (`tools/mkbinx.sh reader`) is read only by construction, and never touches the mic's UART:
this checks the built image, as tools/explore_check.py checks rm08-explore, with the same machinery.

    tools/reader_check.py ELF [BIN]       (BIN: the raw image; made with objcopy when not given)

From explore_check (unchanged): the vector table and the model tags at 0x3E0 and 0x7E0; the flash controller's
address, its unlock keys and the option bytes nowhere in the image as a constant; no store (with an address the
follow-through knows) to the flash controller, the option bytes or the MCU's flash; no store to UART4's, USART1's or
USART3's transmit data register; no write-type SPI flash command stored to SPI2's data register; w25q's write
functions and BK4829 transmit code absent; stock's bootloader jump exactly once (the reader answers 'U').

Stricter than explore's, for the reader:
- **No UART is started at all**: no write to any UART's CTRL1 (explore writes them receive-only; the reader has no
  use for them), and none of the firmware's UART driver that sends or starts a port (`hal::uart::write`, `init`,
  `send_async`, `listen`, `set_rate`, ...) is in the image.
- SPI2's data register is stored to only by the shared bus's flash transfer (`bus::Flash`), which w25q drives
  without its `write` feature.

The one table of UART addresses the image may hold is the HAL's `hal::uart::HW`: `hal::clock`'s PLL switch polls
every port's receiver through it (reads only, decision 362). Every function that loads its address is followed
register by register ([`taint`]): a register holding the table's address, or a port's base read from it, may not
be the base of any store, be stored itself, or be passed to a call. Anything that can't be followed fails.

It also fails when the follow-through found too little to be a check (SPI2's data register never seen stored, VTOR
never seen set to 0x08004000). Exit 0 and "reader_check: ok" when every check passes.
"""
import re
import subprocess
import sys
import tempfile

import explore_check as ec

UART_TABLE = "hal::uart::HW"
UART_DRIVER = re.compile(r"hal::uart::(write|init|send|send_async|listen|set_rate|set_stop2|deinit|tx_ring|tx_hold|"
                         r"retime|isr)\b")
SPI_OK = "bus::Flash"


def symbols(elf):
    """(address, size, name) of every data and function symbol."""
    out = subprocess.run(["arm-none-eabi-nm", "-C", "-S", "-n", elf], capture_output=True, text=True, check=True).stdout
    syms = []
    for line in out.splitlines():
        m = re.match(r"^([0-9a-f]{8}) ([0-9a-f]{8}) \S (.*)$", line)
        if m:
            syms.append((int(m.group(1), 16), int(m.group(2), 16), m.group(3)))
    return syms


def taint(name, body, img, table, msgs):
    """Follows the UART table through one function. 1: a register holds an address inside the table; 2: it holds
    what was read from it (a port's base). Values merge to the higher taint where ways meet."""
    lo, hi = table
    index = {ins[0]: i for i, ins in enumerate(body)}
    n = len(body)
    succ = []
    for i, (addr, mn, ops, _) in enumerate(body):
        s = []
        t = ec.branch_target(re.sub(r"(\.w|\.n)$", "", mn), ops) if not mn.startswith(".") else None
        if t is not None and t in index:
            s.append(index[t])
        if not ec.ends_flow(mn, ops) and i + 1 < n:
            s.append(i + 1)
        succ.append(s)
    state = [None] * n
    state[0] = {}
    work = [0]
    # Entries nothing reaches (a table branch's cases) start clean too.
    for i in range(n):
        if i and not any(i in s for s in succ):
            state[i] = {}
            work.append(i)
    bad = set()
    while work:
        i = work.pop()
        t = dict(state[i])
        problem = step(t, body[i], img, lo, hi)
        if problem:
            bad.add(f"{problem} at {body[i][0]:#010x} in {name}")
        for s in succ[i]:
            if state[s] is None:
                state[s] = dict(t)
                work.append(s)
            else:
                merged = dict(state[s])
                for r, v in t.items():
                    merged[r] = max(merged.get(r, 0), v)
                if merged != state[s]:
                    state[s] = merged
                    work.append(s)
    for b in sorted(bad):
        ec.fail(msgs, b)


def step(t, ins, img, lo, hi):
    """One instruction on the tainted registers `t` (changed in place); returns what's wrong, if anything."""
    addr, mn, ops, comment = ins
    base_mn = re.sub(r"(\.w|\.n)$", "", mn)
    base_mn = re.sub(ec.COND + "$", "", base_mn) if not base_mn.startswith(("b", "cb")) else base_mn
    o = ec.split_ops(ops)
    d = ec.reg(o[0]) if o else None

    def regs_in(s):
        return [r for r in (ec.reg(x) for x in re.split(r"[\[\],\s!]+", s) if x) if r]

    if base_mn.startswith(("str", "stm", "push", "vstr", "vpush")):
        if base_mn.startswith(("push", "vpush")):
            if any(t.get(r) for r in ec.reglist(ops)):
                return "a register holding the UART table or a port's base is pushed (can't be followed)"
            return None
        if base_mn.startswith("stm"):
            if t.get(d) or any(t.get(r) for r in ec.reglist(o[1] if len(o) > 1 else "")):
                return "a store through or of the UART table / a port's base"
            return None
        nv = 2 if base_mn == "strd" else 1
        vals, rest = o[:nv], ", ".join(o[nv:])
        if any(t.get(ec.reg(v)) for v in vals):
            return "the UART table or a port's base stored to memory (can't be followed)"
        if any(t.get(r) for r in regs_in(rest)):
            return "a store through the UART table or a port's base"
        return None
    if base_mn in ("bl", "blx"):
        if any(t.get(r) for r in ("r0", "r1", "r2", "r3")):
            return "the UART table or a port's base passed to a call (can't be followed)"
        for r in ec.CALL_KILLS:
            t.pop(r, None)
        return None
    if base_mn in ("pop",) or base_mn.startswith("ldm"):
        for r in ec.reglist(o[-1] if o else ""):
            t.pop(r, None)
        if base_mn.startswith("ldm") and t.get(d):
            return "a load-multiple through the UART table or a port's base"
        return None
    if base_mn.startswith("ldr") and len(o) == 2 and o[1].startswith("[pc"):
        m = re.search(r"\(?([0-9a-f]{7,8})", comment)
        v = ec.word(img, int(m.group(1), 16)) if m else None
        if d:
            if v is not None and lo <= v < hi:
                t[d] = 1
            else:
                t.pop(d, None)
        return None
    if base_mn.startswith("ldr"):
        dests = [ec.reg(o[0]), ec.reg(o[1])] if base_mn.startswith("ldrd") else [d]
        rest = ", ".join(o[len(dests):])
        src = max([t.get(r, 0) for r in regs_in(rest)] + [0])
        for r in dests:
            t.pop(r, None)
        if src == 1:
            for r in dests:
                t[r] = 2
        # A register read from a port (src 2) is a plain value. Write-back keeps its base's taint.
        return None
    if base_mn.startswith(("b", "cb", "it", "cmp", "cmn", "tst", "teq", "nop", "dsb", "dmb", "isb", "cps", "msr",
                           "bkpt", "udf", "svc", "wf", "sev", "pld", ".")):
        return None
    if d:
        src = max([t.get(r, 0) for r in (ec.reg(x) for x in o[1:]) if r] + [0])
        if len(o) == 2 and base_mn.startswith(("add", "sub", "orr")):
            src = max(src, t.get(d, 0))  # two-operand form: d is also a source
        t.pop(d, None)
        if src and base_mn.startswith(("mov", "add", "sub", "orr", "and", "bic", "eor", "lsl", "lsr", "asr", "ror")):
            t[d] = src
        elif src:
            return f"the UART table or a port's base through {base_mn} (can't be followed)"
    return None


# The RM-08 images' way into the bootloader (firmware/src/board/rm08_boot.rs), stock's jump (explore_check.STOCK_JUMP)
# with what a power-on leaves: VTOR at 0x08000000 and interrupts unmasked. cpsid i; mov.w r2, #0x08000000;
# ldr r3, =0xE000ED08; str r2, [r3]; dsb; isb; ldr r0, [r2, #4]; movs r1, #0; msr CONTROL, r1; ldr r1, [r2];
# msr MSP, r1; cpsie i; blx r0. The one free byte is the literal's offset, checked to load 0xE000ED08.
BOOT_JUMP = re.compile(re.escape(bytes.fromhex("72b64ff00062")) + b"(.)" + re.escape(bytes.fromhex(
    "4b1a60bff34f8fbff36f8f5068002181f314881168" "81f3088862b68047")), re.S)


def check_boot_jump(img, msgs):
    found = list(BOOT_JUMP.finditer(img))
    if len(found) != 1:
        ec.fail(msgs, f"the bootloader jump found {len(found)} times (want exactly once)")
        return
    m = found[0]
    at = m.start() + 6                                   # the ldr r3, [pc, #imm8 * 4]
    lit = ((at + 4) & ~3) + m.group(1)[0] * 4
    if img[lit:lit + 4] != (0xE000ED08).to_bytes(4, "little"):
        ec.fail(msgs, f"the bootloader jump's VTOR literal at {lit:#x} is {img[lit:lit + 4].hex()}, not 0xE000ED08")


def main(argv):
    if len(argv) not in (2, 3):
        sys.exit(__doc__)
    elf = argv[1]
    if len(argv) == 3:
        img = open(argv[2], "rb").read()
    else:
        with tempfile.NamedTemporaryFile(suffix=".bin") as t:
            subprocess.run([ec.OBJCOPY, "-O", "binary", elf, t.name], check=True)
            img = open(t.name, "rb").read()
    msgs, seen = [], {}
    ec.check_bin(img, elf, msgs)
    check_boot_jump(img, msgs)
    syms = symbols(elf)
    tables = [(a, a + s) for a, s, nm in syms if nm.endswith(UART_TABLE)]
    # explore_check's constant checks; its UART-addresses-in-a-table finding is redone here, the HAL's table allowed
    # (followed below instead).
    words = []
    ec.check_words(img, elf, words)
    msgs += [m for m in words if "a table the follow-through can't see" not in m]
    hdr = subprocess.run([ec.OBJDUMP, "-h", elf], capture_output=True, text=True, check=True).stdout
    for m in re.finditer(r"^\s*\d+\s+(\.\S+)\s+([0-9a-f]+)\s+[0-9a-f]+\s+([0-9a-f]+)", hdr, re.M):
        sec, size, lma = m.group(1), int(m.group(2), 16), int(m.group(3), 16)
        if sec in (".text", ".vector_table") or not ec.APP <= lma < ec.APP + len(img):
            continue
        for o in range(0, size - 3, 4):
            v = int.from_bytes(img[lma - ec.APP + o:lma - ec.APP + o + 4], "little")
            at = lma + o
            for un, base in ec.UARTS.items():
                if base <= v < base + 0x20 and not any(lo <= at < hi for lo, hi in tables):
                    ec.fail(msgs, f"{un} address {v:#x} at {at:#010x} in {sec}, outside {UART_TABLE}")
    for line in subprocess.run([ec.OBJDUMP, "-t", "-C", elf], capture_output=True, text=True, check=True).stdout.splitlines():
        if UART_DRIVER.search(line):
            ec.fail(msgs, f"the firmware's UART driver in the image: {line.strip()}")
    ec.check_symbols(elf, msgs)
    funcs = ec.parse(elf)
    ec.scan(funcs, img, msgs, seen)
    for name in ec.UARTS:
        if seen.get(name):
            ec.fail(msgs, f"{name}: CTRL1 written ({seen[name]}): the reader starts no UART")
    spi_fns = set(seen.get("spi2", []))
    if not spi_fns:
        ec.fail(msgs, "SPI2's data register: no store found, so the check proves nothing")
    for f in spi_fns:
        if SPI_OK not in f:
            ec.fail(msgs, f"SPI2's data register written outside {SPI_OK}: {f}")
    if ec.APP not in [v for v in seen.get("vtor", []) if v is not None]:
        ec.fail(msgs, "VTOR is never seen set to 0x08004000")
    followed = 0
    for lo, hi in tables:
        for name, body in funcs:
            refs = False
            for ins in body:
                m = re.search(r"\(?([0-9a-f]{7,8})", ins[3]) if ins[1].startswith("ldr") and "[pc" in ins[2] else None
                v = ec.word(img, int(m.group(1), 16)) if m else None
                refs |= v is not None and lo <= v < hi
            if refs:
                taint(name, body, img, (lo, hi), msgs)
                followed += 1
    if msgs:
        print("reader_check: FAILED")
        for m in msgs:
            print("  " + m)
        return 1
    print(f"reader_check: ok ({len(funcs)} functions; no UART CTRL1 write, no UART driver; {UART_TABLE} read only in "
          f"{followed} function(s); SPI2 data only in {sorted(spi_fns)}; VTOR 0x08004000; the bootloader jump (VTOR reset, unmasked); "
          f"tags and vectors ok)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
