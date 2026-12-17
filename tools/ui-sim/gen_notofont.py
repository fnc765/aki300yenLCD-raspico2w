"""Noto Sans CJK JP から、vrc_friends の画面用の 4 bit アンチエイリアス日本語フォントを作る。

    python3 tools/ui-sim/gen_notofont.py <NotoSansCJK-Regular.ttc> <NotoSansCJK-Bold.ttc>

フォントファイルは Debian / Ubuntu の fonts-noto-cjk パッケージ
(/usr/share/fonts/opentype/noto/NotoSansCJK-{Regular,Bold}.ttc、TTC の 0 番が JP)。
ライセンスは SIL Open Font License 1.1 (fonts/noto-sans-cjk/LICENSE)。

作る表 (fonts/noto-sans-cjk/*.bin、読み手は src/font/noto.rs):

- body.bin … Regular 14 px。字種は東雲と同じ JIS X 0208 + 0201 (fonts/shinonome/codes.bin) に、
  Latin-1 と表示名によく出る記号 (♡ ☆ など) を足したもの
- big.bin  … Bold 24 px。ASCII、かな、Latin-1 だけ (漢字は body を拡大して描く)
- small.bin … Regular 11 px。ASCII だけ (時間や人数の小さな数字)

ファイルの形 (数値はすべてリトルエンディアン):

    u16 グリフ数 N, u8 行の高さ, u8 ベースライン (行の上端から), u8 1 画素のビット数 (2 か 4), u8 0
    u16 × N   Unicode スカラー値 (昇順)
    u32 × N+1 グリフの位置 (データ部の先頭から)
    データ部: グリフごとに
        u8 送り幅, i8 左端のずれ, i8 上端 (行の上端から), u8 幅, u8 高さ,
        アルファ (幅 × 高さ 画素を行優先で詰める。4 bit なら 1 バイトに 2 画素、2 bit なら 4 画素、上位ビットが先)

body は 7,000 字あるので 2 bit (4 段階) にする。14 px では 16 段階と見分けがつかず、大きさは半分になる。
"""
import struct
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

REPO = Path(__file__).resolve().parents[2]
OUT = REPO / "fonts/noto-sans-cjk"

REGULAR = sys.argv[1] if len(sys.argv) > 1 else "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"
BOLD = sys.argv[2] if len(sys.argv) > 2 else "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc"

# 表示名によく出るが JIS X 0208 に無い記号
EXTRA = "♡♥☆♪♫♬♢♤♧✿❀❤✨☺☻♀♂•·‐‑–—―‘’“”‹›«»€™©®°±×÷¥¢£§¶¿¡"


def shinonome_codes():
    data = (REPO / "fonts/shinonome/codes.bin").read_bytes()
    return [struct.unpack_from("<H", data, i)[0] for i in range(0, len(data), 2)]


def ascii_chars():
    return [chr(c) for c in range(0x20, 0x7F)]


def latin1():
    return [chr(c) for c in range(0xA0, 0x100)]


def kana():
    return [chr(c) for c in range(0x3041, 0x3097)] + [chr(c) for c in range(0x30A1, 0x30FF)] + list("、。「」『』〜～！？（）・ー…")


def render(font, ch):
    """文字 ch を大きめのキャンバスに描き、(アルファ画像, 原点 x, ベースライン y) を返す"""
    size = font.size * 4
    img = Image.new("L", (size, size), 0)
    d = ImageDraw.Draw(img)
    ox, base = font.size, font.size * 3
    d.text((ox, base), ch, font=font, fill=255, anchor="ls")
    return img, ox, base


def build(path, px, chars, line, baseline, name, bpp):
    font = ImageFont.truetype(path, px, index=0)
    # フォントに無い字 (.notdef の四角) を見分けるため、私用領域の字の形を覚えておく
    notdef = render(font, "")[0].tobytes()
    records = []
    missing = 0
    for ch in sorted(set(chars)):
        if ord(ch) > 0xFFFF:
            continue
        img, ox, base = render(font, ch)
        if ch != " " and img.tobytes() == notdef and not ch.isspace():
            missing += 1
            continue
        adv = round(font.getlength(ch))
        bbox = img.getbbox()
        if bbox is None:
            x0 = y0 = w = h = 0
        else:
            x0, y0, x1, y1 = bbox
            w, h = x1 - x0, y1 - y0
        top_level = (1 << bpp) - 1
        per_byte = 8 // bpp
        levels = []
        for yy in range(h):
            for xx in range(w):
                a = img.getpixel((x0 + xx, y0 + yy))
                levels.append((a * top_level + 127) // 255)
        while len(levels) % per_byte:
            levels.append(0)
        data = bytearray()
        for i in range(0, len(levels), per_byte):
            b = 0
            for v in levels[i : i + per_byte]:
                b = (b << bpp) | v
            data.append(b)
        top = (y0 - base) + baseline if bbox else 0
        records.append((ord(ch), struct.pack("<BbbBB", adv, (x0 - ox) if bbox else 0, top, w, h) + data))
    out = bytearray(struct.pack("<HBBBB", len(records), line, baseline, bpp, 0))
    for code, _ in records:
        out += struct.pack("<H", code)
    pos = 0
    for _, rec in records:
        out += struct.pack("<I", pos)
        pos += len(rec)
    out += struct.pack("<I", pos)
    for _, rec in records:
        out += rec
    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / f"{name}.bin").write_bytes(out)
    print(f"{name}: {px}px {bpp}bit line {line} baseline {baseline} glyphs {len(records)} (not in font {missing}) bytes {len(out)}")


body_chars = [chr(c) for c in shinonome_codes()] + ascii_chars() + latin1() + list(EXTRA)
build(REGULAR, 14, body_chars, 14, 12, "body", 2)
build(BOLD, 24, ascii_chars() + latin1() + kana() + list(EXTRA), 26, 21, "big", 4)
build(REGULAR, 11, ascii_chars(), 8, 8, "small", 4)
