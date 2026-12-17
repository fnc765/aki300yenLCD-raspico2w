//! Noto Sans CJK JP (SIL Open Font License 1.1) をアンチエイリアスつきでラスタライズした表。`vrc_friends` の画面の字。
//!
//! `tools/ui-sim/gen_notofont.py` が作った `fonts/noto-sans-cjk/*.bin` を `include_bytes!` でフラッシュに置き、
//! Unicode から二分探索で引く。ファイルの形は生成スクリプトの説明のとおり:
//!
//! - [`BODY`] … Regular 14 px、2 bit (4 段階)。東雲と同じ JIS X 0208 + 0201 に Latin-1 と記号を足した約 7,100 字
//! - [`BIG`] … Bold 24 px、4 bit。ASCII、かな、Latin-1 だけ (漢字は呼び出し側で [`BODY`] を拡大する)
//! - [`SMALL`] … Regular 11 px、4 bit。ASCII だけ (時間や人数の小さな数字)
//!
//! 描画は [`Font::draw_text`] が `(x, y, アルファ 0..=255)` を閉包に渡す。色を混ぜるのは呼び出し側。
//! ライセンスは `fonts/noto-sans-cjk/LICENSE`。表検索は `core` だけに依存し、ホストのテストでも動く。

/// 1 つの大きさのフォント (表はフラッシュに置いたまま読む)
pub struct Font {
    bin: &'static [u8],
}

/// 1 グリフ (表の中を指す)
#[derive(Clone, Copy)]
pub struct Glyph {
    /// 送り幅 (px)
    pub advance: u8,
    /// ペン位置からビットマップ左端までのずれ (px)
    pub x_offset: i8,
    /// 行の上端からビットマップ上端までのずれ (px)
    pub top: i8,
    pub width: u8,
    pub height: u8,
    bpp: u8,
    alpha: &'static [u8],
}

pub static BODY: Font = Font { bin: include_bytes!("../../fonts/noto-sans-cjk/body.bin") };
pub static BIG: Font = Font { bin: include_bytes!("../../fonts/noto-sans-cjk/big.bin") };
pub static SMALL: Font = Font { bin: include_bytes!("../../fonts/noto-sans-cjk/small.bin") };

const HEADER: usize = 6;

impl Glyph {
    /// (col, row) のアルファ (0..=255)
    #[inline]
    pub fn alpha_at(&self, col: usize, row: usize) -> u8 {
        let i = row * self.width as usize + col;
        if self.bpp == 2 {
            let b = self.alpha[i / 4];
            let v = (b >> (6 - 2 * (i % 4))) & 3;
            v * 85
        } else {
            let b = self.alpha[i / 2];
            let v = if i.is_multiple_of(2) { b >> 4 } else { b & 0x0f };
            v * 17
        }
    }
}

impl Font {
    fn count(&self) -> usize {
        usize::from(u16::from_le_bytes([self.bin[0], self.bin[1]]))
    }

    /// 行の高さ (px)
    pub fn line(&self) -> i32 {
        i32::from(self.bin[2])
    }

    /// 行の上端からベースラインまで (px)
    pub fn baseline(&self) -> i32 {
        i32::from(self.bin[3])
    }

    fn code_at(&self, i: usize) -> u16 {
        let p = HEADER + i * 2;
        u16::from_le_bytes([self.bin[p], self.bin[p + 1]])
    }

    fn offset_at(&self, i: usize) -> usize {
        let p = HEADER + self.count() * 2 + i * 4;
        u32::from_le_bytes([self.bin[p], self.bin[p + 1], self.bin[p + 2], self.bin[p + 3]]) as usize
    }

    /// 文字のグリフ (収録外なら None)
    pub fn glyph(&self, ch: char) -> Option<Glyph> {
        let code = u32::from(ch);
        if code > 0xFFFF {
            return None;
        }
        let code = code as u16;
        let (mut lo, mut hi) = (0usize, self.count());
        while lo < hi {
            let mid = (lo + hi) / 2;
            match self.code_at(mid).cmp(&code) {
                core::cmp::Ordering::Equal => return Some(self.glyph_at(mid)),
                core::cmp::Ordering::Less => lo = mid + 1,
                core::cmp::Ordering::Greater => hi = mid,
            }
        }
        None
    }

    fn glyph_at(&self, i: usize) -> Glyph {
        let n = self.count();
        let data = HEADER + n * 2 + (n + 1) * 4;
        let (a, b) = (data + self.offset_at(i), data + self.offset_at(i + 1));
        let r = &self.bin[a..b];
        Glyph {
            advance: r[0],
            x_offset: r[1] as i8,
            top: r[2] as i8,
            width: r[3],
            height: r[4],
            bpp: self.bin[4],
            alpha: &r[5..],
        }
    }

    /// 収録外の字の代わり (`□`、無ければ空白)
    fn fallback(&self) -> Option<Glyph> {
        self.glyph('\u{25a1}').or_else(|| self.glyph(' '))
    }

    /// 文字の送り幅 (px)。収録外は代わりの字の幅
    pub fn advance(&self, ch: char) -> i32 {
        self.glyph(ch).or_else(|| self.fallback()).map_or(0, |g| i32::from(g.advance))
    }

    /// 文字列の描画幅 (px)
    pub fn text_width(&self, text: &str) -> i32 {
        text.chars().map(|c| self.advance(c)).sum()
    }

    /// 1 グリフを、ペン位置 `x`、行の上端 `y` に描く。`plot(x, y, アルファ 0..=255)`
    pub fn draw_glyph(g: &Glyph, x: i32, y: i32, clip_right: i32, plot: &mut impl FnMut(i32, i32, u8)) {
        let gx = x + i32::from(g.x_offset);
        let gy = y + i32::from(g.top);
        for row in 0..usize::from(g.height) {
            for col in 0..usize::from(g.width) {
                let px = gx + col as i32;
                if px >= clip_right {
                    break;
                }
                let a = g.alpha_at(col, row);
                if a != 0 {
                    plot(px, gy + row as i32, a);
                }
            }
        }
    }

    /// 文字列を、行の上端 `y`、左端 `x` から描き、次の x を返す。`clip_right` から右には描かない
    pub fn draw_text(&self, text: &str, x: i32, y: i32, clip_right: i32, mut plot: impl FnMut(i32, i32, u8)) -> i32 {
        let mut cursor = x;
        for ch in text.chars() {
            if cursor >= clip_right {
                break;
            }
            let Some(g) = self.glyph(ch).or_else(|| self.fallback()) else {
                continue;
            };
            Self::draw_glyph(&g, cursor, y, clip_right, &mut plot);
            cursor += i32::from(g.advance);
        }
        cursor
    }
}
