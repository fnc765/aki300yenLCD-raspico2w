//! 常時表示版 (`vrc_friends`) の画面デザイン。400×96、RGB565 の [`Frame`] に描く純粋な関数で、
//! ホストのテスト (tools/ticker-tests) で見本の画像を作れる。
//!
//! 3 つの案:
//! - [`Design::Tiles`] タイル: 丸いアイコン + 名前 + 一言を 6 人ずつ横に並べ、ページをめくる
//! - [`Design::List`] リスト: 小さなアイコン + 名前 + 居場所を 2 列 × 4 行、ページをめくる
//! - [`Design::Spotlight`] ピックアップ: 左に 1 人を大きく (順番に入れ替わる)、右に全員の小さなアイコン
//!
//! アイコンは正方形の RGB565 ([`IconRef`])。描くときに箱フィルタで縮め、丸く切り抜いて、
//! 縁に状態の色の輪を付ける。アイコンが無い人は名前の頭文字の丸を描く。

use core::fmt::Write as _;

use heapless::String;

use crate::vrc::api::UserStatus;
use crate::vrc::screen::{Frame, HEIGHT, WIDTH, rgb};
use crate::font::noto;

// ============================================================
// 色
// ============================================================

pub const BG: u16 = rgb(2, 3, 6);
pub const PANEL: u16 = rgb(6, 8, 14);
pub const RULE: u16 = rgb(12, 14, 22);
pub const TEXT: u16 = rgb(63, 63, 63);
pub const SUB: u16 = rgb(36, 38, 44);
pub const DIMTEXT: u16 = rgb(22, 24, 30);
pub const ACCENT: u16 = rgb(10, 44, 63);
pub const LIVE: u16 = rgb(8, 56, 20);
pub const WAIT: u16 = rgb(63, 44, 0);

/// 状態の色 (VRChat の表示にならう)
pub fn status_color(status: UserStatus) -> u16 {
    match status {
        UserStatus::JoinMe => rgb(16, 42, 63),
        UserStatus::Active => rgb(10, 56, 18),
        UserStatus::AskMe => rgb(63, 40, 4),
        UserStatus::Busy => rgb(63, 10, 10),
        UserStatus::Offline => rgb(30, 30, 30),
    }
}

/// `dst` に `src` を `alpha` (0..=32) で重ねる
pub fn blend(dst: u16, src: u16, alpha: u32) -> u16 {
    let a = alpha.min(32);
    let ch = |c: u16, shift: u32, mask: u32| (u32::from(c) >> shift) & mask;
    let mix = |shift: u32, mask: u32| ((ch(src, shift, mask) * a + ch(dst, shift, mask) * (32 - a)) >> 5) & mask;
    ((mix(11, 0x1f) << 11) | (mix(5, 0x3f) << 5) | mix(0, 0x1f)) as u16
}

// ============================================================
// 描く材料
// ============================================================

/// 正方形のアイコン (RGB565、行優先)
#[derive(Clone, Copy)]
pub struct IconRef<'a> {
    pub size: u16,
    pub px: &'a [u16],
}

/// 1 人分
#[derive(Clone, Copy, Default)]
pub struct Card<'a> {
    pub name: &'a str,
    pub status: UserStatus,
    /// ゲームの中か (false は Web / スマホだけ)
    pub in_game: bool,
    /// 居場所 (ワールド名、「プライベート」など)。空なら出さない
    pub place: &'a str,
    /// 一言 (statusDescription)。空なら出さない
    pub note: &'a str,
    pub icon: Option<IconRef<'a>>,
    /// 同じインスタンスかを比べる鍵 (0 = 分からない / プライベート / Web)
    pub instance: u32,
    /// インスタンスの人数と定員 (`GET /instances/…`、取れていなければ None)
    pub users: Option<(u16, u16)>,
    /// 今の場所を最初に確認してからの分 (移動中や Web だけなら None)
    pub since_min: Option<u16>,
    /// 自分と同じインスタンスにいる
    pub with_me: bool,
    /// ログインしたばかり (目印を付ける)
    pub fresh: bool,
    /// ワールドのサムネイル (正方形に切り抜いたもの、取れていなければ None)
    pub world_icon: Option<IconRef<'a>>,
}

/// 接続の状態 (見出しの右端)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Link {
    /// pipeline (WebSocket) で変化を受け取っている
    Live,
    /// つなぎ直している / 一覧を読み直している
    Syncing,
    /// つながらない
    Offline,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Design {
    Tiles,
    List,
    Spotlight,
}

impl Design {
    pub const ALL: [Design; 3] = [Design::Tiles, Design::List, Design::Spotlight];

    /// 1 画面に何人出すか (ページめくり / 入れ替えの単位)
    pub fn per_page(self) -> usize {
        match self {
            Design::Tiles => 6,
            Design::List => 8,
            Design::Spotlight => 1,
        }
    }

    /// `count` 人のとき何ページあるか (Spotlight は人数分を順に大きく出す)
    pub fn pages(self, count: usize) -> usize {
        count.div_ceil(self.per_page()).max(1)
    }
}

/// 見出しに出すもの
pub struct Header<'a> {
    pub online: usize,
    pub favorites: usize,
    pub me: &'a str,
    pub link: Link,
}

// ============================================================
// 部品
// ============================================================

fn text(f: &mut Frame<'_>, s: &str, x: i32, y: i32, right: i32, c: u16) -> i32 {
    f.text(s, x, y, right, c)
}

pub(crate) fn text_width(s: &str) -> i32 {
    noto::BODY.text_width(s)
}

/// 幅に収まらなければ末尾を「…」にした文字列
pub(crate) fn fit<const N: usize>(s: &str, width: i32) -> String<N> {
    let mut out: String<N> = String::new();
    if text_width(s) <= width {
        let _ = out.push_str(s);
        return out;
    }
    let ell = text_width("…");
    let mut w = 0;
    for ch in s.chars() {
        let a = noto::BODY.advance(ch);
        if w + a + ell > width {
            break;
        }
        if out.push(ch).is_err() {
            break;
        }
        w += a;
    }
    let _ = out.push('…');
    out
}

/// 中央揃え
pub(crate) fn text_center(f: &mut Frame<'_>, s: &str, cx: i32, y: i32, width: i32, c: u16) {
    let t: String<96> = fit(s, width);
    let w = text_width(&t);
    text(f, &t, cx - w / 2, y, cx + width / 2 + 1, c);
}

/// アイコンの (u, v) (0..size、16 倍の固定小数) 付近を箱フィルタで読む
pub(crate) fn sample(icon: &IconRef<'_>, x0: u32, y0: u32, x1: u32, y1: u32) -> u16 {
    let size = u32::from(icon.size);
    let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
    let ys = (y0 >> 4).min(size - 1);
    let ye = (y1.div_ceil(16)).clamp(ys + 1, size);
    let xs = (x0 >> 4).min(size - 1);
    let xe = (x1.div_ceil(16)).clamp(xs + 1, size);
    for y in ys..ye {
        for x in xs..xe {
            let p = u32::from(icon.px[(y * size + x) as usize]);
            r += p >> 11;
            g += (p >> 5) & 0x3f;
            b += p & 0x1f;
            n += 1;
        }
    }
    (((r / n) << 11) | ((g / n) << 5) | (b / n)) as u16
}

/// 丸いアイコン。`(x, y)` は左上、`d` は直径。`ring` の色で太さ `ring_w` の輪を付ける。
/// Web / スマホだけの人 (`hollow`) は輪の内側を少し暗くする
#[allow(clippy::too_many_arguments)]
pub fn avatar(f: &mut Frame<'_>, x: i32, y: i32, d: i32, card: &Card<'_>, ring: u16, ring_w: i32, hollow: bool) {
    let r2 = d * d; // (2r)^2、半画素単位で比べる
    let inner = d - 2 * ring_w;
    let inner2 = inner * inner;
    let size16 = card.icon.map_or(0, |i| u32::from(i.size) * 16);
    let initial = card.name.chars().next().unwrap_or('?');
    let fallback = initial_color(card.name);
    for py in 0..d {
        for px in 0..d {
            // 画素の中心から円の中心までの距離 (2 倍スケール)
            let dx = 2 * px + 1 - d;
            let dy = 2 * py + 1 - d;
            let dist2 = dx * dx + dy * dy;
            if dist2 > r2 + d {
                continue;
            }
            let edge_alpha = if dist2 > r2 - d { 16 } else { 32 };
            let color = if dist2 > inner2 {
                ring
            } else if let Some(icon) = card.icon {
                let ix = inner.max(1) as u32;
                let ox = (px - ring_w).max(0) as u32;
                let oy = (py - ring_w).max(0) as u32;
                let c = sample(&icon, ox * size16 / ix, oy * size16 / ix, (ox + 1) * size16 / ix, (oy + 1) * size16 / ix);
                if card.status == UserStatus::Offline {
                    blend(BG, gray565(c), 16)
                } else if hollow {
                    blend(BG, c, 20)
                } else {
                    c
                }
            } else if card.status == UserStatus::Offline {
                blend(BG, gray565(fallback), 20)
            } else {
                fallback
            };
            let fx = x + px;
            let fy = y + py;
            if (0..WIDTH).contains(&fx) && (0..HEIGHT).contains(&fy) {
                let i = (fy * WIDTH + fx) as usize;
                let under = f.0[i];
                f.0[i] = blend(under, color, edge_alpha);
            }
        }
    }
    if card.icon.is_none() {
        let mut s: String<4> = String::new();
        let _ = s.push(initial);
        let w = text_width(&s);
        f.text(&s, x + d / 2 - w / 2, y + d / 2 - 7, x + d, TEXT);
    }
}

/// 白黒にする (オフラインの人のアイコン)
pub fn gray565(c: u16) -> u16 {
    let r = u32::from((c >> 11) & 31) * 2;
    let g = u32::from((c >> 5) & 63);
    let b = u32::from(c & 31) * 2;
    let l = ((r * 77 + g * 150 + b * 29) >> 8).min(63) as u16;
    ((l >> 1) << 11) | (l << 5) | (l >> 1)
}

/// 名前から決まる色 (アイコンが無い人の丸)
pub(crate) fn initial_color(name: &str) -> u16 {
    let h = name.bytes().fold(2166136261u32, |h, b| (h ^ u32::from(b)).wrapping_mul(16777619));
    let hues = [rgb(40, 20, 50), rgb(14, 30, 52), rgb(12, 40, 30), rgb(50, 30, 12), rgb(46, 16, 26), rgb(24, 24, 44)];
    hues[(h % hues.len() as u32) as usize]
}

/// 小さな丸 (状態の点)
pub(crate) fn dot(f: &mut Frame<'_>, cx: i32, cy: i32, r: i32, c: u16) {
    for y in -r..=r {
        for x in -r..=r {
            let d = x * x + y * y;
            if d <= r * r {
                f.put(cx + x, cy + y, c);
            } else if d <= r * r + r {
                let fx = cx + x;
                let fy = cy + y;
                if (0..WIDTH).contains(&fx) && (0..HEIGHT).contains(&fy) {
                    let i = (fy * WIDTH + fx) as usize;
                    f.0[i] = blend(f.0[i], c, 14);
                }
            }
        }
    }
}

/// 見出し (共通): 左に人数、右に自分の名前と接続の状態、ページ
fn header(f: &mut Frame<'_>, h: &Header<'_>, page: usize, pages: usize) {
    f.fill(0, 0, WIDTH, 16, PANEL);
    f.fill(0, 16, WIDTH, 1, RULE);
    let mut s: String<48> = String::new();
    let _ = write!(s, "{}", h.online);
    let x = text(f, &s, 4, 1, WIDTH, ACCENT);
    s.clear();
    let _ = write!(s, " / {} オンライン", h.favorites);
    let x = text(f, &s, x, 1, WIDTH, SUB);

    // 右端: 接続の状態
    let (label, c) = match h.link {
        Link::Live => ("LIVE", LIVE),
        Link::Syncing => ("同期中", WAIT),
        Link::Offline => ("圏外", status_color(UserStatus::Busy)),
    };
    let lw = text_width(label);
    let lx = WIDTH - 4 - lw;
    text(f, label, lx, 1, WIDTH, c);
    dot(f, lx - 7, 8, 3, c);

    // ページの点
    let mut right = lx - 16;
    if pages > 1 {
        let n = pages.min(8) as i32;
        let start = right - n * 7;
        for i in 0..n {
            let col = if i as usize == page % pages { TEXT } else { DIMTEXT };
            dot(f, start + i * 7 + 3, 8, 2, col);
        }
        right = start - 6;
    }
    // 自分の名前 (入るだけ)
    let me: String<64> = fit(h.me, right - x - 12);
    let mw = text_width(&me);
    if mw > 0 {
        text(f, &me, right - mw, 1, right, DIMTEXT);
    }
}

fn empty(f: &mut Frame<'_>) {
    let msg = "お気に入りの人は、いまだれもいないみたい";
    let w = text_width(msg);
    text(f, msg, (WIDTH - w) / 2, 48, WIDTH, SUB);
}

/// 一言か居場所 (一言を優先)
fn detail<'a>(c: &Card<'a>) -> &'a str {
    if !c.note.is_empty() {
        c.note
    } else if !c.in_game {
        "Web / スマホ"
    } else {
        c.place
    }
}

// ============================================================
// 案 1: タイル
// ============================================================

fn draw_tiles(f: &mut Frame<'_>, cards: &[Card<'_>], page: usize) {
    const N: usize = 6;
    const CELL: i32 = WIDTH / N as i32; // 66
    const D: i32 = 44;
    let start = page * N;
    for (i, c) in cards.iter().skip(start).take(N).enumerate() {
        let cx = (i as i32) * CELL + CELL / 2 + 2;
        let ring = status_color(c.status);
        avatar(f, cx - D / 2, 20, D, c, ring, 3, !c.in_game);
        text_center(f, c.name, cx, 66, CELL - 4, TEXT);
        text_center(f, detail(c), cx, 81, CELL - 4, DIMTEXT);
    }
}

// ============================================================
// 案 2: リスト
// ============================================================

fn draw_list(f: &mut Frame<'_>, cards: &[Card<'_>], page: usize) {
    const COLS: usize = 2;
    const ROWS: usize = 4;
    const COL_W: i32 = WIDTH / COLS as i32;
    const ROW_H: i32 = 19;
    let start = page * COLS * ROWS;
    for (i, c) in cards.iter().skip(start).take(COLS * ROWS).enumerate() {
        let col = (i / ROWS) as i32;
        let row = (i % ROWS) as i32;
        let x = col * COL_W + 3;
        let y = 19 + row * ROW_H;
        if row % 2 == 1 {
            f.fill(col * COL_W, y - 1, COL_W, ROW_H, rgb(3, 5, 9));
        }
        avatar(f, x, y, 17, c, status_color(c.status), 2, !c.in_game);
        let right = (col + 1) * COL_W - 4;
        let name: String<64> = fit(c.name, 96);
        let nx = text(f, &name, x + 21, y + 1, right, TEXT);
        let rest = right - nx - 8;
        if rest > 20 {
            let d: String<96> = fit(detail(c), rest);
            text(f, &d, nx + 8, y + 1, right, DIMTEXT);
        }
    }
    if cards.len() > 1 {
        f.fill(COL_W, 19, 1, ROWS as i32 * ROW_H - 2, RULE);
    }
}

// ============================================================
// 案 3: ピックアップ
// ============================================================

fn draw_spotlight(f: &mut Frame<'_>, cards: &[Card<'_>], page: usize) {
    const PANEL_W: i32 = 196;
    const BIG: i32 = 70;
    let focus = page % cards.len();
    let c = &cards[focus];
    let ring = status_color(c.status);
    // 左: 大きく
    f.fill(0, 17, PANEL_W, HEIGHT - 17, rgb(3, 5, 10));
    f.fill(0, 17, 3, HEIGHT - 17, ring);
    avatar(f, 9, 21, BIG, c, ring, 3, !c.in_game);
    let tx = 9 + BIG + 8;
    let right = PANEL_W - 4;
    let name: String<64> = fit(c.name, right - tx);
    text(f, &name, tx, 24, right, TEXT);
    let status_label = match c.status {
        UserStatus::JoinMe => "Join Me",
        UserStatus::Active => "Online",
        UserStatus::AskMe => "Ask Me",
        UserStatus::Busy => "Busy",
        UserStatus::Offline => "Offline",
    };
    dot(f, tx + 3, 49, 3, ring);
    text(f, status_label, tx + 10, 42, right, ring);
    let place = if c.in_game { c.place } else { "Web / スマホ" };
    let p: String<96> = fit(place, right - tx);
    text(f, &p, tx, 58, right, SUB);
    let n: String<96> = fit(c.note, right - tx);
    text(f, &n, tx, 74, right, DIMTEXT);

    // 右: 全員の小さなアイコン (今の人に枠)
    const S: i32 = 30;
    const GAP: i32 = 3;
    const COLS: i32 = 6;
    const ROWS: i32 = 2;
    let gx = PANEL_W + 6;
    let per = (COLS * ROWS) as usize;
    let first = (focus / per) * per;
    for (k, other) in cards.iter().enumerate().skip(first).take(per) {
        let i = (k - first) as i32;
        let x = gx + (i % COLS) * (S + GAP);
        let y = 22 + (i / COLS) * (S + GAP + 4);
        if k == focus {
            f.fill(x - 2, y - 2, S + 4, S + 4, rgb(16, 18, 26));
        }
        avatar(f, x, y, S, other, status_color(other.status), 2, !other.in_game);
    }
    if cards.len() > first + per {
        let mut s: String<16> = String::new();
        let _ = write!(s, "+{}", cards.len() - first - per);
        text(f, &s, WIDTH - 4 - text_width(&s), 80, WIDTH, DIMTEXT);
    }
}

/// 画面全体を描く。`page` はページ (Spotlight は大きく出す人の番号)。`cards` は並べ替え済み
pub fn draw(f: &mut Frame<'_>, design: Design, header_info: &Header<'_>, cards: &[Card<'_>], page: usize) {
    f.clear(BG);
    let pages = design.pages(cards.len());
    let page = page % pages;
    match design {
        // Spotlight の点はページ (12 人ずつ) ではなく入れ替わる 1 人の位置を出すと多すぎるので出さない
        Design::Spotlight => header(f, header_info, 0, 1),
        _ => header(f, header_info, page, pages),
    }
    if cards.is_empty() {
        empty(f);
        return;
    }
    match design {
        Design::Tiles => draw_tiles(f, cards, page),
        Design::List => draw_list(f, cards, page),
        Design::Spotlight => draw_spotlight(f, cards, page),
    }
}
