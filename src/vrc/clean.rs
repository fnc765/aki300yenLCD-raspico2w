//! `vrc_friends` の画面 (飾りなし、読みやすさ優先)。暗い地に白い名前、灰色の居場所、数字は右に揃える。
//! [`crate::vrc::design`] と [`crate::vrc::layouts`] の部品を使う純粋な関数 (ホストで見本の画像を作れる)。
//!
//! - [`CleanLayout::Grid6`] … 3×2 で 6 人。名前と移ってからの時間 / ワールドとインスタンスの人数の 2 行
//! - [`CleanLayout::Grid6Thumb`] … 同じ形で、各マスの地をそのワールドのサムネイルにする (採用した形)
//!
//! 自分と同じインスタンスは左端の水色の線で示す。通知は [`crate::vrc::layouts::draw_banner`] (見出しの帯) を使う。

use core::fmt::Write as _;

use heapless::String;

use crate::vrc::design::{
    BG, Card, IconRef, blend, sample, DIMTEXT, LIVE, Link, PANEL, RULE, SUB, TEXT, WAIT, avatar, dot, fit, status_color, text_width,
};
use crate::vrc::layouts::{
    Head, NEW, WITH_ME, since_long, since_short, small_text, small_width, users_label,
};
use crate::vrc::screen::{Frame, HEIGHT, WIDTH};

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

pub fn pages(layout: CleanLayout, cards: &[Card<'_>]) -> usize {
    match layout {
        CleanLayout::Grid6 | CleanLayout::Grid6Thumb => cards.len().div_ceil(GRID6_PER_PAGE).max(1),
    }
}

/// 画面全体
pub fn draw(f: &mut Frame<'_>, layout: CleanLayout, h: &Head<'_>, cards: &[Card<'_>], page: usize) {
    f.clear(BG);
    let n = pages(layout, cards);
    let page = page % n;
    head(f, h, page, n);
    if cards.is_empty() {
        empty(f);
        return;
    }
    match layout {
        CleanLayout::Grid6 => draw_grid6(f, cards, page, false),
        CleanLayout::Grid6Thumb => draw_grid6(f, cards, page, true),
    }
}
