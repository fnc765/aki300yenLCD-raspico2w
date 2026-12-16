//! アイコン用の PNG の読み込み (純粋、ホストでテストする)
//!
//! 応答を少しずつ与えると、中央の正方形を切り出して [`ICON_SIZE`] 角の RGB565 に縮める (面積の平均)。
//! 画像全体はメモリに置かない (inflate の 32 kB の窓と、2 行分の入れ物だけ)。
//!
//! 対応: 8 / 16 bit のグレー、RGB、パレット、グレー + α、RGBA (インターレース無し)。
//! 透明な所は画面の地の色に重ねる。JPEG / WebP などは [`PngError::NotPng`] で分かる。

use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::core::inflate_flags::{TINFL_FLAG_HAS_MORE_INPUT, TINFL_FLAG_PARSE_ZLIB_HEADER};
use miniz_oxide::inflate::core::{DecompressorOxide, decompress};

use crate::vrc::store::{ICON_PIXELS, ICON_SIZE};

/// 読める横幅の上限 (8 bit の RGBA まで。16 bit の画素はこの半分)
pub const MAX_WIDTH: usize = 512;
/// 1 行のバイト数の上限 (8 bit RGBA の 512 px)
const MAX_STRIDE: usize = MAX_WIDTH * 4;
const WINDOW: usize = 32 * 1024;
/// 透明な所に重ねる色 (`design::BG` と同じくらいの暗い紺)
const BG: [u32; 3] = [8, 12, 24];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PngError {
    /// PNG ではない (先頭の形で JPEG / WebP / GIF を見分ける)
    NotPng(Format),
    /// 対応していない形 (インターレース、1〜4 bit、大きすぎる)
    Unsupported,
    /// 壊れている / 途中で終わった
    Corrupt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Jpeg,
    Webp,
    Gif,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Chunk {
    /// 長さ (4) + 種類 (4) を読んでいる
    Head,
    Data { remaining: u32 },
    Crc { remaining: u32 },
    End,
}

pub struct PngIcon {
    inflate: DecompressorOxide,
    window: [u8; WINDOW],
    out_pos: usize,
    inflate_done: bool,

    sig: [u8; 8],
    sig_len: usize,
    chunk: Chunk,
    head: [u8; 8],
    head_len: usize,
    kind: [u8; 4],
    ihdr: [u8; 13],
    ihdr_len: usize,

    width: usize,
    height: usize,
    color: u8,
    /// 1 サンプルのバイト数 (1 か 2)
    sample: usize,
    /// 1 画素のバイト数
    bpp: usize,
    stride: usize,
    palette: [[u8; 4]; 256],
    plte_pos: usize,
    trns_pos: usize,

    prev: [u8; MAX_STRIDE],
    cur: [u8; MAX_STRIDE],
    row_pos: usize,
    filter: u8,
    y: usize,

    /// 切り出す正方形
    side: usize,
    ox: usize,
    oy: usize,
    acc: [[u32; 4]; ICON_SIZE],
    cnt: [u32; ICON_SIZE],
    acc_row: Option<usize>,
    last_row: Option<usize>,
    out: [u16; ICON_PIXELS],
}

impl PngIcon {
    /// 大きい (約 52 kB) ので static に置く
    pub fn new() -> Self {
        Self {
            inflate: DecompressorOxide::new(),
            window: [0; WINDOW],
            out_pos: 0,
            inflate_done: false,
            sig: [0; 8],
            sig_len: 0,
            chunk: Chunk::Head,
            head: [0; 8],
            head_len: 0,
            kind: [0; 4],
            ihdr: [0; 13],
            ihdr_len: 0,
            width: 0,
            height: 0,
            color: 0,
            sample: 1,
            bpp: 0,
            stride: 0,
            palette: [[0, 0, 0, 255]; 256],
            plte_pos: 0,
            trns_pos: 0,
            prev: [0; MAX_STRIDE],
            cur: [0; MAX_STRIDE],
            row_pos: 0,
            filter: 0,
            y: 0,
            side: 0,
            ox: 0,
            oy: 0,
            acc: [[0; 4]; ICON_SIZE],
            cnt: [0; ICON_SIZE],
            acc_row: None,
            last_row: None,
            out: [0; ICON_PIXELS],
        }
    }

    /// PNG decoding and popup animation never overlap. Reuse the inflater window
    /// for the visible tiles and the notification, then reset before decoding.
    pub fn popup_buffer(&mut self) -> &mut [u8; WINDOW] {
        &mut self.window
    }

    /// 次の画像の前に呼ぶ
    pub fn reset(&mut self) {
        self.inflate.init();
        self.out_pos = 0;
        self.inflate_done = false;
        self.sig_len = 0;
        self.chunk = Chunk::Head;
        self.head_len = 0;
        self.ihdr_len = 0;
        self.width = 0;
        self.height = 0;
        self.palette = [[0, 0, 0, 255]; 256];
        self.plte_pos = 0;
        self.trns_pos = 0;
        self.row_pos = 0;
        self.y = 0;
        self.acc = [[0; 4]; ICON_SIZE];
        self.cnt = [0; ICON_SIZE];
        self.acc_row = None;
        self.last_row = None;
    }

    /// 応答の本文を少しずつ与える
    pub fn feed(&mut self, mut data: &[u8]) -> Result<(), PngError> {
        if self.sig_len < 8 {
            let take = (8 - self.sig_len).min(data.len());
            self.sig[self.sig_len..self.sig_len + take].copy_from_slice(&data[..take]);
            self.sig_len += take;
            data = &data[take..];
            if self.sig_len < 8 {
                return Ok(());
            }
            if &self.sig != b"\x89PNG\r\n\x1a\n" {
                return Err(PngError::NotPng(sniff(&self.sig)));
            }
        }
        while !data.is_empty() {
            match self.chunk {
                Chunk::Head => {
                    let take = (8 - self.head_len).min(data.len());
                    self.head[self.head_len..self.head_len + take].copy_from_slice(&data[..take]);
                    self.head_len += take;
                    data = &data[take..];
                    if self.head_len == 8 {
                        self.head_len = 0;
                        let len = u32::from_be_bytes([self.head[0], self.head[1], self.head[2], self.head[3]]);
                        self.kind.copy_from_slice(&self.head[4..8]);
                        if &self.kind == b"IDAT" && self.width == 0 {
                            return Err(PngError::Corrupt);
                        }
                        self.chunk = if len == 0 { Chunk::Crc { remaining: 4 } } else { Chunk::Data { remaining: len } };
                        if len == 0 {
                            self.chunk_done()?;
                        }
                    }
                }
                Chunk::Data { remaining } => {
                    let take = (remaining as usize).min(data.len());
                    self.chunk_data(&data[..take])?;
                    data = &data[take..];
                    let left = remaining - take as u32;
                    self.chunk = if left == 0 { Chunk::Crc { remaining: 4 } } else { Chunk::Data { remaining: left } };
                    if left == 0 {
                        self.chunk_done()?;
                    }
                }
                Chunk::Crc { remaining } => {
                    let take = (remaining as usize).min(data.len());
                    data = &data[take..];
                    let left = remaining - take as u32;
                    self.chunk = if left == 0 {
                        if &self.kind == b"IEND" { Chunk::End } else { Chunk::Head }
                    } else {
                        Chunk::Crc { remaining: left }
                    };
                }
                Chunk::End => return Ok(()),
            }
        }
        Ok(())
    }

    /// 最後まで与えた後に呼ぶ。縮めたアイコン
    pub fn finish(&mut self) -> Result<&[u16; ICON_PIXELS], PngError> {
        if self.width == 0 || self.y < self.height {
            return Err(PngError::Corrupt);
        }
        self.flush_row();
        // 足りない行 (元の画像が小さいとき) は直前の行で埋める
        if let Some(last) = self.last_row {
            for ty in last + 1..ICON_SIZE {
                self.out.copy_within(last * ICON_SIZE..(last + 1) * ICON_SIZE, ty * ICON_SIZE);
            }
        }
        Ok(&self.out)
    }

    fn chunk_data(&mut self, data: &[u8]) -> Result<(), PngError> {
        match &self.kind {
            b"IHDR" => {
                for &b in data {
                    if self.ihdr_len < 13 {
                        self.ihdr[self.ihdr_len] = b;
                        self.ihdr_len += 1;
                    }
                }
            }
            b"PLTE" => {
                for &b in data {
                    let i = self.plte_pos / 3;
                    if i < 256 {
                        self.palette[i][self.plte_pos % 3] = b;
                    }
                    self.plte_pos += 1;
                }
            }
            b"tRNS" if self.color == 3 => {
                for &b in data {
                    if self.trns_pos < 256 {
                        self.palette[self.trns_pos][3] = b;
                    }
                    self.trns_pos += 1;
                }
            }
            b"IDAT" => self.inflate_more(data)?,
            _ => {}
        }
        Ok(())
    }

    fn chunk_done(&mut self) -> Result<(), PngError> {
        if &self.kind == b"IHDR" {
            if self.ihdr_len != 13 {
                return Err(PngError::Corrupt);
            }
            let h = &self.ihdr;
            let width = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize;
            let height = u32::from_be_bytes([h[4], h[5], h[6], h[7]]) as usize;
            let depth = h[8];
            let color = h[9];
            let interlace = h[12];
            let channels = match color {
                0 => 1,
                2 => 3,
                3 => 1,
                4 => 2,
                6 => 4,
                _ => return Err(PngError::Corrupt),
            };
            if width == 0 || height == 0 || width > MAX_WIDTH || height > 4096 || interlace != 0 {
                return Err(PngError::Unsupported);
            }
            let sample = match (depth, color) {
                (8, _) => 1,
                (16, 0 | 2 | 4 | 6) => 2,
                _ => return Err(PngError::Unsupported),
            };
            self.width = width;
            self.height = height;
            self.color = color;
            self.sample = sample;
            self.bpp = channels * sample;
            self.stride = width * self.bpp;
            if self.stride > MAX_STRIDE {
                return Err(PngError::Unsupported);
            }
            self.prev[..self.stride].fill(0);
            self.side = width.min(height);
            self.ox = (width - self.side) / 2;
            self.oy = (height - self.side) / 2;
        }
        Ok(())
    }

    fn inflate_more(&mut self, mut input: &[u8]) -> Result<(), PngError> {
        if self.inflate_done {
            return Ok(());
        }
        loop {
            let (status, used, produced) = decompress(
                &mut self.inflate,
                input,
                &mut self.window,
                self.out_pos,
                TINFL_FLAG_PARSE_ZLIB_HEADER | TINFL_FLAG_HAS_MORE_INPUT,
            );
            input = &input[used..];
            for k in 0..produced {
                let b = self.window[(self.out_pos + k) & (WINDOW - 1)];
                self.row_byte(b);
            }
            self.out_pos = (self.out_pos + produced) & (WINDOW - 1);
            match status {
                TINFLStatus::Done => {
                    self.inflate_done = true;
                    return Ok(());
                }
                TINFLStatus::HasMoreOutput => continue,
                TINFLStatus::NeedsMoreInput => {
                    if input.is_empty() {
                        return Ok(());
                    }
                    if used == 0 && produced == 0 {
                        return Err(PngError::Corrupt);
                    }
                }
                _ => return Err(PngError::Corrupt),
            }
        }
    }

    fn row_byte(&mut self, b: u8) {
        if self.y >= self.height {
            return;
        }
        if self.row_pos == 0 {
            self.filter = b;
        } else {
            self.cur[self.row_pos - 1] = b;
        }
        self.row_pos += 1;
        if self.row_pos == self.stride + 1 {
            self.row_pos = 0;
            self.unfilter();
            self.emit_row();
            self.prev[..self.stride].copy_from_slice(&self.cur[..self.stride]);
            self.y += 1;
        }
    }

    fn unfilter(&mut self) {
        let bpp = self.bpp;
        let n = self.stride;
        let (cur, prev) = (&mut self.cur, &self.prev);
        match self.filter {
            1 => {
                for i in bpp..n {
                    cur[i] = cur[i].wrapping_add(cur[i - bpp]);
                }
            }
            2 => {
                for i in 0..n {
                    cur[i] = cur[i].wrapping_add(prev[i]);
                }
            }
            3 => {
                for i in 0..n {
                    let left = if i >= bpp { u16::from(cur[i - bpp]) } else { 0 };
                    cur[i] = cur[i].wrapping_add(((left + u16::from(prev[i])) / 2) as u8);
                }
            }
            4 => {
                for i in 0..n {
                    let a = if i >= bpp { i16::from(cur[i - bpp]) } else { 0 };
                    let b = i16::from(prev[i]);
                    let c = if i >= bpp { i16::from(prev[i - bpp]) } else { 0 };
                    let p = a + b - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                    let pred = if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    };
                    cur[i] = cur[i].wrapping_add(pred as u8);
                }
            }
            _ => {}
        }
    }

    fn rgba(&self, x: usize) -> [u32; 4] {
        let s = self.sample;
        let p = &self.cur[x * self.bpp..(x + 1) * self.bpp];
        let at = |i: usize| u32::from(p[i * s]);
        match self.color {
            0 => [at(0), at(0), at(0), 255],
            2 => [at(0), at(1), at(2), 255],
            3 => {
                let e = self.palette[usize::from(p[0])];
                [u32::from(e[0]), u32::from(e[1]), u32::from(e[2]), u32::from(e[3])]
            }
            4 => [at(0), at(0), at(0), at(1)],
            _ => [at(0), at(1), at(2), at(3)],
        }
    }

    fn emit_row(&mut self) {
        let y = self.y;
        if y < self.oy || y >= self.oy + self.side {
            return;
        }
        let ty = (y - self.oy) * ICON_SIZE / self.side;
        if self.acc_row != Some(ty) {
            self.flush_row();
            self.acc_row = Some(ty);
        }
        for sx in 0..self.side {
            let tx = sx * ICON_SIZE / self.side;
            let [r, g, b, a] = self.rgba(self.ox + sx);
            let acc = &mut self.acc[tx];
            acc[0] += r * a;
            acc[1] += g * a;
            acc[2] += b * a;
            acc[3] += a;
            self.cnt[tx] += 1;
        }
    }

    fn flush_row(&mut self) {
        let Some(ty) = self.acc_row.take() else { return };
        let mut last = 0u16;
        for tx in 0..ICON_SIZE {
            let n = self.cnt[tx];
            let px = if n == 0 {
                last
            } else {
                let [r, g, b, a] = self.acc[tx];
                let full = 255 * n;
                let ch = |c: u32, bg: u32| (c + bg * (full - a)) / full;
                let (r, g, b) = (ch(r, BG[0]), ch(g, BG[1]), ch(b, BG[2]));
                (((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3)) as u16
            };
            self.out[ty * ICON_SIZE + tx] = px;
            last = px;
        }
        // 飛ばした行 (元の画像が小さいとき) を埋める
        if let Some(prev) = self.last_row {
            for gap in prev + 1..ty {
                self.out.copy_within(prev * ICON_SIZE..(prev + 1) * ICON_SIZE, gap * ICON_SIZE);
            }
        }
        self.last_row = Some(ty);
        self.acc = [[0; 4]; ICON_SIZE];
        self.cnt = [0; ICON_SIZE];
    }
}

impl Default for PngIcon {
    fn default() -> Self {
        Self::new()
    }
}

fn sniff(head: &[u8; 8]) -> Format {
    if head[..3] == [0xff, 0xd8, 0xff] {
        Format::Jpeg
    } else if &head[..4] == b"RIFF" {
        Format::Webp
    } else if &head[..3] == b"GIF" {
        Format::Gif
    } else {
        Format::Other
    }
}
