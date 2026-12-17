//! `vrc_probe` の画面 (400×96、RGB565)。純粋なのでホストで描いて見本の画像を作れる (tools/ticker-tests の vrc_tests)
//!
//! 文字は Noto Sans CJK JP 14 px のアンチエイリアス ([`crate::font::noto::BODY`])。収録外の字 (絵文字など) は □ になる。

use core::fmt::Write as _;

use heapless::String;
use qrcodegen_no_heap::{QrCode, QrCodeEcc, Version};

use super::api::{DeviceCode, Favorites, OnlineFriend, UserStatus};
use crate::font::noto;

pub const WIDTH: i32 = 400;
pub const HEIGHT: i32 = 96;

/// RGB666 (各 0..=63) → RGB565 (`lcd::display::rgb666_to_565` と同じ式)
pub const fn rgb(r: u8, g: u8, b: u8) -> u16 {
    ((r as u16 >> 1) << 11) | ((g as u16 & 0x3f) << 5) | (b as u16 >> 1)
}

pub const BLACK: u16 = 0;
pub const WHITE: u16 = rgb(63, 63, 63);
pub const GREY: u16 = rgb(36, 36, 36);
pub const DIM: u16 = rgb(20, 20, 20);
pub const CYAN: u16 = rgb(0, 63, 63);
pub const RED: u16 = rgb(63, 12, 12);
pub const YELLOW: u16 = rgb(63, 56, 0);

/// 400×96 の画素 (行優先、`BackBuffer::data` と同じ並び)
pub struct Frame<'a>(pub &'a mut [u16]);

impl Frame<'_> {
    pub fn clear(&mut self, c: u16) {
        self.0.fill(c);
    }

    pub fn put(&mut self, x: i32, y: i32, c: u16) {
        if (0..WIDTH).contains(&x) && (0..HEIGHT).contains(&y) {
            let i = (y * WIDTH + x) as usize;
            if let Some(p) = self.0.get_mut(i) {
                *p = c;
            }
        }
    }

    pub fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, c: u16) {
        for yy in y.max(0)..(y + h).min(HEIGHT) {
            for xx in x.max(0)..(x + w).min(WIDTH) {
                self.put(xx, yy, c);
            }
        }
    }

    /// `(x, y)` の画素に色 `c` をアルファ `a` (0..=255) で重ねる
    pub fn mix(&mut self, x: i32, y: i32, c: u16, a: u8) {
        if !(0..WIDTH).contains(&x) || !(0..HEIGHT).contains(&y) {
            return;
        }
        let i = (y * WIDTH + x) as usize;
        if let Some(p) = self.0.get_mut(i) {
            *p = mix565(*p, c, a);
        }
    }

    /// Noto Sans CJK JP 14 px (アンチエイリアス)。`y` は行の上端 (行の高さ 14 px、ベースラインは 12 px 下)。
    /// `right` で切る。戻り値は描いた後の x
    pub fn text(&mut self, text: &str, x: i32, y: i32, right: i32, c: u16) -> i32 {
        noto::BODY.draw_text(text, x, y, right, |px, py, a| self.mix(px, py, c, a))
    }
}

/// RGB565 の `dst` に `src` をアルファ `a` (0..=255) で重ねる
pub fn mix565(dst: u16, src: u16, a: u8) -> u16 {
    if a == 255 {
        return src;
    }
    let a = u32::from(a);
    let ch = |c: u16, shift: u32, mask: u32| (u32::from(c) >> shift) & mask;
    let m = |shift: u32, mask: u32| ((ch(src, shift, mask) * a + ch(dst, shift, mask) * (255 - a) + 127) / 255) & mask;
    ((m(11, 0x1f) << 11) | (m(5, 0x3f) << 5) | m(0, 0x1f)) as u16
}

pub fn status_color(status: UserStatus) -> u16 {
    match status {
        UserStatus::JoinMe => rgb(16, 40, 63),
        UserStatus::Active => rgb(8, 56, 16),
        UserStatus::AskMe => rgb(63, 40, 0),
        UserStatus::Busy => rgb(63, 8, 8),
        UserStatus::Offline => GREY,
    }
}

/// 見出し 1 行 + 本文 (最大 4 行)
pub fn draw_message(f: &mut Frame<'_>, title: &str, lines: &[&str], title_color: u16) {
    f.clear(BLACK);
    f.text(title, 4, 2, WIDTH - 2, title_color);
    f.fill(0, 18, WIDTH, 1, DIM);
    for (i, line) in lines.iter().take(4).enumerate() {
        f.text(line, 4, 22 + i as i32 * 18, WIDTH - 2, WHITE);
    }
}

/// Recompute the countdown from the shared deadline on every frame.
pub fn draw_rate_limit(f: &mut Frame<'_>, secs: u32) {
    let mut line: String<64> = String::new();
    let _ = write!(line, "あと {}:{:02} で再開します", secs / 60, secs % 60);
    draw_message(f, "VRChat の通信制限 (429)", &[&line, "そのままお待ちください"], YELLOW);
}

/// QR を左端 `x0` に、上下中央に描く。戻り値は QR の幅 (px)。作れなければ 0
pub fn draw_qr(f: &mut Frame<'_>, text: &str, x0: i32) -> i32 {
    const MAX_VERSION: Version = Version::new(8);
    let mut temp = [0u8; MAX_VERSION.buffer_len()];
    let mut out = [0u8; MAX_VERSION.buffer_len()];
    let Ok(qr) = QrCode::encode_text(text, &mut temp, &mut out, QrCodeEcc::Medium, Version::MIN, MAX_VERSION, None, true) else {
        return 0;
    };
    let size = qr.size();
    // 白い余白 (quiet zone) 2 マス。96 px に収まる最大の倍率
    let quiet = 2;
    let scale = (HEIGHT / (size + quiet * 2)).max(1);
    let total = (size + quiet * 2) * scale;
    let y0 = (HEIGHT - total) / 2;
    f.fill(x0, y0, total, total, WHITE);
    for my in 0..size {
        for mx in 0..size {
            if qr.get_module(mx, my) {
                f.fill(x0 + (mx + quiet) * scale, y0 + (my + quiet) * scale, scale, scale, BLACK);
            }
        }
    }
    total
}

/// QR ログインの画面 (左に QR、右に案内とコードと残り時間)
pub fn draw_login(f: &mut Frame<'_>, code: &DeviceCode, left_secs: u32, note: &str) {
    f.clear(BLACK);
    let w = draw_qr(f, &code.url_complete, 2);
    let x = w + 10;
    let right = WIDTH - 2;
    f.text("スマホで QR を読んで", x, 2, right, CYAN);
    f.text("vrchat.com で承認してね", x, 20, right, WHITE);
    let mut line: String<64> = String::new();
    let _ = write!(line, "コード {}  残り {}:{:02}", code.user_code, left_secs / 60, left_secs % 60);
    f.text(&line, x, 38, right, YELLOW);
    // QR を読めないとき手で開く URL (コード無し)
    let host = code.url.strip_prefix("https://").unwrap_or(&code.url);
    f.text(host, x, 56, right, GREY);
    f.text(note, x, 76, right, GREY);
}

/// 結果: 見出し (人数と自分の名前) + オンラインのお気に入り (3 列 × 4 行)
pub fn draw_result(f: &mut Frame<'_>, me: &str, favorites: &Favorites, online: &[OnlineFriend], logged_out: bool) {
    f.clear(BLACK);
    let right = WIDTH - 2;
    let mut head: String<96> = String::new();
    let _ = write!(head, "オンライン {}人 / お気に入り {}人", online.len(), favorites.ids.len());
    let x = f.text(&head, 4, 1, right, CYAN);
    let mut tail: String<80> = String::new();
    let _ = write!(tail, "  {}", me);
    f.text(&tail, x, 1, right, GREY);
    f.fill(0, 16, WIDTH, 1, DIM);

    if online.is_empty() {
        f.text("お気に入りの人は今だれもオンラインじゃないみたい", 4, 24, right, WHITE);
    }
    const COLS: usize = 3;
    const ROWS: usize = 4;
    const CELL_W: i32 = 132;
    let shown = if online.len() > COLS * ROWS { COLS * ROWS - 1 } else { online.len() };
    for (i, fr) in online.iter().take(shown).enumerate() {
        let col = (i / ROWS) as i32;
        let row = (i % ROWS) as i32;
        let cx = 4 + col * CELL_W;
        let cy = 19 + row * 19;
        let dot = status_color(fr.status);
        if fr.in_game {
            f.fill(cx, cy + 4, 7, 7, dot);
        } else {
            // Web / スマホだけ: 枠だけの点
            f.fill(cx, cy + 4, 7, 1, dot);
            f.fill(cx, cy + 10, 7, 1, dot);
            f.fill(cx, cy + 4, 1, 7, dot);
            f.fill(cx + 6, cy + 4, 1, 7, dot);
        }
        f.text(&fr.name, cx + 11, cy, cx + CELL_W - 4, WHITE);
    }
    if online.len() > shown {
        // 最後のマスに「ほか N人」
        let i = shown as i32;
        let mut more: String<24> = String::new();
        let _ = write!(more, "ほか {}人", online.len() - shown);
        f.text(&more, 4 + (i / ROWS as i32) * CELL_W + 11, 19 + (i % ROWS as i32) * 19, right, GREY);
    }
    if logged_out && online.len() < COLS * ROWS {
        f.text("1回だけ (ログアウト済み)", WIDTH - 2 - 24 * 7, 80, right, DIM);
    }
}
