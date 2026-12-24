"""Read the current Web URL and access code over the selected Pico's USB CDC."""
from pathlib import Path
import argparse
import json
import time
import urllib.parse
import http.client
import ipaddress
import serial
from serial.tools import list_ports


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--serial', required=True, help='RP2350 chip serial (exact USB identity)')
    parser.add_argument('--out', help='Private JSON output; code is not printed')
    parser.add_argument('--timeout', type=float, default=120, help='Maximum wait for USB and Web readiness in seconds')
    parser.add_argument('--status', action='store_true', help='Read selected fields from local /api/status')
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
                    _, marker, data = line.partition(b'USB_WEB_ACCESS ')
                    if not marker:
                        continue
                    try:
                        access = json.loads(data)
                        if not isinstance(access, dict) or access.get('ready') is not True:
                            continue
                        ip = ipaddress.IPv4Address(urllib.parse.urlsplit(access['url']).hostname)
                        if access['url'] != f'http://{ip}/':
                            continue
                        code = access['code']
                        if not (isinstance(code, str) and code.isascii() and code.isdecimal() and len(code) == 6):
                            continue
                    except (ValueError, TypeError, KeyError, AttributeError):
                        continue
                    result = {'version': access.get('version'), 'code_saved': False}
                    if args.status:
                        if not any(ip in ipaddress.ip_network(block) for block in ('10.0.0.0/8', '172.16.0.0/12', '192.168.0.0/16')):
                            raise SystemExit('Only private LAN addresses supported')
                        conn = http.client.HTTPConnection(str(ip), timeout=8)
                        try:
                            conn.request('GET', '/api/status')
                            response = conn.getresponse()
                            if response.status != 200:
                                raise SystemExit(f'HTTP status {response.status}')
                            status = json.loads(response.read(16384))
                            if status['version'] != result['version']:
                                raise SystemExit('USB and HTTP firmware differ')
                            for key in ('uptime_s', 'ota', 'ident', 'tbyb', 'pending', 'ota_checks', 'stack_used', 'stack_total'):
                                result[key] = status.get(key)
                        finally:
                            conn.close()
                    if args.out:
                        output = Path(args.out)
                        output.parent.mkdir(parents=True, exist_ok=True)
                        with output.open('x', encoding='utf-8') as dest:
                            json.dump({'url': access['url'], 'code': code, 'version': result['version'],
                                       'device_serial': args.serial.upper()}, dest)
                        result['code_saved'] = True
                    print(json.dumps(result))
                    return
                if len(buffer) > 8192:
                    buffer.clear()
    raise SystemExit('selected Pico did not return ready USB Web access within timeout')


if __name__ == '__main__':
    main()
