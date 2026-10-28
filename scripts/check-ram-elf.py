import json
from pathlib import Path
import struct
import sys

if len(sys.argv) < 2:
    raise SystemExit('usage: check-ram-elf.py <RAM ELF> [<RAM ELF> ...]')

for arg in sys.argv[1:]:
    path = Path(arg)
    data = path.read_bytes()
    assert data[:6] == b'\x7fELF\x01\x01', 'Expected ELF32 little endian'
    assert struct.unpack_from('<H', data, 18)[0] == 40, 'Expected an Arm ELF'
    entry, phoff = struct.unpack_from('<II', data, 24)
    phentsize, phnum = struct.unpack_from('<HH', data, 42)
    assert 0x20000000 <= (entry & ~1) < 0x20020000, hex(entry)
    loads = []
    for i in range(phnum):
        kind, offset, vaddr, paddr, filesz, memsz, flags, align = struct.unpack_from('<IIIIIIII', data, phoff + i * phentsize)
        if kind != 1:
            continue
        if memsz:
            assert 0x20000000 <= vaddr and vaddr + memsz <= 0x20082000, ('runtime range', hex(vaddr), memsz)
        if filesz:
            assert 0x20000000 <= paddr and paddr + filesz <= 0x20082000, ('load range', hex(paddr), filesz)
            loads.append({'address': hex(paddr), 'bytes': filesz})
            if paddr == 0x20000000:
                sp, pc = struct.unpack_from('<II', data, offset)
                assert 0x20020000 <= sp <= 0x20082000, hex(sp)
                assert pc & 1 and 0x20000000 <= (pc & ~1) < 0x20020000, hex(pc)
    assert loads, 'No loadable SRAM segments'
    result = {'file': str(path), 'entry': hex(entry), 'sram_only': True, 'loads': loads}
    path.with_suffix('.ram-check.json').write_text(json.dumps(result, indent=2), encoding='utf-8')
    print(json.dumps(result))
