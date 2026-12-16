//! 次の画面の案を、にぎやかな見た目にしたもの。ピンクの放射の地、白いフチと影のあるカード、
//! 黄色いきらきらと紙吹雪。VRC Friend Connect の紹介画像の雰囲気を 400×96 に移した試作で、
//! [`crate::vrc::design`] と [`crate::vrc::layouts`] の部品を使う純粋な関数 (ホストで見本の画像を作れる)。
//!
//! - [`PopLayout::Tiles`] 1: 6 人のタイル (名前と、居場所 / 人数・時間を交互に)
//! - [`PopLayout::Cards`] 2: 3 人のカード (名前・状態 / ワールドの絵と名前 / 人数・時間)
//! - [`PopLayout::Worlds`] 3: ワールドごとのカード 2 枚 (ワールドの絵・名前・人数 / そこにいる人)
//!
//! 自分と同じインスタンスは黄色 (フチと「ME」の札)。通知は [`draw_notice`] (画面全体) と
//! [`draw_toast`] (見出しの帯)。

use core::fmt::Write as _;

use heapless::String;

use crate::vrc::api::UserStatus;
use crate::vrc::design::{Card, IconRef, Link, avatar, fit, initial_color, sample, status_color, text_width};
use crate::vrc::layouts::{GroupKind, Head, big_text, groups, pill, since_short, small_text, small_width, users_short};
use crate::vrc::screen::{Frame, HEIGHT, WIDTH, rgb};

// ============================================================
// 色
// ============================================================

pub const PINK: u16 = rgb(56, 8, 34);
pub const PINK_RAY: u16 = rgb(61, 16, 41);
pub const NAVY: u16 = rgb(5, 4, 14);
pub const CARD: u16 = rgb(8, 9, 19);
pub const CARD_LINE: u16 = rgb(18, 20, 34);
pub const WHITE: u16 = rgb(63, 63, 63);
pub const SOFT: u16 = rgb(44, 46, 54);
pub const MUTED: u16 = rgb(28, 30, 40);
pub const YELLOW: u16 = rgb(63, 54, 8);
pub const CYAN: u16 = rgb(14, 56, 60);
pub const GREEN: u16 = rgb(10, 50, 26);
pub const SLATE: u16 = rgb(18, 20, 36);
const CONFETTI_PINK: u16 = rgb(63, 42, 54);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PopLayout {
    Tiles,
    Cards,
    Worlds,
}

impl PopLayout {
    pub const ALL: [PopLayout; 3] = [PopLayout::Tiles, PopLayout::Cards, PopLayout::Worlds];
}

// ============================================================
// 部品
// ============================================================

/// 角を丸めるとき、端から `row` 行目を何画素へこませるか
fn corner_inset(r: i32, row: i32) -> i32 {
    let dy = 2 * (r - row) - 1;
    (0..r).find(|&i| {
        let dx = 2 * (r - i) - 1;
        dx * dx + dy * dy <= 4 * r * r
    })
    .unwrap_or(r)
}

/// 角の丸い四角 (塗り)
pub fn rrect(f: &mut Frame<'_>, x: i32, y: i32, w: i32, h: i32, r: i32, c: u16) {
    let r = r.min(w / 2).min(h / 2).max(0);
    for row in 0..h {
        let edge = row.min(h - 1 - row);
        let inset = if edge < r { corner_inset(r, edge) } else { 0 };
        f.fill(x + inset, y + row, w - 2 * inset, 1, c);
    }
}

/// シール風の板: 紺の影 (右下 2 px) と紺の縁、`border` の太いフチ (2 px)、中を `fill`
pub fn sticker(f: &mut Frame<'_>, x: i32, y: i32, w: i32, h: i32, r: i32, fill: u16, border: u16) {
    rrect(f, x + 2, y + 2, w, h, r, NAVY);
    rrect(f, x, y, w, h, r, NAVY);
    rrect(f, x + 1, y + 1, w - 2, h - 2, r - 1, border);
    rrect(f, x + 3, y + 3, w - 6, h - 6, (r - 2).max(1), fill);
}

/// 下の方から広がる放射の地
pub fn burst(f: &mut Frame<'_>, cx: i32, cy: i32) {
    burst_rect(f, cx, cy, 0, 0, WIDTH, HEIGHT);
}

/// 放射の地を `[x0, x1) × [y0, y1)` だけ描き直す
fn burst_rect(f: &mut Frame<'_>, cx: i32, cy: i32, x0: i32, y0: i32, x1: i32, y1: i32) {
    for y in y0.max(0)..y1.min(HEIGHT) {
        let dy = (cy - y).max(1);
        for x in x0.max(0)..x1.min(WIDTH) {
            // 中心からの傾き (dx/dy) を刻んで、1 つおきに明るい筋にする
            let k = ((x - cx) * 10).div_euclid(dy);
            f.put(x, y, if k.rem_euclid(2) == 0 { PINK_RAY } else { PINK });
        }
    }
}

/// 紙吹雪 (決まった並び)。`seed` で並びを変える
pub fn confetti(f: &mut Frame<'_>, seed: u32, count: usize) {
    let mut s = seed.wrapping_mul(2654435761).wrapping_add(1);
    let mut next = move || {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        s >> 8
    };
    let colors = [YELLOW, CYAN, WHITE, NAVY, CONFETTI_PINK, YELLOW];
    for _ in 0..count {
        let x = (next() % WIDTH as u32) as i32;
        let y = (next() % HEIGHT as u32) as i32;
        let c = colors[(next() % colors.len() as u32) as usize];
        match next() % 4 {
            0 => f.fill(x, y, 4, 2, c),
            1 => f.fill(x, y, 2, 4, c),
            2 => f.fill(x, y, 2, 2, c),
            _ => {
                // くるっとした線
                for (dx, dy) in [(0, 0), (1, 1), (2, 1), (3, 0), (4, 0), (5, 1)] {
                    f.put(x + dx, y + dy, c);
                }
            }
        }
    }
}

/// 四方に光るきらきら。`s` は腕の長さ
pub fn sparkle(f: &mut Frame<'_>, cx: i32, cy: i32, s: i32, c: u16) {
    for t in -s..=s {
        f.put(cx + t, cy, c);
        f.put(cx, cy + t, c);
        if t.abs() <= s / 3 {
            f.put(cx + t, cy - 1, c);
            f.put(cx + t, cy + 1, c);
            f.put(cx - 1, cy + t, c);
            f.put(cx + 1, cy + t, c);
        }
    }
}

/// 太字 (1 px ずらして 2 回描く)。戻り値は描いた後の x
fn bold(f: &mut Frame<'_>, s: &str, x: i32, y: i32, right: i32, c: u16) -> i32 {
    f.text(s, x + 1, y, right + 1, c);
    f.text(s, x, y, right, c) + 1
}

/// 縁取りの太字 (ピンクの地の上に白で書く用)
fn outlined(f: &mut Frame<'_>, s: &str, x: i32, y: i32, right: i32, fg: u16, ol: u16) -> i32 {
    for dy in -1..=1 {
        for dx in -1..=2 {
            f.text(s, x + dx, y + dy, right + 2, ol);
        }
    }
    bold(f, s, x, y, right, fg)
}

/// 太字を中央揃え
fn bold_center(f: &mut Frame<'_>, s: &str, cx: i32, y: i32, width: i32, c: u16) {
    let t: String<96> = fit(s, width - 1);
    let w = text_width(&t) + 1;
    bold(f, &t, cx - w / 2, y, cx + width / 2, c);
}

fn center(f: &mut Frame<'_>, s: &str, cx: i32, y: i32, width: i32, c: u16) {
    let t: String<96> = fit(s, width);
    let w = text_width(&t);
    f.text(&t, cx - w / 2, y, cx + width / 2 + 1, c);
}

/// 正方形の絵 (角を 1 画素落とす)。絵が無ければ `name` の頭文字の色の四角
fn square(f: &mut Frame<'_>, x: i32, y: i32, d: i32, icon: Option<IconRef<'_>>, name: &str, under: u16) {
    match icon {
        Some(icon) => {
            let size16 = u32::from(icon.size) * 16;
            let dd = d as u32;
            for py in 0..d {
                for px in 0..d {
                    let (u, v) = (px as u32, py as u32);
                    let c = sample(&icon, u * size16 / dd, v * size16 / dd, (u + 1) * size16 / dd, (v + 1) * size16 / dd);
                    f.put(x + px, y + py, c);
                }
            }
        }
        None => {
            f.fill(x, y, d, d, initial_color(name));
            let mut s: String<4> = String::new();
            let _ = s.push(name.chars().next().unwrap_or('?'));
            let w = text_width(&s);
            f.text(&s, x + d / 2 - w / 2, y + d / 2 - 7, x + d, WHITE);
        }
    }
    for (cx, cy) in [(x, y), (x + d - 1, y), (x, y + d - 1), (x + d - 1, y + d - 1)] {
        f.put(cx, cy, under);
    }
}

fn status_label(s: UserStatus) -> &'static str {
    match s {
        UserStatus::JoinMe => "join me",
        UserStatus::Active => "active",
        UserStatus::AskMe => "ask me",
        UserStatus::Busy => "busy",
        UserStatus::Offline => "offline",
    }
}

fn place_of<'a>(c: &Card<'a>) -> &'a str {
    if !c.in_game {
        "Web / スマホ"
    } else {
        c.place
    }
}

/// 黄色い「ME」(自分と同じインスタンス)
fn me_pill(f: &mut Frame<'_>, x: i32, y: i32) -> i32 {
    pill(f, "ME", x, y, YELLOW, NAVY)
}

fn new_pill(f: &mut Frame<'_>, x: i32, y: i32) -> i32 {
    pill(f, "NEW", x, y, YELLOW, NAVY)
}

fn users_pill(f: &mut Frame<'_>, u: (u16, u16), x: i32, y: i32) -> i32 {
    pill(f, &users_short(u), x, y, SLATE, SOFT)
}

/// 7×7 の時計 (時間の印)
fn clock(f: &mut Frame<'_>, x: i32, y: i32, c: u16) {
    const ROWS: [u8; 7] = [0x1c, 0x22, 0x49, 0x4f, 0x41, 0x22, 0x1c];
    for (r, bits) in ROWS.iter().enumerate() {
        for col in 0..7 {
            if bits & (0x40 >> col) != 0 {
                f.put(x + col, y + r as i32, c);
            }
        }
    }
}

/// 時計と「42m」の札。戻り値は幅
fn since_pill(f: &mut Frame<'_>, min: u16, x: i32, y: i32) -> i32 {
    let s = since_short(min);
    let w = small_width(&s) + 6 + 8;
    rrect(f, x, y, w, 11, 2, SLATE);
    clock(f, x + 2, y + 2, SOFT);
    small_text(f, &s, x + 11, y + 2, SOFT);
    w
}

/// 時計と「42m」(札なし)
fn since_plain(f: &mut Frame<'_>, min: u16, x: i32, y: i32, c: u16) {
    clock(f, x, y, c);
    small_text(f, &since_short(min), x + 9, y, c);
}

/// 丸の中に人の形 (見出しの印)
fn person_badge(f: &mut Frame<'_>, cx: i32, cy: i32) {
    for y in -6..=6 {
        for x in -6..=6 {
            let d = x * x + y * y;
            if d <= 30 {
                f.put(cx + x, cy + y, YELLOW);
            } else if d <= 42 {
                f.put(cx + x, cy + y, NAVY);
            }
        }
    }
    small_text(f, "@", cx - 2, cy - 3, NAVY);
}

// ============================================================
// 見出し: 左に白い札 (オンラインの人数)、自分の居場所、右に接続
// ============================================================

const BODY_Y: i32 = 21;
const BODY_H: i32 = 72;

fn head(f: &mut Frame<'_>, h: &Head<'_>, page: usize, pages: usize) {
    // 白い札
    let mut n: String<16> = String::new();
    let _ = write!(n, "{}/{}人", h.online, h.favorites);
    let lw = 3 + 15 + 3 + text_width(&n) + 1 + 7;
    sticker(f, 2, 0, lw, 19, 6, WHITE, WHITE);
    person_badge(f, 12, 9);
    bold(f, &n, 21, 3, 2 + lw, NAVY);

    // 右端: 接続
    let (label, c) = match h.link {
        Link::Live => ("LIVE", GREEN),
        Link::Syncing => ("同期中", rgb(50, 36, 0)),
        Link::Offline => ("圏外", rgb(52, 8, 8)),
    };
    let w = text_width(label) + 9;
    let x = WIDTH - 4 - w;
    rrect(f, x - 1, 1, w + 2, 17, 6, NAVY);
    rrect(f, x, 2, w, 15, 5, c);
    bold(f, label, x + 4, 2, WIDTH, WHITE);

    // ページの点
    let mut right = x - 6;
    if pages > 1 {
        let n = pages.min(6) as i32;
        let start = right - n * 8;
        for i in 0..n {
            let cx = start + i * 8 + 4;
            rrect(f, cx - 3, 6, 7, 7, 3, NAVY);
            let col = if i as usize == page % pages { WHITE } else { PINK_RAY };
            rrect(f, cx - 2, 7, 5, 5, 2, col);
        }
        right = start - 4;
    }

    // 自分の居場所
    let me = &h.me;
    let mut x = 2 + lw + 6;
    if me.world.is_empty() {
        outlined(f, "ゲームの外", x, 3, right, SOFT, NAVY);
        return;
    }
    x += me_pill(f, x, 5) + 4;
    // 人数と時間の札を先に測って、ワールド名に残りの幅をあげる
    let uw = me.users.map_or(0, |u| small_width(&users_short(u)) + 6 + 3);
    let sw = me.since_min.map_or(0, |m| small_width(&since_short(m)) + 6 + 8 + 3);
    let name: String<96> = fit(me.world, right - x - uw - sw - 6);
    // 文字の後ろの紙吹雪を消す (字に紛れて読みにくい)
    burst_rect(f, WIDTH / 2, 190, x - 2, 0, x + text_width(&name) + 4, 20);
    let mut tx = outlined(f, &name, x, 3, right, WHITE, NAVY) + 5;
    if let Some(u) = me.users {
        tx += users_pill(f, u, tx, 5) + 3;
    }
    if let Some(m) = me.since_min {
        since_pill(f, m, tx, 5);
    }
}

fn empty(f: &mut Frame<'_>) {
    let msg = "お気に入りの人は、いまだれもいないみたい";
    let w = text_width(msg) + 16;
    let x = (WIDTH - w) / 2;
    sticker(f, x, 42, w, 22, 6, WHITE, WHITE);
    f.text(msg, x + 8, 46, x + w, NAVY);
    sparkle(f, x - 8, 40, 5, YELLOW);
    sparkle(f, x + w + 8, 66, 4, YELLOW);
}

// ============================================================
// 1: タイル (6 人)
// ============================================================

pub const TILES_PER_PAGE: usize = 6;

fn draw_tiles(f: &mut Frame<'_>, cards: &[Card<'_>], page: usize, phase: usize) {
    const W: i32 = 63;
    const STEP: i32 = 66;
    const D: i32 = 34;
    for (i, c) in cards.iter().skip(page * TILES_PER_PAGE).take(TILES_PER_PAGE).enumerate() {
        let x = 3 + i as i32 * STEP;
        let y = BODY_Y;
        sticker(f, x, y, W, BODY_H, 7, CARD, if c.with_me { YELLOW } else { WHITE });
        let cx = x + W / 2;
        avatar(f, cx - D / 2, y + 6, D, c, status_color(c.status), 3, !c.in_game);
        if c.fresh {
            new_pill(f, x + 3, y + 4);
            sparkle(f, x + W - 9, y + 9, 4, YELLOW);
        } else if c.with_me {
            me_pill(f, x + 4, y + 4);
        }
        bold_center(f, c.name, cx, y + 41, W - 8, WHITE);
        // 2 行目: 偶数は居場所、奇数は人数と時間の札
        let has_extra = c.users.is_some() || c.since_min.is_some();
        if phase % 2 == 1 && has_extra {
            let mut s: String<8> = String::new();
            let uw = c.users.map(|u| {
                let _ = write!(s, "@{}", u.0);
                small_width(&s) + 6
            });
            let sw = c.since_min.map(|m| small_width(&since_short(m)) + 14);
            let total = uw.unwrap_or(0) + sw.unwrap_or(0) + if uw.is_some() && sw.is_some() { 3 } else { 0 };
            let mut px = cx - total / 2;
            if uw.is_some() {
                px += pill(f, &s, px, y + 58, SLATE, SOFT) + 3;
            }
            if let Some(m) = c.since_min {
                since_pill(f, m, px, y + 58);
            }
        } else {
            center(f, place_of(c), cx, y + 55, W - 8, MUTED);
        }
    }
}

// ============================================================
// 2: カード (3 人)
// ============================================================

pub const CARDS_PER_PAGE: usize = 3;

fn draw_cards(f: &mut Frame<'_>, cards: &[Card<'_>], page: usize) {
    const W: i32 = 128;
    const STEP: i32 = 132;
    const D: i32 = 30;
    for (i, c) in cards.iter().skip(page * CARDS_PER_PAGE).take(CARDS_PER_PAGE).enumerate() {
        let x = 4 + i as i32 * STEP;
        let y = BODY_Y;
        sticker(f, x, y, W, BODY_H, 8, CARD, if c.with_me { YELLOW } else { WHITE });
        let ring = status_color(c.status);
        avatar(f, x + 6, y + 6, D, c, ring, 3, !c.in_game);
        let right = x + W - 6;
        let name_right = if c.fresh { right - 14 } else { right };
        let n: String<64> = fit(c.name, name_right - (x + 42) - 1);
        bold(f, &n, x + 42, y + 5, name_right, WHITE);
        if c.fresh {
            sparkle(f, right - 5, y + 11, 5, YELLOW);
        }
        // 状態
        crate::vrc::design::dot(f, x + 45, y + 28, 3, ring);
        f.text(status_label(c.status), x + 52, y + 21, right, ring);
        if c.fresh {
            new_pill(f, right - 22, y + 23);
        }
        // ワールド
        f.fill(x + 6, y + 39, W - 12, 1, CARD_LINE);
        let tx = x + 6 + 15 + 5;
        if c.in_game && c.instance != 0 {
            square(f, x + 6, y + 42, 15, c.world_icon, c.place, CARD);
        } else {
            rrect(f, x + 6, y + 42, 15, 15, 3, SLATE);
            small_text(f, if c.in_game { "?" } else { "@" }, x + 11, y + 46, SOFT);
        }
        let p: String<96> = fit(place_of(c), right - tx);
        f.text(&p, tx, y + 42, right, SOFT);
        // 札: ME、人数、時間
        let mut px = x + 6;
        if c.with_me {
            px += me_pill(f, px, y + 58) + 3;
        }
        if let Some(u) = c.users {
            px += users_pill(f, u, px, y + 58) + 3;
        }
        if let Some(m) = c.since_min {
            since_pill(f, m, px, y + 58);
        }
    }
}

// ============================================================
// 3: ワールドごと (2 枚)
// ============================================================

pub const WORLD_ROWS: usize = 2;

fn world_pages(cards: &[Card<'_>], me: u32) -> usize {
    groups(cards, me).len().div_ceil(WORLD_ROWS).max(1)
}

fn draw_worlds(f: &mut Frame<'_>, cards: &[Card<'_>], me: u32, page: usize) {
    const H: i32 = 35;
    const LEFT: i32 = 170;
    const SLOTS: usize = 3;
    const INNER_RIGHT: i32 = WIDTH - 10;
    let gs = groups(cards, me);
    for (row, g) in gs.iter().skip(page * WORLD_ROWS).take(WORLD_ROWS).enumerate() {
        let x = 2;
        let y = BODY_Y + row as i32 * (H + 2);
        let lead = &cards[g.first];
        let mine = g.kind == GroupKind::Instance && me != 0 && lead.instance == me;
        sticker(f, x, y, WIDTH - 7, H, 8, CARD, if mine { YELLOW } else { WHITE });
        // 左: ワールドの絵、名前、札
        match g.kind {
            GroupKind::Instance => square(f, x + 5, y + 4, 27, lead.world_icon, lead.place, CARD),
            GroupKind::Private | GroupKind::Web => {
                rrect(f, x + 5, y + 4, 27, 27, 4, SLATE);
                small_text(f, if g.kind == GroupKind::Web { "@" } else { "?" }, x + 16, y + 14, SOFT);
            }
        }
        let title = match g.kind {
            GroupKind::Instance => lead.place,
            GroupKind::Private => "プライベート",
            GroupKind::Web => "Web / スマホ",
        };
        let t: String<96> = fit(title, LEFT - 40 - 1);
        bold(f, &t, x + 38, y + 3, x + LEFT - 2, if mine { YELLOW } else { WHITE });
        let mut px = x + 38;
        if mine {
            px += me_pill(f, px, y + 20) + 3;
        }
        if g.kind == GroupKind::Instance {
            if let Some(u) = lead.users {
                users_pill(f, u, px, y + 20);
            }
        } else {
            let mut s: String<8> = String::new();
            let _ = write!(s, "@{}", g.members.len());
            pill(f, &s, px, y + 20, SLATE, SOFT);
        }
        f.fill(x + LEFT - 2, y + 6, 1, H - 12, CARD_LINE);
        // 右: そこにいる人
        // 人が少なければ 1 人分を広く (名前が切れにくい)。あふれるときは右に「+N」の分を空ける
        let shown = g.members.len().min(SLOTS) as i32;
        let more_w = if g.members.len() > SLOTS { 22 } else { 0 };
        let slot = ((INNER_RIGHT - more_w - (x + LEFT + 4)) / shown).min(110);
        for (k, &m) in g.members.iter().take(SLOTS).enumerate() {
            let c = &cards[m as usize];
            let sx = x + LEFT + 4 + k as i32 * slot;
            avatar(f, sx, y + 5, 25, c, status_color(c.status), 2, !c.in_game);
            let right = sx + slot - 3;
            let n: String<64> = fit(c.name, right - sx - 28);
            f.text(&n, sx + 28, y + 3, right, WHITE);
            if c.fresh {
                new_pill(f, sx + 28, y + 20);
            } else if let Some(min) = c.since_min {
                since_plain(f, min, sx + 28, y + 22, MUTED);
            }
        }
        if g.members.len() > SLOTS {
            let mut s: String<8> = String::new();
            let _ = write!(s, "+{}", g.members.len() - SLOTS);
            pill(f, &s, INNER_RIGHT - small_width(&s) - 6, y + 12, YELLOW, NAVY);
        }
    }
}

// ============================================================
// 全体
// ============================================================

pub fn pages(layout: PopLayout, cards: &[Card<'_>], me: u32) -> usize {
    match layout {
        PopLayout::Tiles => cards.len().div_ceil(TILES_PER_PAGE).max(1),
        PopLayout::Cards => cards.len().div_ceil(CARDS_PER_PAGE).max(1),
        PopLayout::Worlds => world_pages(cards, me),
    }
}

/// 地 (放射と紙吹雪) を描く。どの画面も最初にこれ
pub fn backdrop(f: &mut Frame<'_>, seed: u32) {
    burst(f, WIDTH / 2, 190);
    confetti(f, seed, 70);
}

/// 画面全体。`phase` は 1 の 2 行目の切り替え (数秒ごとに 1 進める)
pub fn draw(f: &mut Frame<'_>, layout: PopLayout, h: &Head<'_>, cards: &[Card<'_>], page: usize, phase: usize) {
    backdrop(f, 7);
    let n = pages(layout, cards, h.me.instance);
    let page = page % n;
    head(f, h, page, n);
    if cards.is_empty() {
        empty(f);
        return;
    }
    match layout {
        PopLayout::Tiles => draw_tiles(f, cards, page, phase),
        PopLayout::Cards => draw_cards(f, cards, page),
        PopLayout::Worlds => draw_worlds(f, cards, h.me.instance, page),
    }
}

// ============================================================
// 通知
// ============================================================

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PopNotice {
    /// ゲームに入った
    Login,
    /// 自分のいるインスタンスに来た
    Joined,
    /// オフラインになった
    Offline,
}

fn notice_words(kind: PopNotice) -> (&'static str, u16) {
    match kind {
        PopNotice::Login => ("がログインしたよ！", YELLOW),
        PopNotice::Joined => ("が合流したよ！", CYAN),
        PopNotice::Offline => ("がオフラインに", SOFT),
    }
}

/// 見出しの帯を数秒だけ通知に替える (下の画面はそのまま)
pub fn draw_toast(f: &mut Frame<'_>, who: &Card<'_>, kind: PopNotice) {
    let (words, c) = notice_words(kind);
    f.fill(0, 0, WIDTH, 20, NAVY);
    rrect(f, 1, 0, WIDTH - 2, 19, 6, c);
    rrect(f, 3, 2, WIDTH - 6, 15, 5, CARD);
    avatar(f, 6, 3, 13, who, status_color(who.status), 1, !who.in_game);
    let n: String<64> = fit(who.name, 140);
    let x = bold(f, &n, 23, 2, WIDTH, WHITE);
    let x = bold(f, words, x + 1, 2, WIDTH, c);
    if kind != PopNotice::Offline {
        let mut right = WIDTH - 8;
        if let Some(u) = who.users {
            right -= users_pill(f, u, right - small_width(&users_short(u)) - 6, 4) + 4;
        }
        let p: String<96> = fit(place_of(who), right - x - 10);
        let pw = text_width(&p);
        f.text(&p, right - pw, 2, right, SOFT);
    }
    sparkle(f, x + 3, 4, 3, YELLOW);
}

/// 画面全体を数秒だけその人にする (写真の札、名前を大きく、紙吹雪)
pub fn draw_notice(f: &mut Frame<'_>, who: &Card<'_>, kind: PopNotice) {
    let (words, c) = notice_words(kind);
    burst(f, 48, 140);
    confetti(f, 21, 110);
    // 写真の札
    sticker(f, 8, 6, 82, 82, 7, WHITE, WHITE);
    square(f, 13, 11, 72, who.icon, who.name, WHITE);
    crate::vrc::design::dot(f, 80, 80, 6, NAVY);
    crate::vrc::design::dot(f, 80, 80, 5, status_color(who.status));
    sparkle(f, 92, 8, 6, YELLOW);
    sparkle(f, 6, 86, 4, YELLOW);

    // 名前の白い札 (2 倍の字)
    let tx = 104;
    let n: String<64> = fit(who.name, (WIDTH - tx - 30) / 2);
    let nw = text_width(&n) * 2 + 2;
    let lw = (nw + 20).min(WIDTH - tx - 6);
    sticker(f, tx, 4, lw, 38, 8, WHITE, WHITE);
    big_text(f, &n, tx + 11, 9, tx + lw - 6, NAVY);
    big_text(f, &n, tx + 10, 9, tx + lw - 6, NAVY);
    sparkle(f, tx + lw + 9, 12, 5, YELLOW);

    // 「がログインしたよ！」
    outlined(f, words, tx + 4, 46, WIDTH - 4, c, NAVY);

    // ワールドの札
    if kind != PopNotice::Offline {
        let p: String<96> = fit(place_of(who), 170);
        let mut w = text_width(&p) + 14 + 18;
        if let Some(u) = who.users {
            w += small_width(&users_short(u)) + 6 + 5;
        }
        sticker(f, tx, 66, w, 22, 6, CARD, if kind == PopNotice::Joined { YELLOW } else { WHITE });
        square(f, tx + 5, 70, 13, who.world_icon, who.place, CARD);
        let x = f.text(&p, tx + 23, 70, WIDTH, SOFT);
        if let Some(u) = who.users {
            users_pill(f, u, x + 5, 72);
        }
    }
}
