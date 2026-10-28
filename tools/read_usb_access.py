"""Read the current Web URL and access code over the selected Pico's USB CDC."""
from pathlib import Path
import argparse
import json
import time
import urllib.parse
import serial
from serial.tools import list_ports


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--serial', required=True, help='RP2350 chip serial (exact USB identity)')
    parser.add_argument('--out', default='.local/usb-access.json', help='Private JSON output; code is not printed')
    parser.add_argument('--timeout', type=float, default=120, help='Maximum wait for USB and Web readiness in seconds')
    args = parser.parse_args()
    if not 0 < args.timeout <= 300:
        parser.error('--timeout must be in (0, 300]')
    deadline = time.monotonic() + args.timeout
    while time.monotonic() < deadline:
        matches = [port for port in list_ports.comports() if port.vid == 0x2e8a and (port.serial_number or '').upper() == args.serial.upper()]
        if len(matches) > 1:
            raise RuntimeError('ambiguous Pico USB identity')
        if not matches:
            time.sleep(0.25)
            continue
        try:
            stream = serial.Serial(matches[0].device, 115200, timeout=0.25, write_timeout=1)
        except serial.SerialException:
            time.sleep(0.25)
            continue
        with stream:
            buffer = bytearray()
            next_query = 0
            while time.monotonic() < deadline:
                try:
                    if time.monotonic() >= next_query:
                        stream.write(b'WEB_ACCESS\n')
                        next_query = time.monotonic() + 2
                    buffer.extend(stream.read(4096))
                except serial.SerialException:
                    break
                while b'\n' in buffer:
                    line, _, rest = buffer.partition(b'\n')
                    buffer = bytearray(rest)
                    if not line.startswith(b'USB_WEB_ACCESS '):
                        continue
                    try:
                        access = json.loads(line[len(b'USB_WEB_ACCESS '):])
                        url = urllib.parse.urlsplit(access.get('url', ''))
                        code = access.get('code', '')
                        if not access.get('ready'):
                            continue
                        assert url.scheme == 'http' and url.hostname and url.path == '/' and not url.username and not url.password
                        assert code.isascii() and code.isdecimal() and len(code) == 6
                    except (ValueError, TypeError, AssertionError):
                        continue
                    access['device_serial'] = args.serial.upper()
                    access['usb_port'] = matches[0].device
                    output = Path(args.out)
                    output.parent.mkdir(parents=True, exist_ok=True)
                    output.write_text(json.dumps(access, indent=2), encoding='utf-8')
                    print(json.dumps({'ok': True, 'version': access.get('version'), 'url': access['url'],
                        'device_serial': access['device_serial'], 'code_saved': True, 'out': str(output)}))
                    return
                if len(buffer) > 8192:
                    buffer.clear()
    raise SystemExit('selected Pico did not return ready USB Web access within timeout')


if __name__ == '__main__':
    main()
