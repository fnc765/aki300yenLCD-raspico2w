//! `vrc_friends` の画面 (飾りなし、読みやすさ優先)。暗い地に白い名前、灰色の居場所、数字は右に揃える。
//! [`crate::vrc::design`] と [`crate::vrc::layouts`] の部品を使う純粋な関数 (ホストで見本の画像を作れる)。
//!
//! - [`CleanLayout::Grid6`] … 3×2 で 6 人。名前と移ってからの時間 / ワールドとインスタンスの人数の 2 行
//! - [`CleanLayout::Grid6Thumb`] … 同じ形で、各マスの地をそのワールドのサムネイルにする (採用した形)
//!
//! 自分と同じインスタンスは左端の水色の線で示す。通知は [`crate::vrc::layouts::draw_banner`] (見出しの帯) を使う。

use core::fmt::Write as _;
use crate::font::noto;

use heapless::String;

use crate::vrc::design::{
    BG, Card, IconRef, blend, sample, DIMTEXT, LIVE, Link, PANEL, RULE, SUB, TEXT, WAIT, avatar, dot, fit, status_color, text_width,
};
use crate::vrc::layouts::{
    Head, NEW, NoticeKind, WITH_ME, big_text, pill, since_short, small_text, small_width, users_label,
};
use crate::vrc::screen::{Frame, HEIGHT, WIDTH, rgb};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CleanLayout {
    /// 3 × 2 で 6 人。名前と時間 / ワールドと人数
    Grid6,
    /// [`CleanLayout::Grid6`] の各マスの地を、その人がいるワールドのサムネイル (暗くしたもの) にする
    Grid6Thumb,
}

impl CleanLayout {
    pub const ALL: [CleanLayout; 2] = [CleanLayout::Grid6, CleanLayout::Grid6Thumb];
}

const HEAD_H: i32 = 16;

fn place_of<'a>(c: &Card<'a>) -> &'a str {
    if !c.in_game {
        "Web / スマホ"
    } else {
        c.place
    }
}

/// 右揃えで描く。戻り値は書き始めの x
fn right_text(f: &mut Frame<'_>, s: &str, right: i32, y: i32, c: u16) -> i32 {
    let x = right - text_width(s);
    f.text(s, x, y, right + 1, c);
    x
}

/// 自分と同じインスタンスの印 (左端の線)
fn with_me_bar(f: &mut Frame<'_>, x: i32, y: i32, h: i32) {
    f.fill(x, y, 2, h, WITH_ME);
}

// ============================================================
// 見出し: 左に時計と自分の居場所、右にゲームと Web の人数、ページ、接続の点
// ============================================================

fn head(f: &mut Frame<'_>, h: &Head<'_>, cards: &[Card<'_>], page: usize, pages: usize) {
    f.fill(0, 0, WIDTH, HEAD_H, PANEL);
    f.fill(0, HEAD_H, WIDTH, 1, RULE);

    // 右端から: 接続の点、最後に受け取った時刻、ゲームの中のフレンドの数、ページの点
    let link = match h.link {
        Link::Live => LIVE,
        Link::Syncing => WAIT,
        Link::Offline => status_color(crate::vrc::api::UserStatus::Busy),
    };
    dot(f, WIDTH - 7, 8, 3, link);
    let mut s: String<32> = String::new();
    let mut right = WIDTH - 14;
    if let Some(c) = h.synced {
        let _ = write!(s, "{}:{:02}", c.hour, c.minute);
        right = small_right(f, &s, right, 4, DIMTEXT) - 3;
        right -= icon(f, &SYNC_ICON, right - 9, 3, DIMTEXT) + 8;
    }
    let in_game = cards.iter().filter(|c| c.in_game).count();
    s.clear();
    let _ = write!(s, "{in_game}");
    right = right_text(f, &s, right, 1, TEXT) - 4;
    right -= icon(f, &PERSON_ICON, right - 12, 3, SUB);
    dot(f, right + 9, 11, 2, LIVE);
    right -= 10;
    if pages > 1 {
        for i in (0..pages.min(8)).rev() {
            let on = i == page % pages;
            dot(f, right - 2, 8, 2, if on { TEXT } else { DIMTEXT });
            right -= 7;
        }
    }

    // 左端: 時計と日付 (自分の居場所は出さない。VRChat 中はこの画面を見ないので)
    if let Some(c) = h.clock {
        s.clear();
        let _ = write!(s, "{}:{:02}", c.hour, c.minute);
        let x = f.text(&s, 4, 1, right, TEXT) + 8;
        s.clear();
        let _ = write!(s, "{}/{} {}", c.month, c.day, c.weekday_ja());
        let x = f.text(&s, x, 1, right, SUB) + 12;
        // 前回ログインから: 入りきらなければ出さない
        if let Some(min) = h.last_login_min {
            s.clear();
            let _ = write!(s, "前回ログイン {}", ago(min));
            if x + text_width(&s) <= right - 8 {
                f.text(&s, x, 1, right, DIMTEXT);
            }
        }
    }
}

/// 「35分前」「5時間前」「2日前」
fn ago(min: u32) -> String<16> {
    let mut s = String::new();
    let _ = match min {
        0 => write!(s, "いま"),
        1..=59 => write!(s, "{min}分前"),
        60..=1439 => write!(s, "{}時間前", min / 60),
        _ => write!(s, "{}日前", min / 1440),
    };
    s
}

/// 見出しの絵 ('#' が点)
type Icon = [&'static str];

/// 人 (右下に緑の点を重ねて「オンライン」)
static PERSON_ICON: [&str; 10] = [
    "...###....",
    "..#####...",
    "..#####...",
    "..#####...",
    "...###....",
    "..........",
    ".#######..",
    "#########.",
    "#######...",
    "######....",
];

/// 回る矢印 (最後に受け取った時刻)
static SYNC_ICON: [&str; 9] = [
    "..####.#.",
    ".#....##.",
    "#....###.",
    "#........",
    "#.......#",
    "........#",
    ".###....#",
    ".##....#.",
    ".#.####..",
];

/// 絵を描く。戻り値は幅
fn icon(f: &mut Frame<'_>, rows: &Icon, x: i32, y: i32, c: u16) -> i32 {
    for (r, row) in rows.iter().enumerate() {
        for (col, b) in row.bytes().enumerate() {
            if b == b'#' {
                f.put(x + col as i32, y + r as i32, c);
            }
        }
    }
    rows.first().map_or(0, |r| r.len() as i32)
}

/// オフラインの人の輪と点の色
const OFFLINE: u16 = rgb(26, 27, 32);

/// 誰もいなくて、最近オフラインになった人も知らないとき: 灰色の人の丸と一言
fn empty(f: &mut Frame<'_>) {
    let msg = "お気に入りの人はみんなオフライン";
    let w = 30 + text_width(msg);
    let x = (WIDTH - w) / 2;
    let cy = HEAD_H + (HEIGHT - HEAD_H) / 2;
    ring(f, x + 11, cy, 11, 2, OFFLINE);
    icon(f, &PERSON_ICON, x + 7, cy - 5, OFFLINE);
    f.text(msg, x + 30, cy - 8, WIDTH, SUB);
}

/// 輪 (中心 cx, cy、半径 r、太さ t)
fn ring(f: &mut Frame<'_>, cx: i32, cy: i32, r: i32, t: i32, c: u16) {
    for y in -r..=r {
        for x in -r..=r {
            let d2 = x * x + y * y;
            if d2 <= r * r && d2 > (r - t) * (r - t) {
                f.put(cx + x, cy + y, c);
            }
        }
    }
}

/// 最近オフラインになった人 (6 人まで): 白黒のアイコン、灰色の輪と名前、「オフライン」とその後の時間
fn grid_rules(f: &mut Frame<'_>) {
    f.fill(133, HEAD_H + 4, 1, HEIGHT - HEAD_H - 8, RULE);
    f.fill(267, HEAD_H + 4, 1, HEIGHT - HEAD_H - 8, RULE);
    f.fill(4, HEAD_H + 40, WIDTH - 8, 1, RULE);
}

pub fn draw_offline_cell(f: &mut Frame<'_>, i: usize, c: &Card<'_>) {
    const CW: i32 = 133;
    const CH: i32 = 39;
    const D: i32 = 25;
    let x = (i as i32 % 3) * (CW + 1);
    let y = HEAD_H + 1 + (i as i32 / 3) * (CH + 1);
    avatar(f, x + 5, y + 7, D, c, OFFLINE, 2, false);
    // 右下の灰色の点 (VRChat の状態の点のように)
    dot(f, x + 5 + D - 3, y + 7 + D - 3, 4, BG);
    dot(f, x + 5 + D - 3, y + 7 + D - 3, 3, OFFLINE);
    let tx = x + 5 + D + 4;
    let right = x + CW - 4;
    let mut nr = right;
    if let Some(m) = c.since_min {
        let t = since_short(m);
        nr = small_right(f, &t, right, y + 6, DIMTEXT) - 4;
    }
    let n: String<64> = fit(c.name, nr - tx);
    f.text(&n, tx, y + 3, nr, SUB);
    f.text("オフライン", tx, y + 21, right, DIMTEXT);
}

// ============================================================
// 詰めた案に共通の小さな数字
// ============================================================

/// 「12/32」(定員が分からなければ「12」)
fn users_num(u: (u16, u16)) -> String<12> {
    let mut s = String::new();
    if u.1 > 0 {
        let _ = write!(s, "{}/{}", u.0, u.1);
    } else {
        let _ = write!(s, "{}", u.0);
    }
    s
}

fn small_right(f: &mut Frame<'_>, s: &str, right: i32, y: i32, c: u16) -> i32 {
    let x = right - small_width(s);
    small_text(f, s, x, y, c);
    x
}

const RECENT: u16 = rgb(63, 49, 12);
const SOLO: u16 = rgb(18, 60, 46);

/// 数字の右端を通常の人数と揃え、背景の絵にかかわらず読みやすくする。
fn right_badge(f: &mut Frame<'_>, s: &str, right: i32, y: i32, bg: u16, fg: u16) -> i32 {
    let left = right - small_width(s) - 3;
    pill(f, s, left, y - 2, bg, fg);
    left - 2
}

/// 名前 (ログインしたばかりなら黄色)
fn name_text(f: &mut Frame<'_>, c: &Card<'_>, x: i32, y: i32, right: i32) {
    let n: String<64> = fit(c.name, right - x);
    f.text(&n, x, y, right, if c.fresh { NEW } else { TEXT });
}

// 英数字は人数と同じ 11 px。日本語は 14 px の字を縮めてフォント表の追加を避ける。
fn world_text(f: &mut Frame<'_>, text: &str, x: i32, y: i32, right: i32, color: u16, shadow: bool) {
    let scale = |v: i32| (v * 11 + 7).div_euclid(14);
    let advance = |ch: char| if ch.is_ascii() { noto::SMALL.advance(ch) } else { scale(noto::BODY.advance(ch)) };
    let clipped = text.chars().map(advance).sum::<i32>() > right - x;
    let limit = if clipped { right - noto::SMALL.text_width("..") } else { right };
    let mut draw = |offset: i32, ink| {
        let mut pen = x;
        for ch in text.chars() {
            let width = advance(ch);
            if pen + width > limit { break; }
            let mut buf = [0; 4];
            let glyph = ch.encode_utf8(&mut buf);
            if ch.is_ascii() {
                noto::SMALL.draw_text(glyph, pen, y, limit, |px, py, a| f.mix(px + offset, py + offset, ink, a));
            } else {
                noto::BODY.draw_text(glyph, 0, 0, 16, |px, py, a| {
                    let px = pen + scale(px);
                    if px < limit { f.mix(px + offset, y - 2 + scale(py) + offset, ink, a); }
                });
            }
            pen += width;
        }
        if clipped {
            noto::SMALL.draw_text("..", pen, y, right, |px, py, a| f.mix(px + offset, py + offset, ink, a));
        }
    };
    if shadow { draw(1, BG); }
    draw(0, color);
}

// ============================================================
// 6: 3 × 2 で 6 人
// ============================================================

pub const GRID6_PER_PAGE: usize = 6;

/// 正方形の絵の真ん中の帯を `w`×`h` に引き伸ばして、暗くして敷く (`alpha` は 0..=32 の明るさ)
fn thumb_backdrop(f: &mut Frame<'_>, x: i32, y: i32, w: i32, h: i32, icon: &IconRef<'_>, alpha: u32) {
    let size16 = u32::from(icon.size) * 16;
    // 横は全部、縦は枠の縦横比に合わせて真ん中を切り出す
    let band = (size16 * h as u32 / w as u32).min(size16);
    let top = (size16 - band) / 2;
    let (w32, h32) = (w as u32, h as u32);
    for py in 0..h {
        for px in 0..w {
            let (u, v) = (px as u32, py as u32);
            let c = sample(
                icon,
                u * size16 / w32,
                top + v * band / h32,
                (u + 1) * size16 / w32,
                top + (v + 1) * band / h32,
            );
            f.put(x + px, y + py, blend(BG, c, alpha));
        }
    }
}

/// 影つきの文字 (絵の上でも読めるように)
fn shadow_text(f: &mut Frame<'_>, s: &str, x: i32, y: i32, right: i32, c: u16) -> i32 {
    f.text(s, x + 1, y + 1, right + 1, BG);
    f.text(s, x, y, right, c)
}

fn small_right_shadow(f: &mut Frame<'_>, s: &str, right: i32, y: i32, c: u16) -> i32 {
    small_right(f, s, right + 1, y + 1, BG);
    small_right(f, s, right, y, c)
}

// 移動中だけ 40px の画像を最近傍で拡大。色合成は元の行に対して行う。
fn motion_row<const W: usize>(dst: &mut [u16], icon: &IconRef<'_>, row: i32, height: i32, base: u16, alpha: u32) {
    let sy = 20 + ((2 * row + 1 - height) * 20).div_euclid(W as i32);
    let start = sy as usize * 40;
    let mut colors = [0u16; 40];
    for (d, &p) in colors.iter_mut().zip(&icon.px[start..start + 40]) {
        *d = blend(base, p, alpha);
    }
    for (x, d) in dst.iter_mut().enumerate() {
        *d = colors[(2 * x + 1) * 20 / W];
    }
}

pub fn draw_grid6_cell(f: &mut Frame<'_>, i: usize, c: &Card<'_>, thumbs: bool, moving: bool) {
    const CW: i32 = 133;
    const CH: i32 = 39;
    const D: i32 = 25;
    let x = (i as i32 % 3) * (CW + 1);
    let y = HEAD_H + 1 + (i as i32 / 3) * (CH + 1);
    let pictured = thumbs && c.world_icon.is_some();
    if let (true, Some(icon)) = (thumbs, c.world_icon.as_ref()) {
        if moving && icon.size == 40 {
            for row in 0..CH {
                let start = ((y + row) * WIDTH + x) as usize;
                motion_row::<{CW as usize}>(&mut f.0[start..start + CW.min(WIDTH - x) as usize], icon, row, CH, BG, 13);
            }
        } else {
            thumb_backdrop(f, x, y, CW, CH, icon, 13);
        }
    }
    if c.with_me {
        with_me_bar(f, x + 1, y + 4, CH - 8);
    }
    avatar(f, x + 5, y + 7, D, c, status_color(c.status), 2, !c.in_game);
    let tx = x + 5 + D + 4;
    let right = x + CW - 4;
    let mut nr = right;
    if let Some(m) = c.since_min {
        let t = since_short(m);
        let (bg, fg) = if m <= 5 { (RECENT, BG) } else { (PANEL, TEXT) };
        nr = right_badge(f, &t, right, y + 6, bg, fg);
    }
    let mut wr = right;
    if let Some(u) = c.users {
        let t = users_num(u);
        wr = if u.0 == 1 {
            right_badge(f, &t, right, y + 24, SOLO, BG)
        } else if pictured {
            small_right_shadow(f, &t, right, y + 24, TEXT) - 4
        } else {
            small_right(f, &t, right, y + 24, SUB) - 4
        };
    }
    if pictured {
        let n: String<64> = fit(c.name, nr - tx);
        shadow_text(f, &n, tx, y + 3, nr, if c.fresh { NEW } else { TEXT });
    } else {
        name_text(f, c, tx, y + 3, nr);
    }
    let color = if c.with_me { WITH_ME } else if pictured { TEXT } else { SUB };
    world_text(f, place_of(c), tx, y + 24, wr, color, pictured);
}

// ============================================================
// 全体
// ============================================================

pub fn pages(layout: CleanLayout, cards: &[Card<'_>]) -> usize {
    match layout {
        CleanLayout::Grid6 | CleanLayout::Grid6Thumb => cards.len().div_ceil(GRID6_PER_PAGE).max(1),
    }
}

/// 画面全体
pub fn draw(f: &mut Frame<'_>, layout: CleanLayout, h: &Head<'_>, cards: &[Card<'_>], page: usize) {
    draw_with_offline(f, layout, h, cards, &[], page);
}

/// 画面全体。オンラインのお気に入りが誰もいなければ、最近オフラインになった人 (`offline`、
/// 新しい順、`since_min` はオフラインになってからの分) を VRChat のフレンド一覧のオフラインのように灰色で並べる
pub fn draw_with_offline(f: &mut Frame<'_>, layout: CleanLayout, h: &Head<'_>, cards: &[Card<'_>], offline: &[Card<'_>], page: usize) {
    let page = begin_grid(f, layout, h, cards, page, !offline.is_empty());
    if cards.is_empty() {
        for (i, c) in offline.iter().take(GRID6_PER_PAGE).enumerate() {
            draw_offline_cell(f, i, c);
        }
    } else {
        for (i, c) in cards.iter().skip(page * GRID6_PER_PAGE).take(GRID6_PER_PAGE).enumerate() {
            draw_grid6_cell(f, i, c, matches!(layout, CleanLayout::Grid6Thumb), false);
        }
    }
}

/// Draw the shared header and rules before streaming individual tiles from SD.
pub fn begin_grid(f: &mut Frame<'_>, layout: CleanLayout, h: &Head<'_>, cards: &[Card<'_>], page: usize, has_offline: bool) -> usize {
    f.clear(BG);
    let n = pages(layout, cards);
    let page = page % n;
    head(f, h, cards, page, n);
    if cards.is_empty() && !has_offline {
        empty(f);
    } else {
        grid_rules(f);
    }
    page
}

// ============================================================
// ログインの知らせ: スマホの通知のように、角の丸い札が上から降りてくる
// ============================================================

/// Each tile needs a full avatar and only the center strip of the world image.
/// The grid and popup both sample fewer than 16 of the 40 source rows.
pub fn popup_image<'a>(
    buffer: &mut [u8; 32768], tile: usize, world: bool, slot: usize,
    out: &'a mut [u16; 1600], load: impl FnOnce(&mut [u16; 1600]) -> bool,
) -> Option<&'a [u16]> {
    const AVATAR: usize = 40 * 40 * 2 + 1;
    const STRIP: usize = 40 * 16 * 2 + 1;
    const _: () = assert!((GRID6_PER_PAGE + 1) * (AVATAR + STRIP) <= 32768);
    let offset = tile * (AVATAR + STRIP) + if world { AVATAR } else { 0 };
    let len = if world { STRIP } else { AVATAR };
    let (tag, bytes) = buffer[offset..offset + len].split_first_mut()?;
    let rows = if world { 12 * 40..28 * 40 } else { 0..1600 };
    if usize::from(*tag) == slot + 1 {
        for (pixel, pair) in out[rows].iter_mut().zip(bytes.chunks_exact(2)) {
            *pixel = u16::from_le_bytes([pair[0], pair[1]]);
        }
    } else {
        if !load(out) { return None; }
        for (pair, pixel) in bytes.chunks_exact_mut(2).zip(&out[rows]) {
            pair.copy_from_slice(&pixel.to_le_bytes());
        }
        *tag = (slot + 1) as u8;
    }
    Some(out)
}

/// 札を出しておく時間 (ms)。この間、経過時間を変えながら [`draw_login_popup`] を描き続ける
pub const POPUP_MS: u32 = 6000;
/// 降りてくるまで / 上へ戻るまで (ms)
const POP_IN: u32 = 380;
const POP_OUT: u32 = 300;

pub fn popup_stationary(ms: u32) -> bool {
    (POP_IN..=POPUP_MS - POP_OUT).contains(&ms)
}

/// 札の大きさと置き場所 (止まったとき)。角の丸みは `PR`
const PW: i32 = 372;
const PH: i32 = 70;
const PX: i32 = (WIDTH - PW) / 2;
const PY: i32 = (HEIGHT - PH) / 2;
const PR: i32 = 14;
/// アイコンの直径
const PD: i32 = 46;

/// 札の地 (暗いガラスの色) と縁の明るい線
const GLASS: u16 = rgb(12, 13, 20);
const RIM: u16 = rgb(44, 48, 60);
const SHADOW: u16 = rgb(0, 0, 0);
/// 地に混ぜるワールドの絵の濃さ (0..=32)
const PICTURE_ALPHA: u32 = 7;

fn popup_words(kind: NoticeKind) -> (&'static str, u16) {
    match kind {
        NoticeKind::Online => ("ログインしたよ", NEW),
        NoticeKind::Active => ("Web でオンライン", LIVE),
        NoticeKind::Offline => ("オフラインになった", DIMTEXT),
    }
}

/// 0..=1024 → だんだん遅く (easeOutCubic)
fn ease_out(t: i32) -> i32 {
    let u = 1024 - t.clamp(0, 1024);
    1024 - u * u / 1024 * u / 1024
}

/// 0..=1024 → だんだん速く (easeInQuad)
fn ease_in(t: i32) -> i32 {
    let t = t.clamp(0, 1024);
    t * t / 1024
}

fn isqrt(n: u32) -> u32 {
    if n < 2 {
        return n;
    }
    let mut x = n;
    let mut y = x.div_ceil(2);
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

/// 角の丸い四角 (左上 `(x, y)`、`w`×`h`、角の半径 `r`) の縁からの距離。1/16 px 単位で、内側が負
fn rounded_distance(px: i32, py: i32, x: i32, y: i32, w: i32, h: i32, r: i32) -> i32 {
    // 画素の中心を、四角の中心からの位置にする (1/16 px)
    let cx = (px - x) * 16 + 8 - w * 8;
    let cy = (py - y) * 16 + 8 - h * 8;
    let qx = cx.abs() - (w * 8 - r * 16);
    let qy = cy.abs() - (h * 8 - r * 16);
    let (ox, oy) = (qx.max(0), qy.max(0));
    let outside = if ox > 0 && oy > 0 { isqrt((ox * ox + oy * oy) as u32) as i32 } else { ox.max(oy) };
    outside + qx.max(qy).min(0) - r * 16
}

/// 正方形の絵を `w`×`h` の枠に (横は全部、縦は真ん中を) 線形補間で引き伸ばしたときの、枠内 `(qx, qy)` の色。
/// 40 px の絵を大きく伸ばしてもマス目が目立たない
fn bilinear(icon: &IconRef<'_>, w: i32, h: i32, qx: i32, qy: i32) -> Option<u16> {
    let size = i32::from(icon.size);
    if size < 2 || icon.px.len() < (size * size) as usize {
        return None;
    }
    // 元の絵の座標 (1/256 画素単位)
    let span = (size - 1) * 256;
    let band = (span * h / w).min(span);
    let top = (span - band) / 2;
    let u = qx.clamp(0, w - 1) * span / (w - 1).max(1);
    let v = top + qy.clamp(0, h - 1) * band / (h - 1).max(1);
    let (x0, wx) = (u >> 8, u & 0xff);
    let (y0, wy) = (v >> 8, v & 0xff);
    let (x1, y1) = ((x0 + 1).min(size - 1), (y0 + 1).min(size - 1));
    let px = |sx: i32, sy: i32| icon.px[(sy * size + sx) as usize];
    let ch = |c: u16| ((c >> 11) as i32, ((c >> 5) & 0x3f) as i32, (c & 0x1f) as i32);
    let (a, b, c, d) = (ch(px(x0, y0)), ch(px(x1, y0)), ch(px(x0, y1)), ch(px(x1, y1)));
    let mix = |a: i32, b: i32, c: i32, d: i32| {
        let top = a * (256 - wx) + b * wx;
        let bottom = c * (256 - wx) + d * wx;
        (top * (256 - wy) + bottom * wy) >> 16
    };
    Some(((mix(a.0, b.0, c.0, d.0) << 11) | (mix(a.1, b.1, c.1, d.1) << 5) | mix(a.2, b.2, c.2, d.2)) as u16)
}

/// 札の下のやわらかい影 (少し下にずらして、外へ行くほど薄く)
fn soft_shadow(f: &mut Frame<'_>, x: i32, y: i32) {
    const SPREAD: i32 = 6;
    const DROP: i32 = 3;
    let (sy, sx) = (y + DROP, x);
    for py in (sy - SPREAD).max(0)..(sy + PH + SPREAD).min(HEIGHT) {
        for px in (sx - SPREAD).max(0)..(sx + PW + SPREAD).min(WIDTH) {
            if (x + PR..x + PW - PR).contains(&px) && (y + 1..y + PH - 1).contains(&py) {
                continue;
            }
            let d = rounded_distance(px, py, sx, sy, PW, PH, PR);
            // 縁の内側 1 px から外へ SPREAD px で消える。濃さは最大 14/32
            let a = (SPREAD * 16 - d.max(-16)) * 14 / (SPREAD * 16 + 16);
            if a > 0 {
                let i = (py * WIDTH + px) as usize;
                f.0[i] = blend(f.0[i], SHADOW, a.min(14) as u32);
            }
        }
    }
}

/// 札の地: 暗いガラスの色に、そのワールドの絵をうっすら混ぜる。角は丸く (縁はなめらかに)、縁は細く明るい
fn glass_card(f: &mut Frame<'_>, x: i32, y: i32, picture: Option<&IconRef<'_>>) {
    for py in y.max(0)..(y + PH).min(HEIGHT) {
        for px in x.max(0)..(x + PW).min(WIDTH) {
            let d = rounded_distance(px, py, x, y, PW, PH, PR);
            // 縁の上は半透明にして角をなめらかにする (0..=32)
            let cover = ((8 - d).clamp(0, 16) * 2) as u32;
            if cover == 0 {
                continue;
            }
            let tint = match picture.and_then(|icon| bilinear(icon, PW, PH, px - x, py - y)) {
                Some(c) => blend(GLASS, c, PICTURE_ALPHA),
                None => GLASS,
            };
            let i = (py * WIDTH + px) as usize;
            // 内側 1.5 px ほどの細い縁
            let c = if d > -24 { blend(tint, RIM, 12) } else { tint };
            f.0[i] = blend(f.0[i], c, cover);
        }
    }
}

/// ログインの知らせ。下の画面を描いた後に重ねる。`ms` は出し始めてからの時間 (0..[`POPUP_MS`])。
/// スマホの通知のように、角の丸い札が上から降りてきて止まり、最後は上へ戻る。
/// 札の中は左にアイコン、右に名前 (大きく) と「いま」、その下に知らせと居場所
pub fn draw_login_popup(f: &mut Frame<'_>, who: &Card<'_>, kind: NoticeKind, ms: u32) {
    if ms >= POPUP_MS {
        return;
    }
    let (words, accent) = popup_words(kind);
    let t_in = (ms * 1024 / POP_IN).min(1024) as i32;
    let t_out = if ms + POP_OUT > POPUP_MS { ((ms + POP_OUT - POPUP_MS) * 1024 / POP_OUT).min(1024) as i32 } else { 0 };

    // 1) 下の画面を少し暗くする
    let shown = t_in * (1024 - t_out) / 1024;
    let dim = (12 * shown / 1024) as u32;
    if dim > 0 {
        for p in f.0.iter_mut() {
            *p = blend(*p, BG, dim);
        }
    }

    // 2) 札の位置: 画面の上の外から降りてきて、最後は上へ戻る
    let travel = PY + PH + 10;
    let y = PY - travel * (1024 - ease_out(t_in)) / 1024 - travel * ease_in(t_out) / 1024;
    if y + PH + 9 <= 0 {
        return;
    }

    // 3) 影と札
    if popup_stationary(ms) {
        soft_shadow(f, PX, y);
        glass_card(f, PX, y, who.world_icon.as_ref());
    } else {
        // 移動中は四隅だけ距離を計算し、止まったら影と線形補間を戻す。
        for py in y.max(0)..(y + PH).min(HEIGHT) {
            let start = (py * WIDTH + PX) as usize;
            let dst = &mut f.0[start..start + PW as usize];
            let mut inset = 0;
            while inset < PR && rounded_distance(PX + inset, py, PX, y, PW, PH, PR) > 0 {
                inset += 1;
            }
            let n = inset as usize;
            let mut row = [GLASS; PW as usize];
            if let Some(icon) = who.world_icon.as_ref().filter(|i| i.size == 40) {
                motion_row::<{PW as usize}>(&mut row, icon, py - y, PH, GLASS, PICTURE_ALPHA);
            }
            let end = PW as usize - n;
            dst[n..end].copy_from_slice(&row[n..end]);
            if py == y || py == y + PH - 1 {
                dst[n..end].fill(RIM);
            } else {
                dst[n] = RIM;
                dst[end - 1] = RIM;
            }
        }
    }

    // 4) アイコン (輪の色はいまの状態)
    let ax = PX + 12;
    let ay = y + (PH - PD) / 2;
    avatar(f, ax, ay, PD, who, status_color(who.status), 2, !who.in_game);

    // 5) 1 行目: 名前 (2 倍) と、右に「いま」
    let tx = ax + PD + 12;
    let right = PX + PW - 14;
    let now = "いま";
    let nr = right - text_width(now) - 10;
    f.text(now, right - text_width(now), y + 14, right + 1, DIMTEXT);
    let n: String<64> = fit(who.name, (nr - tx) / 2);
    big_text(f, &n, tx + 1, y + 10, nr + 1, BG);
    big_text(f, &n, tx, y + 9, nr, TEXT);

    // 6) 2 行目: 知らせ (その色)、居場所、右に人数
    let by = y + PH - 26;
    let mut pr = right;
    if let Some(u) = who.users {
        let s = users_label(u);
        pr = right - text_width(&s);
        f.text(&s, pr, by, right + 1, if u.0 == 1 { SOLO } else { SUB });
        pr -= 10;
    }
    let x = f.text(words, tx, by, pr, accent);
    let place = place_of(who);
    if x + 24 < pr && !place.is_empty() {
        world_text(f, place, x + 10, by + 3, pr, if who.with_me { WITH_ME } else { SUB }, false);
    }
}
