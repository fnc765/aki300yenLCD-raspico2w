//! 次の画面の案 (飾りなし、読みやすさ優先)。暗い地に白い名前、灰色の居場所、数字は右に揃える。
//! [`crate::vrc::design`] と [`crate::vrc::layouts`] の部品を使う純粋な関数 (ホストで見本の画像を作れる)。
//!
//! - [`CleanLayout::Grid`] 1: 2×2 で 4 人。名前と時間 / ワールドと人数の 2 行
//! - [`CleanLayout::Table`] 2: 1 人 1 行で 4 人。名前・ワールド・人数・時間を列に揃える
//! - [`CleanLayout::Worlds`] 3: ワールドごとに 1 段 (2 段)。ワールド名と人数 / そこにいる人
//!
//! 自分と同じインスタンスは左端の水色の線で示す。通知は [`crate::vrc::layouts::draw_banner`] (見出しの帯) を使う。

use core::fmt::Write as _;

use heapless::String;

use crate::vrc::design::{
    BG, Card, IconRef, blend, sample, DIMTEXT, LIVE, Link, PANEL, RULE, SUB, TEXT, WAIT, avatar, dot, fit, status_color, text_width,
};
use crate::vrc::layouts::{
    GroupKind, Head, NEW, WITH_ME, groups, pill, since_long, since_short, small_text, small_width, users_label,
};
use crate::vrc::screen::{Frame, HEIGHT, WIDTH, rgb};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CleanLayout {
    Grid,
    Table,
    Worlds,
    /// 2 列 × 5 行で 10 人。名前・ワールド・人数と時間 (小さな数字を 2 段)
    Dense2Col,
    /// 1 人 1 行で 5 人。名前・ワールド・人数・時間・一言
    DenseTable,
    /// 3 × 2 で 6 人。名前と時間 / ワールドと人数
    Grid6,
    /// [`CleanLayout::Grid6`] の各マスの地を、その人がいるワールドのサムネイル (暗くしたもの) にする
    Grid6Thumb,
}

impl CleanLayout {
    pub const ALL: [CleanLayout; 7] = [
        CleanLayout::Grid,
        CleanLayout::Table,
        CleanLayout::Worlds,
        CleanLayout::Dense2Col,
        CleanLayout::DenseTable,
        CleanLayout::Grid6,
        CleanLayout::Grid6Thumb,
    ];
}

const STRIPE: u16 = rgb(3, 5, 9);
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
// 見出し: 左に自分の居場所、右にページとオンライン人数
// ============================================================

fn head(f: &mut Frame<'_>, h: &Head<'_>, page: usize, pages: usize) {
    f.fill(0, 0, WIDTH, HEAD_H, PANEL);
    f.fill(0, HEAD_H, WIDTH, 1, RULE);

    // 右端: 接続の点とオンライン人数
    let link = match h.link {
        Link::Live => LIVE,
        Link::Syncing => WAIT,
        Link::Offline => status_color(crate::vrc::api::UserStatus::Busy),
    };
    dot(f, WIDTH - 7, 8, 3, link);
    let mut s: String<24> = String::new();
    let _ = write!(s, "オンライン {}", h.online);
    let mut right = right_text(f, &s, WIDTH - 14, 1, SUB) - 10;
    if pages > 1 {
        s.clear();
        let _ = write!(s, "{}/{}", page % pages + 1, pages);
        right = right_text(f, &s, right, 1, DIMTEXT) - 10;
    }

    // 左: 自分の居場所
    let me = &h.me;
    if me.world.is_empty() {
        f.text("ゲームの外", 4, 1, right, DIMTEXT);
        return;
    }
    let mut tail: String<32> = String::new();
    if let Some(u) = me.users {
        let _ = tail.push_str(&users_label(u));
    }
    if let Some(m) = me.since_min {
        if !tail.is_empty() {
            let _ = tail.push_str("  ");
        }
        let _ = tail.push_str(&since_long(m));
    }
    with_me_bar(f, 0, 2, 12);
    let name: String<96> = fit(me.world, right - 6 - text_width(&tail) - 10);
    let x = f.text(&name, 6, 1, right, TEXT);
    if !tail.is_empty() {
        f.text(&tail, x + 10, 1, right, SUB);
    }
}

fn empty(f: &mut Frame<'_>) {
    let msg = "お気に入りの人は、いまだれもいないみたい";
    let w = text_width(msg);
    f.text(msg, (WIDTH - w) / 2, 48, WIDTH, SUB);
}

// ============================================================
// 1: 2×2
// ============================================================

pub const GRID_PER_PAGE: usize = 4;

fn draw_grid(f: &mut Frame<'_>, cards: &[Card<'_>], page: usize) {
    const CW: i32 = WIDTH / 2;
    const CH: i32 = 39;
    const D: i32 = 31;
    f.fill(CW, HEAD_H + 4, 1, HEIGHT - HEAD_H - 8, RULE);
    f.fill(4, HEAD_H + 1 + CH, WIDTH - 8, 1, RULE);
    for (i, c) in cards.iter().skip(page * GRID_PER_PAGE).take(GRID_PER_PAGE).enumerate() {
        let x = (i as i32 % 2) * CW;
        let y = HEAD_H + 1 + (i as i32 / 2) * (CH + 1);
        if c.with_me {
            with_me_bar(f, x + 1, y + 4, CH - 8);
        }
        avatar(f, x + 6, y + 4, D, c, status_color(c.status), 3, !c.in_game);
        let tx = x + 6 + D + 6;
        let right = x + CW - 6;
        // 1 行目: 名前 (NEW) と、移ってからの時間
        let mut name_right = right;
        if let Some(m) = c.since_min {
            name_right = right_text(f, &since_long(m), right, y + 3, DIMTEXT) - 8;
        }
        let mut nr = name_right;
        if c.fresh {
            nr -= 26;
        }
        let n: String<64> = fit(c.name, nr - tx);
        let nx = f.text(&n, tx, y + 3, nr, TEXT);
        if c.fresh {
            pill(f, "NEW", nx + 4, y + 5, NEW, BG);
        }
        // 2 行目: ワールドと人数
        let mut world_right = right;
        if let Some(u) = c.users {
            world_right = right_text(f, &users_label(u), right, y + 21, SUB) - 8;
        }
        let p: String<96> = fit(place_of(c), world_right - tx);
        f.text(&p, tx, y + 21, world_right, if c.with_me { WITH_ME } else { SUB });
    }
}

// ============================================================
// 2: 1 人 1 行の表
// ============================================================

pub const TABLE_PER_PAGE: usize = 4;

fn draw_table(f: &mut Frame<'_>, cards: &[Card<'_>], page: usize) {
    const ROW: i32 = 19;
    const NAME_X: i32 = 26;
    const WORLD_X: i32 = 140;
    const USERS_R: i32 = 326;
    const TIME_R: i32 = WIDTH - 4;
    for (i, c) in cards.iter().skip(page * TABLE_PER_PAGE).take(TABLE_PER_PAGE).enumerate() {
        let y = HEAD_H + 2 + i as i32 * ROW;
        if i % 2 == 1 {
            f.fill(0, y, WIDTH, ROW, STRIPE);
        }
        if c.with_me {
            with_me_bar(f, 0, y + 1, ROW - 2);
        }
        avatar(f, 5, y + 1, 17, c, status_color(c.status), 2, !c.in_game);
        let mut nr = WORLD_X - 8;
        if c.fresh {
            nr -= 26;
        }
        let n: String<64> = fit(c.name, nr - NAME_X);
        let nx = f.text(&n, NAME_X, y + 2, nr, TEXT);
        if c.fresh {
            pill(f, "NEW", nx + 4, y + 4, NEW, BG);
        }
        let p: String<96> = fit(place_of(c), USERS_R - 58 - WORLD_X);
        f.text(&p, WORLD_X, y + 2, USERS_R - 50, if c.with_me { WITH_ME } else { SUB });
        if let Some(u) = c.users {
            right_text(f, &users_label(u), USERS_R, y + 2, SUB);
        }
        if let Some(m) = c.since_min {
            right_text(f, &since_long(m), TIME_R, y + 2, DIMTEXT);
        }
    }
}

// ============================================================
// 3: ワールドごと
// ============================================================

pub const WORLD_ROWS: usize = 2;

fn world_pages(cards: &[Card<'_>], me: u32) -> usize {
    groups(cards, me).len().div_ceil(WORLD_ROWS).max(1)
}

fn draw_worlds(f: &mut Frame<'_>, cards: &[Card<'_>], me: u32, page: usize) {
    const H: i32 = 39;
    let gs = groups(cards, me);
    for (row, g) in gs.iter().skip(page * WORLD_ROWS).take(WORLD_ROWS).enumerate() {
        let y = HEAD_H + 1 + row as i32 * (H + 1);
        if row == 1 {
            f.fill(4, y - 1, WIDTH - 8, 1, RULE);
        }
        let lead = &cards[g.first];
        let mine = g.kind == GroupKind::Instance && me != 0 && lead.instance == me;
        if mine {
            with_me_bar(f, 0, y + 3, H - 6);
        }
        // 1 行目: ワールド名と人数
        let title = match g.kind {
            GroupKind::Instance => lead.place,
            GroupKind::Private => "プライベート",
            GroupKind::Web => "Web / スマホ",
        };
        let mut right = WIDTH - 6;
        if g.kind == GroupKind::Instance {
            if let Some(u) = lead.users {
                right = right_text(f, &users_label(u), right, y + 2, SUB) - 10;
            }
        }
        if mine {
            right = right_text(f, "自分もここ", right, y + 2, WITH_ME) - 10;
        }
        let t: String<96> = fit(title, right - 6);
        f.text(&t, 6, y + 2, right, TEXT);
        // 2 行目: そこにいる人 (入るだけ、あふれたら「ほか N人」)
        let mut x = 6;
        let limit = WIDTH - 6;
        for (k, &m) in g.members.iter().enumerate() {
            let c = &cards[m as usize];
            let w = 16 + 4 + text_width(c.name).min(84) + 12;
            let rest = g.members.len() - k;
            let more_w = if rest > 1 { 56 } else { 0 };
            if x + w > limit - more_w && k > 0 {
                let mut s: String<16> = String::new();
                let _ = write!(s, "ほか {}人", rest);
                f.text(&s, x, y + 21, limit, DIMTEXT);
                break;
            }
            avatar(f, x, y + 21, 16, c, status_color(c.status), 2, !c.in_game);
            let n: String<64> = fit(c.name, 84);
            let nx = f.text(&n, x + 20, y + 21, limit, if c.fresh { NEW } else { SUB });
            x = nx + 12;
        }
    }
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

/// 名前 (ログインしたばかりなら黄色)
fn name_text(f: &mut Frame<'_>, c: &Card<'_>, x: i32, y: i32, right: i32) {
    let n: String<64> = fit(c.name, right - x);
    f.text(&n, x, y, right, if c.fresh { NEW } else { TEXT });
}

fn world_text(f: &mut Frame<'_>, c: &Card<'_>, x: i32, y: i32, right: i32) {
    let p: String<96> = fit(place_of(c), right - x);
    f.text(&p, x, y, right, if c.with_me { WITH_ME } else { SUB });
}

// ============================================================
// 4: 2 列 × 5 行 (10 人)
// ============================================================

pub const DENSE2_PER_PAGE: usize = 10;

fn draw_dense2(f: &mut Frame<'_>, cards: &[Card<'_>], page: usize) {
    const ROW: i32 = 15;
    const ROWS: usize = 5;
    const CW: i32 = WIDTH / 2;
    for r in (1..ROWS).step_by(2) {
        f.fill(0, HEAD_H + 2 + r as i32 * ROW, WIDTH, ROW, STRIPE);
    }
    f.fill(CW, HEAD_H + 2, 1, ROW * ROWS as i32, RULE);
    for (i, c) in cards.iter().skip(page * DENSE2_PER_PAGE).take(DENSE2_PER_PAGE).enumerate() {
        let x = (i / ROWS) as i32 * CW + if i >= ROWS { 2 } else { 0 };
        let y = HEAD_H + 2 + (i % ROWS) as i32 * ROW;
        if c.with_me {
            with_me_bar(f, x, y + 1, ROW - 2);
        }
        avatar(f, x + 4, y + 1, 13, c, status_color(c.status), 2, !c.in_game);
        // 数字は右から 時間、人数 の順に固定の列で
        if let Some(m) = c.since_min {
            small_right(f, &since_short(m), x + CW - 5, y + 4, DIMTEXT);
        }
        if let Some(u) = c.users {
            small_right(f, &users_num(u), x + CW - 32, y + 4, SUB);
        }
        name_text(f, c, x + 21, y + 1, x + 81);
        world_text(f, c, x + 85, y + 1, x + CW - 64);
    }
}

// ============================================================
// 5: 1 人 1 行で 5 人 (一言つき)
// ============================================================

pub const DENSE_TABLE_PER_PAGE: usize = 5;

fn draw_dense_table(f: &mut Frame<'_>, cards: &[Card<'_>], page: usize) {
    const ROW: i32 = 15;
    const NAME_X: i32 = 21;
    const WORLD_X: i32 = 118;
    const USERS_R: i32 = 262;
    const TIME_R: i32 = 290;
    const NOTE_X: i32 = 298;
    for (i, c) in cards.iter().skip(page * DENSE_TABLE_PER_PAGE).take(DENSE_TABLE_PER_PAGE).enumerate() {
        let y = HEAD_H + 2 + i as i32 * ROW;
        if i % 2 == 1 {
            f.fill(0, y, WIDTH, ROW, STRIPE);
        }
        if c.with_me {
            with_me_bar(f, 0, y + 1, ROW - 2);
        }
        avatar(f, 4, y + 1, 13, c, status_color(c.status), 2, !c.in_game);
        name_text(f, c, NAME_X, y + 1, WORLD_X - 5);
        world_text(f, c, WORLD_X, y + 1, USERS_R - 34);
        if let Some(u) = c.users {
            small_right(f, &users_num(u), USERS_R, y + 4, SUB);
        }
        if let Some(m) = c.since_min {
            small_right(f, &since_short(m), TIME_R, y + 4, DIMTEXT);
        }
        let note: String<96> = fit(c.note, WIDTH - 4 - NOTE_X);
        f.text(&note, NOTE_X, y + 1, WIDTH - 3, DIMTEXT);
    }
    f.fill(NOTE_X - 4, HEAD_H + 3, 1, ROW * 5 - 2, RULE);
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

fn draw_grid6(f: &mut Frame<'_>, cards: &[Card<'_>], page: usize, thumbs: bool) {
    const CW: i32 = 133;
    const CH: i32 = 39;
    const D: i32 = 25;
    f.fill(CW, HEAD_H + 4, 1, HEIGHT - HEAD_H - 8, RULE);
    f.fill(CW * 2 + 1, HEAD_H + 4, 1, HEIGHT - HEAD_H - 8, RULE);
    f.fill(4, HEAD_H + 1 + CH, WIDTH - 8, 1, RULE);
    for (i, c) in cards.iter().skip(page * GRID6_PER_PAGE).take(GRID6_PER_PAGE).enumerate() {
        let x = (i as i32 % 3) * (CW + 1);
        let y = HEAD_H + 1 + (i as i32 / 3) * (CH + 1);
        let pictured = thumbs && c.world_icon.is_some();
        if let (true, Some(icon)) = (thumbs, c.world_icon.as_ref()) {
            thumb_backdrop(f, x, y, CW, CH, icon, 13);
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
            nr = if pictured { small_right_shadow(f, &t, right, y + 6, SUB) } else { small_right(f, &t, right, y + 6, DIMTEXT) } - 4;
        }
        let mut wr = right;
        if let Some(u) = c.users {
            let t = users_num(u);
            wr = if pictured { small_right_shadow(f, &t, right, y + 24, TEXT) } else { small_right(f, &t, right, y + 24, SUB) } - 4;
        }
        if pictured {
            let n: String<64> = fit(c.name, nr - tx);
            shadow_text(f, &n, tx, y + 3, nr, if c.fresh { NEW } else { TEXT });
            let p: String<96> = fit(place_of(c), wr - tx);
            shadow_text(f, &p, tx, y + 21, wr, if c.with_me { WITH_ME } else { TEXT });
        } else {
            name_text(f, c, tx, y + 3, nr);
            world_text(f, c, tx, y + 21, wr);
        }
    }
}

// ============================================================
// 全体
// ============================================================

pub fn pages(layout: CleanLayout, cards: &[Card<'_>], me: u32) -> usize {
    match layout {
        CleanLayout::Grid => cards.len().div_ceil(GRID_PER_PAGE).max(1),
        CleanLayout::Table => cards.len().div_ceil(TABLE_PER_PAGE).max(1),
        CleanLayout::Worlds => world_pages(cards, me),
        CleanLayout::Dense2Col => cards.len().div_ceil(DENSE2_PER_PAGE).max(1),
        CleanLayout::DenseTable => cards.len().div_ceil(DENSE_TABLE_PER_PAGE).max(1),
        CleanLayout::Grid6 | CleanLayout::Grid6Thumb => cards.len().div_ceil(GRID6_PER_PAGE).max(1),
    }
}

/// 画面全体
pub fn draw(f: &mut Frame<'_>, layout: CleanLayout, h: &Head<'_>, cards: &[Card<'_>], page: usize) {
    f.clear(BG);
    let n = pages(layout, cards, h.me.instance);
    let page = page % n;
    head(f, h, page, n);
    if cards.is_empty() {
        empty(f);
        return;
    }
    match layout {
        CleanLayout::Grid => draw_grid(f, cards, page),
        CleanLayout::Table => draw_table(f, cards, page),
        CleanLayout::Worlds => draw_worlds(f, cards, h.me.instance, page),
        CleanLayout::Dense2Col => draw_dense2(f, cards, page),
        CleanLayout::DenseTable => draw_dense_table(f, cards, page),
        CleanLayout::Grid6 => draw_grid6(f, cards, page, false),
        CleanLayout::Grid6Thumb => draw_grid6(f, cards, page, true),
    }
}
