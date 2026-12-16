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
    Head, NEW, NoticeKind, WITH_ME, big_text, since_long, since_short, small_text, small_width, users_label,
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

// ============================================================
// ログインの知らせ: 真ん中に大きな札が跳ねて出る
// ============================================================

/// 正方形の絵の真ん中の帯を `w`×`h` に (線形補間で滑らかに) 引き伸ばして、暗くして敷く。
/// 大きな札は 40 px の絵を 8 倍に伸ばすので、[`thumb_backdrop`] だとマス目が目立つ
fn smooth_backdrop(f: &mut Frame<'_>, x: i32, y: i32, w: i32, h: i32, icon: &IconRef<'_>, alpha: u32) {
    let size = i32::from(icon.size);
    if size < 2 || icon.px.len() < (size * size) as usize {
        f.fill(x, y, w, h, PANEL);
        return;
    }
    // 元の絵の座標 (1/256 画素単位)。横は全部、縦は枠の縦横比に合わせて真ん中
    let span_x = (size - 1) * 256;
    let band = (span_x * h / w).min(span_x);
    let top = (span_x - band) / 2;
    let px = |sx: i32, sy: i32| icon.px[(sy * size + sx) as usize];
    let ch = |c: u16| ((c >> 11) as i32, ((c >> 5) & 0x3f) as i32, (c & 0x1f) as i32);
    for py in 0..h {
        let fy = y + py;
        if !(0..HEIGHT).contains(&fy) {
            continue;
        }
        let v = top + py * band / (h - 1).max(1);
        let (y0, wy) = (v >> 8, v & 0xff);
        let y1 = (y0 + 1).min(size - 1);
        for qx in 0..w {
            let u = qx * span_x / (w - 1).max(1);
            let (x0, wx) = (u >> 8, u & 0xff);
            let x1 = (x0 + 1).min(size - 1);
            let (a, b, c, d) = (ch(px(x0, y0)), ch(px(x1, y0)), ch(px(x0, y1)), ch(px(x1, y1)));
            let mix = |a: i32, b: i32, c: i32, d: i32| {
                let top = a * (256 - wx) + b * wx;
                let bottom = c * (256 - wx) + d * wx;
                (top * (256 - wy) + bottom * wy) >> 16
            };
            let col = ((mix(a.0, b.0, c.0, d.0) << 11) | (mix(a.1, b.1, c.1, d.1) << 5) | mix(a.2, b.2, c.2, d.2)) as u16;
            f.put(x + qx, fy, blend(BG, col, alpha));
        }
    }
}

/// 札を出しておく時間 (ms)。この間、経過時間を変えながら [`draw_login_popup`] を描き続ける
pub const POPUP_MS: u32 = 6000;
/// 出てくるまで / 引っ込むまで (ms)
const POP_IN: u32 = 360;
const POP_OUT: u32 = 320;
/// アイコンのまわりの波紋の間隔 (ms)
const RIPPLE_EVERY: u32 = 1500;
const RIPPLE_MS: u32 = 900;

const PW: i32 = 320;
const PH: i32 = 74;
const PX: i32 = (WIDTH - PW) / 2;
const PY: i32 = (HEIGHT - PH) / 2;
const PD: i32 = 58;

fn popup_words(kind: NoticeKind) -> (&'static str, u16) {
    match kind {
        NoticeKind::Online => ("ログインしたよ", NEW),
        NoticeKind::Active => ("Web でオンライン", LIVE),
        NoticeKind::Offline => ("オフラインになった", DIMTEXT),
    }
}

/// 0..=1024 → 少し行き過ぎて戻る (easeOutBack)。1024 を超えることがある
fn ease_out_back(t: i32) -> i32 {
    let u = t.clamp(0, 1024) - 1024;
    let u2 = u * u / 1024;
    let u3 = u2 * u / 1024;
    1024 + u3 * 2766 / 1024 + u2 * 1742 / 1024
}

/// 0..=1024 → だんだん速く (easeInQuad)
fn ease_in(t: i32) -> i32 {
    let t = t.clamp(0, 1024);
    t * t / 1024
}

/// 枠線 (1 px) を `alpha` だけ重ねる
fn outline(f: &mut Frame<'_>, x: i32, y: i32, w: i32, h: i32, c: u16, alpha: u32) {
    let mut put = |px: i32, py: i32| {
        if (0..WIDTH).contains(&px) && (0..HEIGHT).contains(&py) {
            let i = (py * WIDTH + px) as usize;
            f.0[i] = blend(f.0[i], c, alpha);
        }
    };
    for px in x..x + w {
        put(px, y);
        put(px, y + h - 1);
    }
    for py in y + 1..y + h - 1 {
        put(x, py);
        put(x + w - 1, py);
    }
}

/// 中心 (cx2/2, cy2/2)、半径 r の輪 (幅 2 px) を `alpha` だけ重ねる
fn ring(f: &mut Frame<'_>, cx2: i32, cy2: i32, r: i32, c: u16, alpha: u32) {
    let (cx, cy) = (cx2 / 2, cy2 / 2);
    for py in cy - r - 2..=cy + r + 2 {
        for px in cx - r - 2..=cx + r + 2 {
            if !(0..WIDTH).contains(&px) || !(0..HEIGHT).contains(&py) {
                continue;
            }
            let dx = 2 * px + 1 - cx2;
            let dy = 2 * py + 1 - cy2;
            let d2 = dx * dx + dy * dy;
            let (lo, hi) = ((2 * r - 2) * (2 * r - 2), (2 * r + 2) * (2 * r + 2));
            if d2 >= lo && d2 <= hi {
                let i = (py * WIDTH + px) as usize;
                f.0[i] = blend(f.0[i], c, alpha);
            }
        }
    }
}

/// ログインの知らせ。下の画面を描いた後に重ねる。`ms` は出し始めてからの時間 (0..[`POPUP_MS`])。
/// 下の画面を暗くし、その人の札が下から跳ねて真ん中に出る。光の帯が札をなで、アイコンから波紋が広がる。
/// 最後は下へ引っ込む
pub fn draw_login_popup(f: &mut Frame<'_>, who: &Card<'_>, kind: NoticeKind, ms: u32) {
    if ms >= POPUP_MS {
        return;
    }
    let (words, accent) = popup_words(kind);
    let t_in = (ms * 1024 / POP_IN).min(1024) as i32;
    let t_out = if ms + POP_OUT > POPUP_MS { ((ms + POP_OUT - POPUP_MS) * 1024 / POP_OUT).min(1024) as i32 } else { 0 };

    // 1) 下の画面を暗くする
    let shown = t_in * (1024 - t_out) / 1024;
    let dim = (20 * shown / 1024) as u32;
    if dim > 0 {
        for p in f.0.iter_mut() {
            *p = blend(*p, BG, dim);
        }
    }

    // 2) 札の位置: 下から跳ねて上がり、最後は下へ落ちる
    let travel = HEIGHT - PY + 4;
    let y = PY + travel * (1024 - ease_out_back(t_in)) / 1024 + travel * ease_in(t_out) / 1024;

    // 3) 出た直後に、札の外形が 2 回広がって消える
    if t_out == 0 {
        for start in [POP_IN - 60, POP_IN + 260] {
            if (start..start + 700).contains(&ms) {
                let t = ((ms - start) * 1024 / 700) as i32;
                let grow = 2 + 12 * t / 1024;
                let a = (22 * (1024 - t) / 1024) as u32;
                outline(f, PX - grow, y - grow, PW + 2 * grow, PH + 2 * grow, accent, a);
                outline(f, PX - grow - 1, y - grow - 1, PW + 2 * grow + 2, PH + 2 * grow + 2, accent, a / 2);
            }
        }
    }

    // 4) 札: 地はそのワールドの絵 (無ければ見出しの色)、縁は知らせの色
    match who.world_icon.as_ref() {
        Some(icon) => smooth_backdrop(f, PX, y, PW, PH, icon, 11),
        None => f.fill(PX, y, PW, PH, PANEL),
    }
    f.fill(PX, y, PW, 2, accent);
    f.fill(PX, y + PH - 2, PW, 2, accent);
    f.fill(PX, y, 2, PH, accent);
    f.fill(PX + PW - 2, y, 2, PH, accent);

    // 5) アイコンと、そこから広がる波紋 (出てから RIPPLE_EVERY ごと)
    let ax = PX + 9;
    let ay = y + (PH - PD) / 2;
    if ms >= POP_IN && t_out == 0 {
        let phase = (ms - POP_IN) % RIPPLE_EVERY;
        if phase < RIPPLE_MS {
            let t = (phase * 1024 / RIPPLE_MS) as i32;
            let r = PD / 2 + 2 + 10 * t / 1024;
            let a = (26 * (1024 - t) / 1024) as u32;
            ring(f, 2 * ax + PD, 2 * ay + PD, r, accent, a);
        }
    }
    avatar(f, ax, ay, PD, who, status_color(who.status), 3, !who.in_game);

    // 6) 文字: 知らせ、名前 (2 倍)、居場所と人数
    let tx = ax + PD + 10;
    let right = PX + PW - 8;
    shadow_text(f, words, tx, y + 5, right, accent);
    let n: String<64> = fit(who.name, (right - tx) / 2);
    big_text(f, &n, tx + 1, y + 22, right + 1, BG);
    big_text(f, &n, tx, y + 21, right, TEXT);
    let mut pr = right;
    if let Some(u) = who.users {
        let s = users_label(u);
        pr = right - text_width(&s);
        shadow_text(f, &s, pr, y + PH - 19, right, SUB);
        pr -= 8;
    }
    let p: String<96> = fit(place_of(who), pr - tx);
    shadow_text(f, &p, tx, y + PH - 19, pr, if who.with_me { WITH_ME } else { SUB });

    // 7) 出た直後に光の帯が左から右へなでる
    let sweep_start = POP_IN - 40;
    if (sweep_start..sweep_start + 520).contains(&ms) {
        let t = ((ms - sweep_start) * 1024 / 520) as i32;
        let sx = PX - 40 + (PW + 80) * t / 1024;
        let white = rgb(31, 63, 31);
        for py in y.max(0)..(y + PH).min(HEIGHT) {
            for px in PX..PX + PW {
                let d = (px - sx + (py - y) / 2).abs();
                if d < 12 {
                    let i = (py * WIDTH + px) as usize;
                    f.0[i] = blend(f.0[i], white, (12 - d) as u32);
                }
            }
        }
    }
}
