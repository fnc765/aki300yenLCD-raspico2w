"""Generate exact 400x96 LCD scan words plus previews for rgb444_compare.

Requires Pillow. No network or private SD-card images. Existing sample landscapes
are synthetic. .bin is LE u32 PIO data, not a BMP: R0/B0 must NOT pass through
the normal RGB565 decoder again after reducing the color depth.
"""

from pathlib import Path
import argparse
import hashlib
import json
import struct

from PIL import Image, ImageDraw, ImageFont, ImageOps

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target" / "rgb444-test"
W, H = 400, 96
TOP, LABEL, PANEL = 12, 12, 132
BODY_H = H - TOP - LABEL
MODES = ("565", "444-gnd", "444-replicated")
LABELS = ("RGB565 CURRENT", "RGB444 GND", "RGB444 FULL")
BAYER = ((0, 8, 2, 10), (12, 4, 14, 6), (3, 11, 1, 9), (15, 7, 13, 5))
FONT = ImageFont.load_default()


def rgb565_to_666(c):
    r, g, b = (c >> 11) & 31, (c >> 5) & 63, c & 31
    return ((r << 1) | (r >> 4), g, (b << 1) | (b >> 4))


def base_color(rgb, x=0, y=0, dither=False):
    r, g, b = rgb
    if dither:
        t = BAYER[y & 3][x & 3] * 16 + 8
        r, g, b = (r * 31 + t) // 255, (g * 63 + t) // 255, (b * 31 + t) // 255
    else:
        r, g, b = r >> 3, g >> 2, b >> 3
    return rgb565_to_666((r << 11) | (g << 5) | b)


def reduce_color(rgb6, mode):
    if mode == "565":
        return rgb6
    if mode == "444-gnd":
        return tuple(v & 0x3C for v in rgb6)
    if mode == "444-replicated":
        return tuple((v & 0x3C) | (v >> 4) for v in rgb6)
    raise ValueError(mode)


def reverse6(v):
    return int(f"{v:06b}"[::-1], 2)


def scan_word(rgb6):
    r, g, b = rgb6
    return (reverse6(r) << 12) | (reverse6(g) << 6) | reverse6(b)


def expand6(v):
    return (v << 2) | (v >> 4)


def mix(a, b, t):
    return tuple(round(x + (y - x) * t) for x, y in zip(a, b))


def ramps(width, height):
    im = Image.new("RGB", (width, height))
    for y in range(height):
        band = min(3, y * 4 // height)
        for x in range(width):
            v = round(x * 255 / (width - 1))
            im.putpixel((x, y), ((v, v, v), (v, 0, 0), (0, v, 0), (0, 0, v))[band])
    return im


def tones(width, height):
    im = Image.new("RGB", (width, height))
    pairs = (
        ((0, 0, 0), (56, 56, 56)),
        ((90, 40, 25), (255, 226, 200)),
        ((110, 170, 220), (239, 248, 255)),
        ((120, 120, 120), (255, 255, 255)),
    )
    for y in range(height):
        a, b = pairs[min(3, y * 4 // height)]
        for x in range(width):
            im.putpixel((x, y), mix(a, b, x / (width - 1)))
    return im


def sample(name, width, height):
    with Image.open(ROOT / "tools" / "ui-sim" / "samples" / name) as image:
        return ImageOps.fit(image.convert("RGB"), (width, height), method=Image.Resampling.LANCZOS)


def text(image, xy, value):
    draw = ImageDraw.Draw(image)
    left, top, right, bottom = draw.textbbox(xy, value, font=FONT)
    if not (0 <= left < right <= image.width and 0 <= top < bottom <= LABEL):
        raise ValueError(f"Label outside its 12-pixel band: {value}")
    draw.text(xy, value, font=FONT, fill=(255, 255, 255))


def quantize(image, mode, dither_from=None):
    result = []
    for y in range(image.height):
        for x in range(image.width):
            c = base_color(image.getpixel((x, y)), x, y,
                           dither_from is not None and y >= dither_from)
            result.append(reduce_color(c, mode))
    return result


def triptych(number, title, body, photo=False):
    canvas = Image.new("RGB", (W, H), (0, 0, 0))
    text(canvas, (2, 0), f"{number:02d}/08  {title}  |  8 SEC")
    colors = quantize(canvas, "565")
    for column, (mode, label) in enumerate(zip(MODES, LABELS)):
        panel = Image.new("RGB", (PANEL, H - TOP), (0, 0, 0))
        text(panel, (2, 0), label)
        panel.paste(body, (0, LABEL))
        values = quantize(panel, mode, LABEL if photo else None)
        for y in range(H - TOP):
            at = (y + TOP) * W + column * (PANEL + 2)
            colors[at:at + PANEL] = values[y * PANEL:(y + 1) * PANEL]
    return colors


def fullscreen(number, mode):
    image = Image.new("RGB", (W, H), (0, 0, 0))
    text(image, (2, 0), f"{number:02d}/08  {LABELS[MODES.index(mode)]}  |  SAME SCENE 5 SEC")
    image.paste(sample("SUNSET.BMP", W, H - TOP), (0, TOP))
    return quantize(image, mode, TOP)


def pin_test(label, body, photo=False):
    image = Image.new("RGB", (W, H), (0, 0, 0))
    text(image, (2, 0), f"RGB565 / 16 RGB OUT / {label}")
    image.paste(body, (0, TOP))
    return quantize(image, "565", TOP if photo else None)


def verify_quantization():
    # The grounded case must clear the actual LCD input bits, including R/B
    # low bits that the normal scanout would otherwise replicate from the MSB.
    for c in range(65536):
        baseline = rgb565_to_666(c)
        # Rewiring R0 to R5 and B0 to B5 reproduces every baseline value.
        assert baseline[0] & 1 == baseline[0] >> 5
        assert baseline[2] & 1 == baseline[2] >> 5
        grounded = reduce_color(baseline, "444-gnd")
        replicated = reduce_color(baseline, "444-replicated")
        assert all((v & 3) == 0 for v in grounded)
        assert all((v >> 2) == (original >> 2) for v, original in zip(grounded, baseline))
        assert all((v & 3) == (v >> 4) for v in replicated)
        assert scan_word(baseline) < (1 << 18)
    assert {v & 60 for v in range(64)} == set(range(0, 64, 4))
    assert len({(v & 60) | (v >> 4) for v in range(64)}) == 16
    assert reduce_color((63, 63, 63), "444-gnd") == (60, 60, 60)
    assert reduce_color((63, 63, 63), "444-replicated") == (63, 63, 63)
    assert scan_word((0, 0, 32)) == 1   # B5 -> GP2 / word bit 0
    assert scan_word((1, 0, 0)) == 1 << 17  # R0 -> GP19 / word bit 17


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rgb565-pins", action="store_true",
                        help="generate the three 16-output hardware-test pages")
    args = parser.parse_args()
    if not __debug__:
        raise SystemExit("Run without -O to enable scan word checks")
    verify_quantization()
    out = ROOT / "target" / "rgb565-pins" if args.rgb565_pins else OUT
    out.mkdir(parents=True, exist_ok=True)
    if args.rgb565_pins:
        frames = [
            ("01-ramps", 8, pin_test("RAMPS", ramps(W, H - TOP))),
            ("02-tones", 8, pin_test("TONES", tones(W, H - TOP))),
            ("03-sunset", 8, pin_test("SUNSET", sample("SUNSET.BMP", W, H - TOP), True)),
        ]
    else:
        frames = [
            ("01-ramps", 8, triptych(1, "GRAY / RED / GREEN / BLUE", ramps(PANEL, BODY_H))),
            ("02-tones", 8, triptych(2, "DARK / SKIN TONES / SKY / WHITE", tones(PANEL, BODY_H))),
            ("03-sunset", 8, triptych(3, "SYNTHETIC SUNSET", sample("SUNSET.BMP", PANEL, BODY_H), True)),
            ("04-clouds", 8, triptych(4, "SYNTHETIC CLOUDS", sample("CLOUDS.BMP", PANEL, BODY_H), True)),
            ("05-bokeh", 8, triptych(5, "SYNTHETIC BOKEH", sample("BOKEH.BMP", PANEL, BODY_H), True)),
            ("06-full-565", 5, fullscreen(6, "565")),
            ("07-full-444-gnd", 5, fullscreen(7, "444-gnd")),
            ("08-full-444-replicated", 5, fullscreen(8, "444-replicated")),
        ]
    previews, metadata = [], []
    for name, seconds, colors in frames:
        assert len(colors) == W * H
        packed = b"".join(struct.pack("<I", scan_word(c)) for c in colors)
        assert len(packed) == W * H * 4
        # Independently unpack every emitted word and check the preview values.
        for (word,), expected in zip(struct.iter_unpack("<I", packed), colors):
            actual = tuple(reverse6((word >> shift) & 63) for shift in (12, 6, 0))
            assert actual == expected
        (out / f"{name}.bin").write_bytes(packed)
        preview = Image.new("RGB", (W, H))
        preview.putdata([tuple(expand6(v) for v in c) for c in colors])
        preview.save(out / f"{name}.png")
        previews.append(preview)
        metadata.append({"name": name, "seconds": seconds, "bytes": len(packed),
                         "sha256": hashlib.sha256(packed).hexdigest()})
    contact = Image.new("RGB", (W * 2, len(frames) * (H * 2 + 12)), (28, 28, 28))
    for index, preview in enumerate(previews):
        contact.paste(preview.resize((W * 2, H * 2), Image.Resampling.NEAREST),
                      (0, index * (H * 2 + 12)))
    contact.save(out / "comparison.png")
    manifest = {
        "width": W, "height": H, "cycle_seconds": sum(f[1] for f in frames),
        "format": "little-endian u32: reverse6(R)<<12 | reverse6(G)<<6 | reverse6(B)",
        "baseline": "RGB565 expanded exactly like src/ui/color.rs::to_666",
        "gnd": "each RGB666 channel & 0x3c; all low LCD data bits are zero",
        "replicated": "(channel & 0x3c) | (channel >> 4); lower bits copy upper bits",
        "dither": "synthetic scene bodies use the current RGB565 Bayer 4x4; no added RGB444 dither",
        "preview": "digital code values only; not a measurement of LCD gamma or brightness",
        "rgb565_pin_test": args.rgb565_pins,
        "frames": metadata,
    }
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(f"PASS: 65,536 input colors; {len(frames)} exact scan frames; {sum(f[1] for f in frames)} s loop")
    print(out / "comparison.png")


if __name__ == "__main__":
    main()
