"""Validate the RP2350 SRAM layout before allowing a USB diagnostic load."""
import json
from pathlib import Path
import struct
import sys

BASE, DATA, END = 0x20000000, 0x20020000, 0x20082000


def check(path):
    data = path.read_bytes()

    def require(condition, message):
        # This is a precondition for picotool, including under python -O.
        if not condition:
            raise SystemExit(f"{path}: {message}")

    require(len(data) >= 52 and data[:6] == b"\x7fELF\x01\x01", "expected little-endian ELF32")
    require(struct.unpack_from("<HH", data, 16) == (2, 40), "expected an Arm executable")
    entry, phoff = struct.unpack_from("<II", data, 24)
    size, count = struct.unpack_from("<HH", data, 42)
    require(size == 32 and phoff + count * size <= len(data), "invalid program headers")
    require(entry & 1 and BASE <= entry < DATA, "entry outside Thumb SRAM code")
    loads = []
    has_vectors = has_entry = False
    for i in range(count):
        kind, offset, vaddr, paddr, filesz, memsz, flags, _ = struct.unpack_from(
            "<8I", data, phoff + i * size)
        if kind != 1:  # PT_LOAD
            continue
        require(filesz <= memsz and offset + filesz <= len(data), "invalid segment size")
        require(BASE <= vaddr and vaddr + memsz <= END, "runtime range outside SRAM")
        if not filesz:
            continue
        require(BASE <= paddr and paddr + filesz <= DATA, "load outside first 128 KiB of SRAM")
        for load in loads:
            start = int(load["address"], 16)
            require(paddr + filesz <= start or paddr >= start + load["bytes"], "overlapping loads")
        loads.append({"address": hex(paddr), "bytes": filesz})
        if paddr == BASE:
            require(filesz >= 8 and vaddr == BASE, "invalid vector table")
            sp, pc = struct.unpack_from("<II", data, offset)
            require(DATA < sp <= END and sp % 8 == 0, "invalid initial stack pointer")
            require(pc == entry, "reset vector does not match entry")
            has_vectors = True
        if flags & 1 and vaddr == paddr and paddr <= (entry & ~1) < paddr + filesz:
            has_entry = True
    require(has_vectors and has_entry, "missing SRAM vectors or executable entry")
    return {"file": str(path), "entry": hex(entry), "sram_only": True, "loads": loads}


if __name__ == "__main__":
    if len(sys.argv) < 2:
        raise SystemExit("usage: check-ram-elf.py <RAM ELF> [<RAM ELF> ...]")
    for arg in sys.argv[1:]:
        path = Path(arg)
        result = check(path)
        path.with_suffix(".ram-check.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
        print(json.dumps(result))
