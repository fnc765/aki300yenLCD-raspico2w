"""Read fixed-gray RAM diagnostic state from one exact Pico USB identity."""
import argparse
import json
from pathlib import Path
import re
import time

import serial
from serial.tools import list_ports

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--serial', required=True)
parser.add_argument('--mode', choices=['A', 'B'], required=True)
parser.add_argument('--board', choices=['legacy', 's12+'], help='Expected wiring (S18 uses s12+)')
parser.add_argument('--seconds', type=float, default=12)
parser.add_argument('--out', required=True, help='Output JSON path; detailed records use the same stem')
args = parser.parse_args()
if not re.fullmatch(r'[0-9A-Fa-f]{16}', args.serial) or not 6 <= args.seconds <= 55:
    parser.error('Use a 16-digit chip serial and a duration of 6..55 seconds')

deadline = time.monotonic() + args.seconds
records = []
mode = fallback = None
first = last = None
interrupted = False
while time.monotonic() < deadline:
    ports = [p for p in list_ports.comports() if p.vid == 0x2e8a and (p.serial_number or '').upper() == args.serial.upper()]
    if len(ports) > 1:
        raise SystemExit('Ambiguous USB identity')
    if not ports:
        interrupted |= bool(records)
        time.sleep(.2)
        continue
    try:
        with serial.Serial(ports[0].device, 115200, timeout=.2, write_timeout=1) as stream:
            buffer = bytearray()
            next_query = 0
            while time.monotonic() < deadline:
                if time.monotonic() >= next_query:
                    stream.write(b'WEB_ACCESS\n')
                    next_query = time.monotonic() + 1
                buffer.extend(stream.read(4096))
                while b'\n' in buffer:
                    line, _, rest = buffer.partition(b'\n')
                    buffer = bytearray(rest)
                    text = line.decode('utf-8', errors='replace').strip()
                    if text.startswith('USB_WEB_ACCESS '):
                        interrupted = True
                        fallback = json.loads(text[len('USB_WEB_ACCESS '):]).get('version')
                    elif text.startswith(('LCD_GRAY_STATUS ', 'LCD_GRAY ')):
                        record = dict(re.findall(r'(\w+)=([^ ]+)', text))
                        mode = record.get('mode')
                        records.append(record)
                        if text.startswith('LCD_GRAY_STATUS '):
                            point = (time.monotonic(), int(record['frames']))
                            if first is None:
                                first = point
                            last = point
                if len(buffer) > 8192:
                    buffer.clear()
    except serial.SerialException:
        interrupted |= bool(records)
        time.sleep(.2)

periodic = [r for r in records if 'front_crc' in r]
status = [r for r in records if 'phase_reset' in r]
boards = sorted({r.get('board', '') for r in records})
frames = [int(r['frames']) for r in periodic]
advancing = len(frames) >= 2 and all(
    0 < (b - a) % (1 << 32) < 1 << 31 for a, b in zip(frames, frames[1:]))
summary = {
    'serial': args.serial.upper(), 'mode': mode, 'fallback_version': fallback,
    'periodic_samples': len(periodic),
    'status_samples': len(status), 'boards': boards,
    'advancing': advancing, 'interrupted': interrupted,
    'front_crcs': sorted({r['front_crc'] for r in periodic}),
    'unchanged': bool(periodic) and all(r['unchanged'] == 'true' for r in periodic),
    'dma_errors': sorted({r['dma_errors'] for r in records}),
    'txstall_bits': [int(r['txstall_bits']) for r in periodic],
    'updates': sorted({r['updates'] for r in records}),
}
if first and last and last[0] > first[0]:
    summary['scan_fps_host_estimate'] = round(((last[1] - first[1]) % (1 << 32)) / (last[0] - first[0]), 2)
output = Path(args.out)
output.parent.mkdir(parents=True, exist_ok=True)
output.write_text(json.dumps(summary, indent=2), encoding='utf-8')
output.with_name(output.stem + '-records.json').write_text(json.dumps(records, indent=2), encoding='utf-8')
print(json.dumps(summary))
if not (not interrupted and advancing and summary['unchanged']
        and len(boards) == 1 and boards[0] in ('legacy', 's12+')
        and (not args.board or boards == [args.board])
        and all(r.get('mode') == args.mode for r in records)
        and status and all(r.get('ram') == 'true' and r['phase_reset'] == str(args.mode == 'B').lower()
                           for r in status)
        and len(summary['front_crcs']) == 1 and summary['dma_errors'] == ['00000000']
        and summary['updates'] == ['0']):
    raise SystemExit('Diagnostic state did not satisfy the fixed-frame checks')
