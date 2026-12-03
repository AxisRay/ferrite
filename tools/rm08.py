#!/usr/bin/env python3
"""The RM-08's USB link from a PC: identify the radio, back up its settings flash with the stock firmware, enter
the bootloader, flash a .binX through Radtel's bootloader, pack an image, and Ferrite's console over USB.

    pip install hid            # or: pip install hidapi  (either works; only needed for a real radio)
    python3 tools/rm08.py probe                      # devices, report descriptor, which firmware answers
    python3 tools/rm08.py backup rm08-spi-0000.bin   # stock app: SPI flash 0x0000-0xFFFF, read only
    python3 tools/rm08.py enter-bootloader --yes     # stock app: 'U', the radio restarts into the bootloader
    python3 tools/rm08.py flash FILE.binX            # prints the plan; add --yes to send it
    python3 tools/rm08.py pack image.bin image.binX  # our image -> .binX (checks the C8000 tags, pads with 0xFF)
    python3 tools/rm08.py console '\r' ':' 'help\r'  # Ferrite's terminal over USB: keystrokes, as tools/term.py
    python3 tools/rm08.py console --lines sys flash  # a line console (the reader's): each line + Enter, to its "> "
    python3 tools/rm08.py link-hello                 # Ferrite's link HELLO over USB: version, build, radio model
    python3 tools/ferrite_link.py usb: info          # every link command over USB (usb: is this module's port)
    python3 tools/rm08.py --fake stock backup x.bin  # any command against a simulated radio (also the tests')

Everything here is in tools/RM08-USB.md: the report layout (64 bytes: ID 0xF0, len, cmd, arg BE, data,
CRC-16/XMODEM BE), what was confirmed in stock V0.14's code and what is still a guess.

Read only by construction, apart from `flash`: the tool has no stock write, erase, picture or OTA command at all
('W', 'T'/'X' writes, 0x13 erase, 0x12/0x05/0x06 package writes, 0x10 picture mode), and never sends the
bootloader's handshake outside `flash`. `flash` refuses a file whose tags at 0x3E0 and 0x7E0 aren't "C8000       ",
prints what it will do, and sends nothing without --yes.
"""
import argparse
import glob
import re
import hashlib
import json
import os
import sys
import time
import zipfile

VID, PID = 0x2E3C, 0x5745
REPORT_LEN, REPORT_ID = 64, 0xF0
MAX_DATA = REPORT_LEN - 7
ACK = 0x06
ERRORS = {0xE1: "handshake error", 0xE2: "data error", 0xE3: "address / wrong command", 0xE4: "write error / bad frame"}

# Commands (only read-side ones and the bootloader's; see the module docstring for what's deliberately missing).
HANDSHAKE, CPS_VERSION, CPS_SESSION, CPS_READ, CPS_END, CPS_TO_BOOT = 0x01, 0x02, ord("F"), ord("R"), ord("E"), ord("U")
BL_COUNT, BL_DATA, BL_FINISH = 0x04, 0x03, 0x45
CONSOLE = ord("c")
APP_HELLO, BOOT_HELLO, FERRITE_HELLO = b"PROGRAMC8000U", b"BOOTLOADER", b"FERRITE"

MODEL_TAG = b"C8000       "
TAG_OFFSETS = (0x3E0, 0x7E0)
APP_BASE = 0x08004000
APP_MAX = 0x08100000 - APP_BASE          # 1 MB part less the 16 KB bootloader
PACKET = 56                              # bootloader data bytes per packet
RAM_WINDOWS = (0x8000, 0x8020, 0x9000, 0x9020, 0x9040, 0xB000, 0xB020, 0xB040, 0xB060)
BACKUP_END = 0x10000
READ_LEN = 32


# ---- framing ----

def crc16(data, crc=0):
    for b in data:
        crc ^= b << 8
        for _ in range(8):
            crc = ((crc << 1) ^ 0x1021) & 0xFFFF if crc & 0x8000 else (crc << 1) & 0xFFFF
    return crc


def encode(cmd, arg=0, data=b"", pad=0xFF):
    data = bytes(data)
    if len(data) > MAX_DATA:
        raise ValueError(f"{len(data)} data bytes: at most {MAX_DATA} fit a report")
    body = bytes([cmd]) + arg.to_bytes(2, "big") + data
    r = bytes([REPORT_ID, len(body) + 2]) + body + crc16(body).to_bytes(2, "big")
    return r + bytes([pad]) * (REPORT_LEN - len(r))


class Frame:
    def __init__(self, cmd, arg, data):
        self.cmd, self.arg, self.data = cmd, arg, data

    @property
    def status(self):
        """A reply's status: stock puts it in arg's low byte (V0.14 0x0801D7B0), high byte 0."""
        return self.arg & 0xFF if self.arg >> 8 == 0 else None

    def __repr__(self):
        return f"Frame(cmd={self.cmd:#04x}, arg={self.arg:#06x}, data={self.data.hex()})"


class FrameError(Exception):
    pass


def decode(r):
    r = bytes(r)
    if len(r) < 7:
        raise FrameError(f"short report ({len(r)} bytes)")
    if r[0] != REPORT_ID:
        raise FrameError(f"report ID {r[0]:#04x}, not 0xF0")
    n = r[1]
    if n < 5 or n + 2 > len(r) or n + 2 > REPORT_LEN:
        raise FrameError(f"length byte {n}")
    if crc16(r[2:n]) != int.from_bytes(r[n:n + 2], "big"):
        raise FrameError("CRC mismatch")
    return Frame(r[2], int.from_bytes(r[3:5], "big"), r[5:n])


# ---- .binX (FINDINGS ".binX format"; the same operation decodes and encodes) ----

ENC_START, PHASE, STRIDE, SEG = 0x800, 0x818, 0xA8, 0x38
KEYS = (b"KDHT", b"RBGI", None)
PLAIN_TAIL = 10 * PACKET


def crypt(buf, plain_tail=PLAIN_TAIL):
    out = bytearray(buf)
    for i in range(ENC_START, max(ENC_START, len(out) - plain_tail)):
        key = KEYS[((i - PHASE) % STRIDE) // SEG]
        if key is None:
            continue
        k, p = key[i % 4], out[i]
        if p not in (0x00, 0xFF, k, k ^ 0xFF):
            out[i] = p ^ k
    return bytes(out)


def image_problems(data):
    """Why `data` (a .binX or its decoded image: the first 2 KB are plain in both) can't go to an RM-08."""
    bad = []
    if len(data) <= 0x800:
        return [f"{len(data)} bytes: too short for an image"]
    if len(data) > APP_MAX:
        bad.append(f"{len(data)} bytes: more than the app area ({APP_MAX})")
    for off in TAG_OFFSETS:
        if data[off:off + 12] != MODEL_TAG:
            bad.append(f"tag at {off:#05x} is {data[off:off + 12]!r}, not {MODEL_TAG!r} (not an RM-08 image)")
    sp, reset = int.from_bytes(data[0:4], "little"), int.from_bytes(data[4:8], "little")
    if not 0x20000000 < sp <= 0x20038000:
        bad.append(f"initial stack {sp:#010x} not in SRAM")
    if not (reset & 1 and APP_BASE <= reset < APP_BASE + len(data)):
        bad.append(f"reset vector {reset:#010x} not Thumb code inside the image at {APP_BASE:#010x}")
    return bad


def packets(data):
    """The bootloader's data packets: 56 bytes each, the last zero-padded (Radtel's flasher)."""
    return [data[i:i + PACKET].ljust(PACKET, b"\0") for i in range(0, len(data), PACKET)]


# ---- transports ----

class Timeout(Exception):
    pass


class HidTransport:
    """hidapi through the `hid` module: pyhidapi (`hid.Device`) or cython-hidapi (`hid.device`)."""

    def __init__(self, path=None):
        import hid  # noqa: import here: optional
        self.hid = hid
        devs = list_devices()
        if not devs:
            raise SystemExit(f"no {VID:04X}:{PID:04X} device (is the radio on and the USB-C DATA port connected?)")
        if path is None:
            if len(devs) > 1:
                raise SystemExit("more than one RM-08: pick one with --path (see `probe`)")
            path = devs[0]["path"]
        if hasattr(hid, "Device"):
            self.dev = hid.Device(path=path)
        else:
            self.dev = hid.device()
            self.dev.open_path(path)
        self.path = path

    def write(self, report):
        assert len(report) == REPORT_LEN and report[0] == REPORT_ID
        self.dev.write(bytes(report))

    def read(self, timeout_ms):
        if hasattr(self.hid, "Device"):
            r = self.dev.read(REPORT_LEN, timeout=timeout_ms)
        else:
            r = self.dev.read(REPORT_LEN, timeout_ms)
        if not r:
            raise Timeout()
        r = bytes(r)
        # Some backends drop the report ID of a numbered report; put it back.
        if r[0] != REPORT_ID and len(r) == REPORT_LEN - 1:
            r = bytes([REPORT_ID]) + r
        return r

    def close(self):
        self.dev.close()


def list_devices():
    try:
        import hid
    except ImportError:
        raise SystemExit("needs hidapi for Python: pip install hid (or hidapi), and the hidapi library")
    return [dict(d) for d in hid.enumerate(VID, PID)]


def report_descriptor(dev_info, transport=None):
    """The report descriptor: from sysfs on Linux (no traffic to the radio), else hidapi when it offers it."""
    path = dev_info.get("path", b"")
    path = path.decode() if isinstance(path, bytes) else str(path)
    for rd in glob.glob("/sys/class/hidraw/hidraw*/device/report_descriptor"):
        node = "/dev/" + rd.split("/")[4]
        if node == path:
            with open(rd, "rb") as f:
                return f.read()
    if transport is not None and hasattr(transport.dev, "get_report_descriptor"):
        return bytes(transport.dev.get_report_descriptor())
    return None


def report_ids(desc):
    """(report ID, input bits, output bits, feature bits) from a report descriptor: enough to see report 0xF0."""
    out, rid, size, count, i = {}, 0, 0, 0, 0
    while i < len(desc):
        b = desc[i]
        n = (0, 1, 2, 4)[b & 3]
        val = int.from_bytes(desc[i + 1:i + 1 + n], "little")
        tag = b & 0xFC
        if tag == 0x84:
            rid = val
        elif tag == 0x74:
            size = val
        elif tag == 0x94:
            count = val
        elif tag in (0x80, 0x90, 0xB0):
            k = {0x80: 0, 0x90: 1, 0xB0: 2}[tag]
            out.setdefault(rid, [0, 0, 0])[k] += size * count
        i += 1 + n
    return {r: tuple(v) for r, v in out.items()}


# ---- the simulated radio (the tests' and --fake's) ----

class FakeRM08:
    """The RM-08 as the docs describe it: the stock app (normal mode, CPS mode: V0.14 0x08010E74), the bootloader
    (FINDINGS "USB update protocol") or our image (at32-usbd's console). `faults` inject trouble:
    {"drop": {packet: times}, "error": {packet: code}} for the bootloader, keyed by data packet index or "count",
    "hello", "finish"."""

    def __init__(self, mode="stock", spi=None, faults=None):
        self.mode = mode
        self.spi = spi if spi is not None else bytes((i * 7 + (i >> 8)) & 0xFF for i in range(BACKUP_END))
        self.faults = faults or {}
        self.queue = []
        self.sent = []                  # every report the host wrote
        self.cmds = []                  # (mode, cmd) of each decoded request
        self.state = 0                  # stock: 0 normal, 1-3 CPS
        self.errors = 0
        self.flashed = {}
        self.count = None
        self.finished = False
        self.console_in = b""
        self.link_in = b""             # ferrite: the link's bytes since the last 0x00
        self.connected = False
        self.model = 2                 # ferrite: HELLO's model byte (None: an answer without one)

    def _reply(self, cmd, status, data=b""):
        self.queue.append(encode(cmd, status, data, pad=0))

    def _fault(self, key):
        drops = self.faults.get("drop", {})
        if drops.get(key, 0) > 0:
            drops[key] -= 1
            return "drop"
        errs = self.faults.get("error", {})
        if key in errs:
            return errs.pop(key)
        return None

    def write(self, report):
        assert len(report) == REPORT_LEN, len(report)
        self.sent.append(bytes(report))
        getattr(self, "_" + self.mode)(bytes(report))

    def read(self, timeout_ms):
        if not self.queue:
            raise Timeout()
        return self.queue.pop(0)

    def close(self):
        pass

    def _stock(self, r):
        try:
            f = decode(r)
        except FrameError:
            if self.state:
                self._reply(r[2], 0xE4)
                self.errors += 1
                if self.errors >= 5:
                    self.state = 0
            else:
                self._reply(1, 0xE4)
            return
        self.cmds.append(("stock", f.cmd))
        if self.state == 0:
            if f.data == APP_HELLO:
                self.state = 1
                self._reply(1, ACK)
            else:
                self._reply(1, 0xE4)
        elif self.state == 1:
            if f.cmd == CPS_VERSION:
                self.state = 2
                self._reply(f.cmd, ACK, b"Ver0.14SVer1.00")
            else:
                self._reply(f.cmd, 0xE3)
        elif self.state == 2:
            if f.cmd == CPS_SESSION:
                self.state = 3
                self._reply(f.cmd, ACK, bytes(range(32)))
            elif f.cmd == CPS_TO_BOOT:
                self._reply(f.cmd, ACK)
                self.mode, self.state = "bootloader", 0
            else:
                self._reply(f.cmd, 0xE3)
        elif self.state == 3:
            if f.cmd == CPS_READ:
                a = f.arg
                if a in RAM_WINDOWS:
                    self._reply(f.cmd, ACK, bytes([0xA0 | RAM_WINDOWS.index(a)]) * READ_LEN)
                else:
                    self._reply(f.cmd, ACK, self.spi[a:a + READ_LEN].ljust(READ_LEN, b"\xff"))
            elif f.cmd == CPS_END:
                self._reply(f.cmd, ACK)
                self.state = 0
            # anything else: stock doesn't answer in this state

    def _bootloader(self, r):
        try:
            f = decode(r)
        except FrameError:
            self._reply(0, 0xE2)
            return
        self.cmds.append(("bootloader", f.cmd))
        key = {HANDSHAKE: "hello", BL_COUNT: "count", BL_FINISH: "finish"}.get(f.cmd, f.arg)
        fault = self._fault(key)
        if fault == "drop":
            return
        if fault is not None:
            self._reply(f.cmd, fault)
            return
        if f.cmd == HANDSHAKE:
            self._reply(f.cmd, ACK if f.data == BOOT_HELLO else 0xE1)
        elif f.cmd == BL_COUNT:
            self.count = int.from_bytes(f.data[:2], "big")
            self._reply(f.cmd, ACK)
        elif f.cmd == BL_DATA:
            if self.count is None or f.arg >= self.count or len(f.data) != PACKET:
                self._reply(f.cmd, 0xE3)
                return
            self.flashed[f.arg] = f.data
            self._reply(f.cmd, ACK)
        elif f.cmd == BL_FINISH:
            self.finished = True
            self._reply(f.cmd, ACK)
        else:
            self._reply(f.cmd, 0xE1)

    def _ferrite(self, r):
        try:
            f = decode(r)
        except FrameError:
            self._reply(1, 0xE4)
            return
        self.cmds.append(("ferrite", f.cmd))
        if f.cmd == HANDSHAKE and f.data == APP_HELLO:
            self.connected = True
            self._reply(1, ACK, FERRITE_HELLO)
        elif f.cmd == CPS_TO_BOOT and self.connected:
            self._reply(f.cmd, ACK)
            self.mode = "bootloader"
        elif f.cmd == CONSOLE and (b"\x00" in f.data or self.link_in):
            self._link(f.data)
        elif f.cmd == CONSOLE:
            self.console_in += f.data
            while b"\r" in self.console_in:
                line, self.console_in = self.console_in.split(b"\r", 1)
                out = line + b"\r\n"
                if line.strip() == b"sys":
                    out += b"ferrite-reader rm08 uid 001122334455667788990011\r\n"
                elif line.strip():
                    out += b"unknown command\r\n"
                out += b"> "
                for i in range(0, len(out), MAX_DATA):
                    self.queue.append(encode(CONSOLE, len(self.queue), out[i:i + MAX_DATA], pad=0))
        else:
            self._reply(f.cmd, 0xE3)

    def _link(self, data):
        """Ferrite's link on the console pipe (as on the cable): COBS frames between 0x00s; HELLO answered as the
        RM-08 build answers it (the model byte last), anything else `unknown type`."""
        import ferrite_link as fl
        self.link_in += data
        while b"\x00" in self.link_in:
            raw, _, self.link_in = self.link_in.partition(b"\x00")
            if not raw:
                continue
            fr = fl.cobs_decode(raw)
            ty, seq = fr[0], fr[1]
            if ty == fl.HELLO:
                ver = b"0.9.9-fake"
                pay = bytes([0, fl.PROTOCOL, 224, 1, len(ver)]) + ver + bytes([0x40, 0, 3, 3]) + (0x12345678).to_bytes(4, "little")
                if self.model is not None:
                    pay += bytes([self.model])
            else:
                pay = bytes([2])
            body = bytes([ty | 0x80, seq]) + pay
            out = fl.cobs_encode(body + fl.crc16(body).to_bytes(2, "little")) + b"\x00"
            for i in range(0, len(out), MAX_DATA):
                self.queue.append(encode(CONSOLE, len(self.queue), out[i:i + MAX_DATA], pad=0))

    @property
    def image(self):
        return b"".join(self.flashed[i] for i in sorted(self.flashed))


# ---- the conversation ----

class Radio:
    def __init__(self, transport, log=None, timeout_ms=1000):
        self.t = transport
        self.log = log or (lambda s: None)
        self.timeout_ms = timeout_ms

    def request(self, cmd, arg=0, data=b"", tries=1):
        """Sends one report and returns the decoded reply; resends on silence, `tries` sends in all."""
        report = encode(cmd, arg, data)
        for n in range(tries):
            self.t.write(report)
            try:
                return decode(self.t.read(self.timeout_ms))
            except Timeout:
                self.log(f"no reply to {cmd:#04x} arg {arg:#06x} (send {n + 1} of {tries})")
        raise Timeout(f"no reply to command {cmd:#04x} arg {arg:#06x} after {tries} sends")

    def drain(self):
        try:
            while True:
                self.t.read(50)
        except Timeout:
            pass


def expect_ack(f, cmd, what):
    if f.cmd != cmd or f.status != ACK:
        st = f.status
        why = ERRORS.get(st, f"status {st:#04x}" if st is not None else f"arg {f.arg:#06x}")
        raise SystemExit(f"{what}: unexpected reply {f!r} ({why}); stopped")
    return f


def identify(radio):
    """Sends the CPS handshake only. Returns ("ferrite"|"stock"|"other", reply). Stock enters CPS mode on it."""
    try:
        f = radio.request(HANDSHAKE, 0, APP_HELLO)
    except Timeout:
        return "silent", None
    if f.status == ACK and f.data.startswith(FERRITE_HELLO):
        return "ferrite", f
    if f.status == ACK and not f.data:
        return "stock", f
    return "other", f


def cps_open(radio):
    kind, f = identify(radio)
    if kind != "stock":
        raise SystemExit(f"the stock app didn't answer the CPS handshake as V0.14 does ({kind}: {f!r}); stopped")
    v = expect_ack(radio.request(CPS_VERSION), CPS_VERSION, "version")
    return v.data


def cps_session(radio):
    return expect_ack(radio.request(CPS_SESSION), CPS_SESSION, "session (F)").data


def cps_close(radio):
    expect_ack(radio.request(CPS_END), CPS_END, "end (E)")


def backup(radio, log=print, progress=None):
    """SPI flash 0x0000-0xFFFF through stock's 'R': 2,048 reads of 32 bytes. Returns (data, info)."""
    version = cps_open(radio)
    session = cps_session(radio)
    out = bytearray()
    t0 = time.time()
    for addr in range(0, BACKUP_END, READ_LEN):
        f = radio.request(CPS_READ, addr, tries=3)
        if f.cmd != CPS_READ or f.status != ACK or len(f.data) != READ_LEN:
            raise SystemExit(f"read {addr:#06x}: unexpected reply {f!r}; stopped (framing is inferred, see RM08-USB.md)")
        out += f.data
        if progress and addr % 0x1000 == 0:
            progress(addr)
    cps_close(radio)
    info = {
        "what": "RM-08 SPI flash 0x0000-0xFFFF read with stock 'R' (32 bytes per request)",
        "version": version.decode("ascii", "replace"),
        "session_F": session.hex(),
        "sha256": hashlib.sha256(out).hexdigest(),
        "seconds": round(time.time() - t0, 1),
        "not_flash": {f"{a:#06x}": {"len": READ_LEN, "note": "a RAM structure stock returns instead of flash"}
                      for a in RAM_WINDOWS},
    }
    info["not_flash"]["0x9040"]["note"] += "; only the first 6 bytes are set (the rest echo the request buffer)"
    return bytes(out), info


def flash(radio, data, log=print):
    pk = packets(data)
    f = radio.request(HANDSHAKE, 0, BOOT_HELLO, tries=4)
    if f.status in ERRORS:
        raise SystemExit(f"handshake refused: {ERRORS[f.status]}")
    log(f"bootloader answered the handshake ({f!r})")
    send_acked(radio, BL_COUNT, 0, len(pk).to_bytes(2, "big"), "packet count")
    t0 = time.time()
    for i, p in enumerate(pk):
        send_acked(radio, BL_DATA, i, p, f"packet {i}")
        if i % 500 == 0:
            log(f"  {i}/{len(pk)}")
    send_acked(radio, BL_FINISH, 0, b"", "finish")
    log(f"sent {len(pk)} packets in {time.time() - t0:.1f} s")
    return len(pk)


def send_acked(radio, cmd, arg, data, what, tries=4):
    """Stop-and-wait as Radtel's flasher: a reply within ~1 s, else resend; 3 resends at most. A data error (E2)
    is resent too (counted); any other error or reply stops."""
    report = encode(cmd, arg, data)
    for n in range(tries):
        radio.t.write(report)
        try:
            f = decode(radio.t.read(radio.timeout_ms))
        except Timeout:
            radio.log(f"{what}: no reply, resending ({n + 1}/{tries})")
            continue
        except FrameError as e:
            raise SystemExit(f"{what}: bad reply ({e}); stopped")
        if f.status == ACK:
            return f
        if f.status == 0xE2:
            radio.log(f"{what}: data error, resending ({n + 1}/{tries})")
            continue
        why = ERRORS.get(f.status, f"unexpected reply {f!r}")
        raise SystemExit(f"{what}: {why}; stopped")
    raise SystemExit(f"{what}: no acknowledgement after {tries} sends; stopped")


class UsbPort:
    """Ferrite's console pipe as a byte stream: what the radio's programming cable is on an RT-950. Bytes out go in
    CONSOLE reports of up to 57 (`arg` counting them), bytes in are CONSOLE reports' data; anything else that comes
    is set aside in `other`. The session must be open (`identify` said "ferrite"). Shaped as ferrite_link's ports
    (`write`, `read`, `buf`, `baud`, `close`), so the whole link protocol runs over it (`ferrite_link.py usb: ...`)."""

    def __init__(self, radio, read_ms=50):
        self.radio, self.read_ms = radio, read_ms
        self.seq = 0
        self.buf = bytearray()
        self.other = []

    def write(self, b):
        for i in range(0, len(b), MAX_DATA):
            self.radio.t.write(encode(CONSOLE, self.seq, b[i:i + MAX_DATA]))
            self.seq = (self.seq + 1) & 0xFFFF

    def read(self):
        """What has come (waiting up to `read_ms` for the first report, then taking whatever else is there)."""
        got, wait = b"", self.read_ms
        while True:
            try:
                f = decode(self.radio.t.read(wait))
            except Timeout:
                return got
            except FrameError:
                continue
            if f.cmd == CONSOLE:
                got += f.data
                wait = 1
            else:
                self.other.append(f)

    def baud(self, rate):
        pass  # no rate on USB: the radio takes BAUD's answer and changes nothing

    def close(self):
        self.radio.t.close()


def usb_port(path=None):
    """ferrite_link's `usb:` port: the one RM-08 (or `path`), its session opened."""
    radio = Radio(HidTransport(path))
    kind, f = identify(radio)
    if kind != "ferrite":
        raise SystemExit(f"not Ferrite on the RM-08's USB ({kind}); the link needs our image")
    return UsbPort(radio)


ANSI = re.compile(rb"\x1b\[[0-9;?]*[A-Za-z]")


def terminal(radio, keys, out=None, idle_ms=1500):
    """Ferrite's terminal over USB, as tools/term.py drives it over the cable: each of `keys` is sent as typed
    (Python escapes: '\\r' Enter, '\\x1b' Esc; in auto, Enter opens the terminal), then what comes back until
    it has been quiet for `idle_ms` is printed with the ANSI codes taken out."""
    out = out or sys.stdout
    kind, f = identify(radio)
    if kind != "ferrite":
        raise SystemExit(f"not a Ferrite image ({kind}); the terminal needs ours")
    port = UsbPort(radio)
    for k in keys:
        b = k.encode().decode("unicode_escape").encode("latin1")
        port.write(b)
        got, quiet = b"", time.time() + idle_ms / 1000
        while time.time() < quiet:
            more = port.read()
            if more:
                got += more
                quiet = time.time() + idle_ms / 1000
        txt = ANSI.sub(b" ", got).decode("latin1")
        out.write(f"--- sent {b!r}: {len(got)} bytes\n")
        out.write("".join(ln.rstrip() + "\n" for ln in re.split(r"[\r\n]+", txt) if ln.strip()))
    out.flush()


def link_hello(radio, out=None):
    """Ferrite's link HELLO over USB (ferrite_link's Link over UsbPort): the answer and the radio's model.
    Returns the model id (1 when the answer has no model byte: an RT-950 Pro's)."""
    out = out or sys.stdout
    import ferrite_link as fl
    kind, f = identify(radio)
    if kind != "ferrite":
        raise SystemExit(f"not a Ferrite image ({kind}); the link needs ours")
    link = fl.Link(UsbPort(radio))
    hello = link.hello(b"rm08.py")
    ver, rest = fl.text(hello[3:])
    model = fl.hello_model(rest)
    gen = int.from_bytes(rest[4:8], "little") if len(rest) >= 8 else None
    out.write(f"protocol {hello[0]}, max payload {hello[1]}, may go on {bool(hello[2])}, firmware {ver}, build "
              f"{fl.build_name(rest)}, caps {rest[1] if len(rest) > 1 else 0:#04x}, layouts "
              f"{tuple(rest[2:4])}, lists generation {gen:#010x}\n" if gen is not None else f"answer {hello.hex()}\n")
    out.write(f"radio: {fl.MODELS.get(model, 'unknown')} (model byte {model}"
              f"{', none sent' if len(rest) <= 8 else ''})\n")
    out.flush()
    return model


def console(radio, lines, out=None, idle_ms=1500):
    out = out or sys.stdout
    kind, f = identify(radio)
    if kind != "ferrite":
        raise SystemExit(f"not a Ferrite image ({kind}); the console needs ours")
    seq = 0
    for line in lines:
        b = line.encode() + b"\r"
        for i in range(0, len(b), MAX_DATA):
            radio.t.write(encode(CONSOLE, seq, b[i:i + MAX_DATA]))
            seq = (seq + 1) & 0xFFFF
        text = b""
        deadline = time.time() + idle_ms / 1000
        while not text.endswith(b"> "):
            try:
                g = decode(radio.t.read(100))
            except Timeout:
                if time.time() > deadline:
                    break
                continue
            if g.cmd == CONSOLE:
                text += g.data
                deadline = time.time() + idle_ms / 1000
        out.write(text.decode("ascii", "replace"))
    out.flush()


# ---- the commands ----

def stock_binx_from_zip(zpath):
    with zipfile.ZipFile(zpath) as z:
        name = next(n for n in z.namelist() if n.lower().endswith(".binx"))
        return z.read(name)


def open_transport(args):
    if args.fake:
        return FakeRM08(args.fake)
    return HidTransport(args.path)


def cmd_probe(args):
    if args.fake:
        devs = [{"path": "fake", "serial_number": "FAKE", "manufacturer_string": "USBHID ",
                 "product_string": "Custom HID"}]
    else:
        devs = list_devices()
    if not devs:
        print(f"no {VID:04X}:{PID:04X} device")
        return 1
    for d in devs:
        print(f"{VID:04X}:{PID:04X} at {d.get('path')!r}: manufacturer {d.get('manufacturer_string')!r}, product "
              f"{d.get('product_string')!r}, serial {d.get('serial_number')!r}, interface {d.get('interface_number')}")
    t = open_transport(args)
    try:
        desc = None if args.fake else report_descriptor(devs[0], t)
        if desc:
            ids = report_ids(desc)
            print(f"report descriptor, {len(desc)} bytes: {desc.hex()}")
            for rid, (i, o, fe) in sorted(ids.items()):
                print(f"  report {rid:#04x}: input {i // 8} bytes, output {o // 8}, feature {fe // 8}")
            if ids.get(0xF0, (0, 0, 0))[:2] != (63 * 8, 63 * 8):
                print("  report 0xF0 is not 63 bytes each way: not the layout stock V0.14 declares")
        elif not args.fake:
            print("report descriptor: not readable here (Linux sysfs or a newer hidapi gives it)")
        if args.no_handshake:
            return 0
        r = Radio(t, log=print)
        kind, f = identify(r)
        if kind == "ferrite":
            print(f"Ferrite image: {f.data.decode('ascii', 'replace')}")
        elif kind == "stock":
            v = expect_ack(r.request(CPS_VERSION), CPS_VERSION, "version").data
            s = cps_session(r)
            cps_close(r)
            print(f"stock app: version {v.decode('ascii', 'replace')!r}; session block {s.hex()}")
        else:
            print(f"no CPS answer ({kind}: {f!r}): the bootloader, most likely. Its own handshake ('BOOTLOADER') "
                  "is only sent by `flash`.")
    finally:
        t.close()
    return 0


def cmd_backup(args):
    t = open_transport(args)
    try:
        data, info = backup(Radio(t, log=print), progress=lambda a: print(f"  {a:#06x}", end="\r"))
    finally:
        t.close()
    print()
    with open(args.out, "wb") as f:
        f.write(data)
    side = os.path.splitext(args.out)[0] + ".json"
    with open(side, "w") as f:
        json.dump(info, f, indent=1)
    print(f"{args.out}: {len(data)} bytes, sha256 {info['sha256']}; {side}: which windows are RAM, not flash")
    return 0


def cmd_enter_bootloader(args):
    print("sends the CPS handshake, the version request (stock) or nothing more (Ferrite), then 'U': the app "
          "acknowledges and jumps to the bootloader (stock V0.14 0x08010F76; Ferrite through a reset, the same jump). "
          "The radio then waits for an update; switching it off and on returns to the app.")
    if not args.yes:
        print("nothing sent: add --yes")
        return 1
    t = open_transport(args)
    try:
        r = Radio(t, log=print)
        kind, f = identify(r)
        if kind == "stock":
            expect_ack(r.request(CPS_VERSION), CPS_VERSION, "version")
        elif kind != "ferrite":
            raise SystemExit(f"neither the stock app nor Ferrite answered the handshake ({kind}: {f!r}); stopped")
        # Ferrite: 'U' straight after the handshake (it answers the version request 0xE3)
        expect_ack(r.request(CPS_TO_BOOT), CPS_TO_BOOT, "enter bootloader (U)")
    finally:
        t.close()
    print("acknowledged: the radio is in its bootloader now")
    return 0


def plan_lines(path, data):
    n = len(packets(data))
    tail = data[-1024:]
    yield f"file {path}: {len(data)} bytes, sha256 {hashlib.sha256(data).hexdigest()}"
    yield f"tags at 0x3E0 and 0x7E0: {MODEL_TAG.decode()!r} (RM-08 / BT-C8000)"
    yield (f"reset vector {int.from_bytes(data[4:8], 'little'):#010x}, stack "
           f"{int.from_bytes(data[0:4], 'little'):#010x}; app area from {APP_BASE:#010x}")
    yield (f"to the radio's bootloader (2E3C:5745, it must be in the bootloader already): handshake 'BOOTLOADER', "
           f"count {n}, {n} data packets of {PACKET} bytes (the last zero-padded), finish 0x45")
    yield "the file goes as it is on disk (the bootloader decrypts it); the stock app is replaced"
    if tail != b"\xff" * len(tail):
        yield "note: the file doesn't end in 1 KB of 0xFF (stock's don't either; ours from `pack` do)"
    yield "recovery if it goes wrong: Radtel's flasher with the stock V0.14 .binX (the bootloader lives below 0x08004000, outside what it writes)"


def cmd_flash(args):
    with open(args.file, "rb") as f:
        data = f.read()
    bad = image_problems(data)
    if bad:
        for b in bad:
            print("refused:", b)
        return 2
    for line in plan_lines(args.file, data):
        print(line)
    if not args.yes:
        print("nothing sent: add --yes to flash")
        return 1
    t = open_transport(args)
    try:
        flash(Radio(t, log=print), data)
    finally:
        t.close()
    return 0


def cmd_pack(args):
    with open(args.image, "rb") as f:
        img = f.read()
    if img[:4] == b"\x7fELF":
        raise SystemExit("an ELF: make a flat binary first (llvm-objcopy -O binary)")
    bad = image_problems(img)
    if bad:
        for b in bad:
            print("refused:", b)
        return 2
    pad = 1024 + (-(len(img) + 1024)) % PACKET
    out = crypt(img + b"\xff" * pad)
    assert crypt(out) == img + b"\xff" * pad
    with open(args.out, "wb") as f:
        f.write(out)
    print(f"{args.out}: {len(out)} bytes ({len(out) // PACKET} packets), {pad} bytes of 0xFF padding")
    return 0


def cmd_console(args):
    t = open_transport(args)
    try:
        keys = args.keys or [ln.rstrip("\n") + ("" if args.lines else "\r") for ln in sys.stdin]
        if args.lines:
            console(Radio(t, log=print), keys)
        else:
            terminal(Radio(t, log=print), keys)
    finally:
        t.close()
    return 0


def cmd_link_hello(args):
    t = open_transport(args)
    try:
        link_hello(Radio(t, log=print))
    finally:
        t.close()
    return 0


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--fake", choices=("stock", "bootloader", "ferrite"), help="a simulated radio, no USB")
    ap.add_argument("--path", help="the hidapi path of the radio (when more than one is connected)")
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("probe", help="devices, report descriptor, which firmware answers")
    p.add_argument("--no-handshake", action="store_true", help="only list and read the descriptor")
    p.set_defaults(fn=cmd_probe)
    p = sub.add_parser("backup", help="stock app: SPI flash 0x0000-0xFFFF with 'R' (read only)")
    p.add_argument("out")
    p.set_defaults(fn=cmd_backup)
    p = sub.add_parser("enter-bootloader", help="stock app: 'U'")
    p.add_argument("--yes", action="store_true")
    p.set_defaults(fn=cmd_enter_bootloader)
    p = sub.add_parser("flash", help="a .binX through Radtel's bootloader")
    p.add_argument("file")
    p.add_argument("--yes", action="store_true")
    p.set_defaults(fn=cmd_flash)
    p = sub.add_parser("pack", help="flat image (0x08004000) -> .binX")
    p.add_argument("image")
    p.add_argument("out")
    p.set_defaults(fn=cmd_pack)
    p = sub.add_parser("console", help="Ferrite's terminal over USB (our image): keystrokes, as tools/term.py")
    p.add_argument("keys", nargs="*", help="keystroke strings ('\\r' Enter, '\\x1b' Esc); stdin's lines when none")
    p.add_argument("--lines", action="store_true", help="a line console (the reader's): each line + Enter, to '> '")
    p.set_defaults(fn=cmd_console)
    p = sub.add_parser("link-hello", help="Ferrite's link HELLO over USB: version, build, the radio's model")
    p.set_defaults(fn=cmd_link_hello)
    args = ap.parse_args(argv)
    return args.fn(args)


if __name__ == "__main__":
    sys.exit(main())
