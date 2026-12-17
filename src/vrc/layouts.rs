//! 次の画面の案 (今いるワールドと人数、ワールドに移ってからの時間、ログイン通知)。
//! [`crate::vrc::design`] の部品 (丸いアイコン、色、東雲の文字) を使う純粋な関数で、
//! ホストのテスト (tools/ticker-tests) で見本の画像を作れる。
//!
//! - [`Layout::TilesPlus`] A: 今のタイル (6 人) のまま。見出しに自分の居場所、2 行目は居場所と「人数・時間」を交互に出す
//! - [`Layout::Worlds`] B: ワールド (インスタンス) ごとに 1 行。左にワールド名と人数、右にそこにいる人と時間
//! - [`Layout::Trio`] C: 1 画面 3 人に減らし、1 人ずつ名前・居場所・人数・時間・一言を全部出す
//!
//! ログイン通知は 2 通り: [`draw_banner`] (見出しの帯に数秒) と [`draw_spotlight_notice`] (画面全体に数秒)。

use core::fmt::Write as _;

use heapless::{String, Vec};

use crate::vrc::design::{
    BG, Card, DIMTEXT, Link, LIVE, PANEL, RULE, SUB, TEXT, WAIT, avatar, blend, dot, fit, status_color, text_center,
    text_width,
};
use crate::vrc::screen::{Frame, HEIGHT, WIDTH, rgb};
use crate::font::noto::{self, Font};

/// 「NEW」の目印
pub const NEW: u16 = rgb(63, 52, 8);
/// 自分と同じインスタンスの色
pub const WITH_ME: u16 = rgb(30, 54, 63);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layout {
    TilesPlus,
    Worlds,
    Trio,
}

impl Layout {
    pub const ALL: [Layout; 3] = [Layout::TilesPlus, Layout::Worlds, Layout::Trio];
}

/// 自分の居場所 (見出しに出す)
#[derive(Clone, Copy, Default)]
pub struct MePlace<'a> {
    /// ワールド名 (空ならゲームの外)
    pub world: &'a str,
    pub users: Option<(u16, u16)>,
    pub since_min: Option<u16>,
    /// 自分のインスタンスの鍵 ([`Card::instance`] と比べる)
    pub instance: u32,
}

/// 画面の時計 (日本時間)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub month: u8,
    pub day: u8,
    /// 0 = 日曜
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
}

impl Clock {
    /// UNIX 時刻 (UTC の秒) を日本時間 (+9 時間) の時計にする
    pub fn from_unix_jst(unix: u64) -> Clock {
        let t = unix + 9 * 3600;
        let days = (t / 86400) as i64;
        let sec = (t % 86400) as u32;
        // 1970-01-01 からの日数を年月日へ (Howard Hinnant の civil_from_days)
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
        Clock {
            month,
            day,
            // 1970-01-01 は木曜
            weekday: ((days + 4).rem_euclid(7)) as u8,
            hour: (sec / 3600) as u8,
            minute: (sec / 60 % 60) as u8,
        }
    }

    /// 曜日の一文字
    pub fn weekday_ja(&self) -> &'static str {
        ["日", "月", "火", "水", "木", "金", "土"][self.weekday as usize % 7]
    }
}

pub struct Head<'a> {
    /// 今の日時。分からなければ None
    pub clock: Option<Clock>,
    /// VRChat から最後にデータを受け取った日時。まだなら None
    pub synced: Option<Clock>,
    /// 自分が前回 VRChat にログインしてからの分。分からなければ None
    pub last_login_min: Option<u32>,
    pub online: usize,
    pub favorites: usize,
    pub link: Link,
    pub me: MePlace<'a>,
}

// ============================================================
// 小さな数字 (5×7、送り 6 px)。バッジと人数用
// ============================================================

fn small_glyph(ch: char) -> Option<[u8; 7]> {
    Some(match ch {
        '0' => [0x0e, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0e],
        '1' => [0x04, 0x0c, 0x04, 0x04, 0x04, 0x04, 0x0e],
        '2' => [0x0e, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1f],
        '3' => [0x1f, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0e],
        '4' => [0x02, 0x06, 0x0a, 0x12, 0x1f, 0x02, 0x02],
        '5' => [0x1f, 0x10, 0x1e, 0x01, 0x01, 0x11, 0x0e],
        '6' => [0x06, 0x08, 0x10, 0x1e, 0x11, 0x11, 0x0e],
        '7' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0e, 0x11, 0x11, 0x0e, 0x11, 0x11, 0x0e],
        '9' => [0x0e, 0x11, 0x11, 0x0f, 0x01, 0x02, 0x0c],
        ':' => [0x00, 0x0c, 0x0c, 0x00, 0x0c, 0x0c, 0x00],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        '+' => [0x00, 0x04, 0x04, 0x1f, 0x04, 0x04, 0x00],
        'm' => [0x00, 0x00, 0x1a, 0x15, 0x15, 0x15, 0x15],
        'h' => [0x10, 0x10, 0x16, 0x19, 0x11, 0x11, 0x11],
        'M' => [0x11, 0x1b, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'E' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x1f],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0a],
        '?' => [0x0e, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0c],
        'O' => [0x0e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        'I' => [0x0e, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0e],
        // 人の形 (人数の印)
        '@' => [0x0e, 0x0e, 0x04, 0x1f, 0x04, 0x0a, 0x11],
        ' ' => [0; 7],
        _ => return None,
    })
}

/// 小さな文字の幅
pub fn small_width(s: &str) -> i32 {
    s.chars().map(small_advance).sum()
}

/// 小さな字の送り幅。人の形 (`@`) だけは手で描いた 5 px の絵
fn small_advance(ch: char) -> i32 {
    if ch == '@' { 6 } else { noto::SMALL.advance(ch) }
}

/// 小さな文字を描く。戻り値は描いた後の x
/// 小さな字 (Noto Sans CJK JP 11 px、数字の高さ 8 px) を描く。`y` は数字の上端。戻り値は描いた後の x
pub fn small_text(f: &mut Frame<'_>, s: &str, x: i32, y: i32, c: u16) -> i32 {
    let mut cx = x;
    for ch in s.chars() {
        if ch == '@' {
            if let Some(rows) = small_glyph(ch) {
                for (r, bits) in rows.iter().enumerate() {
                    for col in 0..5 {
                        if bits & (0x10 >> col) != 0 {
                            f.put(cx + col, y + 1 + r as i32, c);
                        }
                    }
                }
            }
        } else if let Some(g) = noto::SMALL.glyph(ch) {
            Font::draw_glyph(&g, cx, y, i32::MAX, &mut |px, py, a| f.mix(px, py, c, a));
        }
        cx += small_advance(ch);
    }
    cx
}

/// 角の丸い小さな札 (高さ 11)。戻り値は幅
pub fn pill(f: &mut Frame<'_>, s: &str, x: i32, y: i32, bg: u16, fg: u16) -> i32 {
    let w = small_width(s) + 6;
    f.fill(x + 1, y, w - 2, 11, bg);
    f.fill(x, y + 1, w, 9, bg);
    small_text(f, s, x + 3, y + 2, fg);
    w
}

/// 大きな字の行の高さ (px)。`big_text` の `y` は行の上端
pub const BIG_LINE: i32 = 26;

/// 大きな字の [`noto::BODY`] からの拡大率 (14 px → 24 px)
const BIG_NUM: i32 = 12;
const BIG_DEN: i32 = 7;

/// 名前を大きく描く (Noto Sans CJK JP Bold 24 px)。大きな表に無い字 (漢字など) は、[`noto::BODY`] の字を
/// 線形補間で拡大して描く。`y` は行の上端 (高さ [`BIG_LINE`])。戻り値は描いた後の x
pub(crate) fn big_text(f: &mut Frame<'_>, s: &str, x: i32, y: i32, right: i32, c: u16) -> i32 {
    let mut cursor = x;
    for ch in s.chars() {
        if cursor >= right {
            break;
        }
        if let Some(g) = noto::BIG.glyph(ch) {
            Font::draw_glyph(&g, cursor, y, right, &mut |px, py, a| f.mix(px, py, c, a));
            cursor += i32::from(g.advance);
        } else {
            cursor += scaled_body_glyph(f, ch, cursor, y, right, c);
        }
    }
    cursor
}

/// [`noto::BODY`] の字を `BIG_NUM / BIG_DEN` 倍に (線形補間で) 拡大して描き、送り幅を返す。
/// ベースラインは大きな字に揃える
fn scaled_body_glyph(f: &mut Frame<'_>, ch: char, x: i32, y: i32, right: i32, c: u16) -> i32 {
    let body = &noto::BODY;
    let Some(g) = body.glyph(ch).or_else(|| body.glyph('\u{25a1}')) else {
        return 0;
    };
    let scale = |v: i32| (v * BIG_NUM * 2 + BIG_DEN) / (BIG_DEN * 2);
    let (w, h) = (i32::from(g.width), i32::from(g.height));
    // ベースラインからの上端の位置を拡大し、大きな字のベースラインに合わせる
    let top = noto::BIG.baseline() - scale(body.baseline() - i32::from(g.top));
    let left = x + scale(i32::from(g.x_offset));
    let (tw, th) = (scale(w), scale(h));
    let at = |cx: i32, cy: i32| -> i32 {
        if cx < 0 || cy < 0 || cx >= w || cy >= h {
            0
        } else {
            i32::from(g.alpha_at(cx as usize, cy as usize))
        }
    };
    for ty in 0..th {
        // 元の字の座標 (1/256 px)。画素の中心どうしを合わせる
        let sy = ((2 * ty + 1) * BIG_DEN * 128) / BIG_NUM - 128;
        let (y0, wy) = (sy.div_euclid(256), sy.rem_euclid(256));
        for tx in 0..tw {
            let px = left + tx;
            if px >= right {
                break;
            }
            let sx = ((2 * tx + 1) * BIG_DEN * 128) / BIG_NUM - 128;
            let (x0, wx) = (sx.div_euclid(256), sx.rem_euclid(256));
            let top_row = at(x0, y0) * (256 - wx) + at(x0 + 1, y0) * wx;
            let bottom_row = at(x0, y0 + 1) * (256 - wx) + at(x0 + 1, y0 + 1) * wx;
            // Regular を拡大すると Bold の中で細く薄く見えるので、濃さを 1.7 倍にして太らせる
            let a = ((top_row * (256 - wy) + bottom_row * wy) >> 16) * 17 / 10;
            if a > 0 {
                f.mix(px, y + top + ty, c, a.min(255) as u8);
            }
        }
    }
    scale(i32::from(g.advance))
}

// ============================================================
// 文字列にする
// ============================================================

/// 「12分」「1時間5分」(東雲で出す長い形)
pub fn since_long(min: u16) -> String<16> {
    let mut s = String::new();
    if min < 60 {
        let _ = write!(s, "{min}分");
    } else if min % 60 == 0 || min >= 600 {
        let _ = write!(s, "{}時間", min / 60);
    } else {
        let _ = write!(s, "{}時間{}分", min / 60, min % 60);
    }
    s
}

/// 「12m」「1h05」(小さな数字で出す短い形)
pub fn since_short(min: u16) -> String<8> {
    let mut s = String::new();
    if min < 60 {
        let _ = write!(s, "{min}m");
    } else if min < 600 {
        let _ = write!(s, "{}h{:02}", min / 60, min % 60);
    } else {
        let _ = write!(s, "{}h", min / 60);
    }
    s
}

/// 「8/32人」(定員が分からなければ「8人」)
pub fn users_label(users: (u16, u16)) -> String<16> {
    let mut s = String::new();
    if users.1 > 0 {
        let _ = write!(s, "{}/{}人", users.0, users.1);
    } else {
        let _ = write!(s, "{}人", users.0);
    }
    s
}

pub(crate) fn users_short(users: (u16, u16)) -> String<12> {
    let mut s = String::new();
    if users.1 > 0 {
        let _ = write!(s, "@{}/{}", users.0, users.1);
    } else {
        let _ = write!(s, "@{}", users.0);
    }
    s
}

/// 「人12/32 42m」(小さな字。どちらかしか無ければそれだけ、両方無ければ空)
fn users_and_since_short(c: &Card<'_>) -> String<24> {
    let mut s: String<24> = String::new();
    if let Some(u) = c.users {
        let _ = s.push_str(&users_short(u));
    }
    if let Some(m) = c.since_min {
        if !s.is_empty() {
            let _ = s.push(' ');
        }
        let _ = s.push_str(&since_short(m));
    }
    s
}

fn place_of<'a>(c: &Card<'a>) -> &'a str {
    if !c.in_game {
        "Web / スマホ"
    } else {
        c.place
    }
}

// ============================================================
// 見出し: 左に自分の居場所、右に人数と接続
// ============================================================

fn head(f: &mut Frame<'_>, h: &Head<'_>, page: usize, pages: usize) {
    f.fill(0, 0, WIDTH, 16, PANEL);
    f.fill(0, 16, WIDTH, 1, RULE);

    // 右端: 接続の状態
    let (label, c) = match h.link {
        Link::Live => ("LIVE", LIVE),
        Link::Syncing => ("同期中", WAIT),
        Link::Offline => ("圏外", status_color(crate::vrc::api::UserStatus::Busy)),
    };
    let lx = WIDTH - 4 - text_width(label);
    f.text(label, lx, 1, WIDTH, c);
    dot(f, lx - 7, 8, 3, c);
    // その左: オンライン人数
    let mut s: String<16> = String::new();
    let _ = write!(s, "{}/{}", h.online, h.favorites);
    let sx = lx - 16 - text_width(&s);
    f.text(&s, sx, 1, lx, SUB);
    let mut right = sx - 8;
    if pages > 1 {
        let n = pages.min(6) as i32;
        let start = right - n * 7;
        for i in 0..n {
            let col = if i as usize == page % pages { TEXT } else { DIMTEXT };
            dot(f, start + i * 7 + 3, 8, 2, col);
        }
        right = start - 6;
    }

    // 左: 自分の居場所
    let me = &h.me;
    if me.world.is_empty() {
        f.text("ゲームの外", 4, 1, right, DIMTEXT);
        return;
    }
    // 人数と時間を先に測って、ワールド名に残りの幅をあげる
    let mut tail: String<32> = String::new();
    if let Some(u) = me.users {
        let _ = tail.push_str(&users_label(u));
    }
    if let Some(m) = me.since_min {
        if !tail.is_empty() {
            let _ = tail.push(' ');
        }
        let _ = tail.push_str(&since_long(m));
    }
    let tw = text_width(&tail);
    dot(f, 7, 8, 3, WITH_ME);
    let name: String<96> = fit(me.world, right - 14 - tw - 8);
    let x = f.text(&name, 14, 1, right, TEXT);
    if !tail.is_empty() {
        f.text(&tail, x + 8, 1, right, SUB);
    }
}

fn empty(f: &mut Frame<'_>) {
    let msg = "お気に入りの人は、いまだれもいないみたい";
    let w = text_width(msg);
    f.text(msg, (WIDTH - w) / 2, 48, WIDTH, SUB);
}

/// アイコンの左上の「NEW」
fn new_mark(f: &mut Frame<'_>, x: i32, y: i32) {
    pill(f, "NEW", x, y, NEW, BG);
}

// ============================================================
// A: タイル + 見出しに自分の居場所 + 2 行目を交互に
// ============================================================

/// A の 1 ページの人数
pub const TILES_PER_PAGE: usize = 6;

/// `phase` が偶数なら 2 行目は居場所、奇数なら「人数・時間」(無ければ居場所のまま)
fn draw_tiles_plus(f: &mut Frame<'_>, cards: &[Card<'_>], page: usize, phase: usize) {
    const CELL: i32 = WIDTH / TILES_PER_PAGE as i32; // 66
    const D: i32 = 44;
    for (i, c) in cards.iter().skip(page * TILES_PER_PAGE).take(TILES_PER_PAGE).enumerate() {
        let cx = (i as i32) * CELL + CELL / 2 + 2;
        let ring = status_color(c.status);
        avatar(f, cx - D / 2, 20, D, c, ring, 3, !c.in_game);
        if c.fresh {
            new_mark(f, cx - D / 2 - 6, 19);
        }
        text_center(f, c.name, cx, 66, CELL - 4, TEXT);
        let extra = users_and_since_short(c);
        if phase % 2 == 1 && !extra.is_empty() {
            let w = small_width(&extra);
            small_text(f, &extra, cx - w / 2, 84, SUB);
        } else if c.with_me {
            text_center(f, "いっしょ", cx, 81, CELL - 4, WITH_ME);
        } else {
            text_center(f, place_of(c), cx, 81, CELL - 4, DIMTEXT);
        }
    }
}

// ============================================================
// B: ワールドごとに 1 行
// ============================================================

/// B の 1 画面の行数
pub const WORLD_ROWS: usize = 3;
const ROW_H: i32 = 26;
const LEFT_W: i32 = 140;
const SLOT_W: i32 = 86;
const SLOTS: usize = 3;

/// 1 行 (同じインスタンスの人たち)
pub(crate) struct Group {
    /// 先頭の人の番号 (ワールド名などはこの人から取る)
    pub(crate) first: usize,
    pub(crate) members: Vec<u8, 48>,
    pub(crate) kind: GroupKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum GroupKind {
    Instance,
    Private,
    Web,
}

pub(crate) fn groups(cards: &[Card<'_>], me: u32) -> Vec<Group, 48> {
    let mut out: Vec<Group, 48> = Vec::new();
    for (i, c) in cards.iter().enumerate() {
        let kind = if !c.in_game {
            GroupKind::Web
        } else if c.instance == 0 {
            GroupKind::Private
        } else {
            GroupKind::Instance
        };
        let found = out.iter_mut().find(|g| {
            g.kind == kind && (kind != GroupKind::Instance || cards[g.first].instance == c.instance)
        });
        match found {
            Some(g) => {
                let _ = g.members.push(i as u8);
            }
            None => {
                let mut members = Vec::new();
                let _ = members.push(i as u8);
                let _ = out.push(Group { first: i, members, kind });
            }
        }
    }
    // 自分のインスタンス → 人の多いインスタンス → プライベート → Web
    out.sort_unstable_by_key(|g| {
        let rank = match g.kind {
            GroupKind::Instance if me != 0 && cards[g.first].instance == me => 0,
            GroupKind::Instance => 1,
            GroupKind::Private => 2,
            GroupKind::Web => 3,
        };
        (rank, usize::MAX - g.members.len(), g.first)
    });
    out
}

/// B のページ数
pub fn world_pages(cards: &[Card<'_>], me: u32) -> usize {
    groups(cards, me).len().div_ceil(WORLD_ROWS).max(1)
}

fn draw_worlds(f: &mut Frame<'_>, cards: &[Card<'_>], me: u32, page: usize) {
    let gs = groups(cards, me);
    for (row, g) in gs.iter().skip(page * WORLD_ROWS).take(WORLD_ROWS).enumerate() {
        let y = 18 + row as i32 * ROW_H;
        let lead = &cards[g.first];
        let mine = g.kind == GroupKind::Instance && me != 0 && lead.instance == me;
        if mine {
            f.fill(0, y, WIDTH, ROW_H - 1, rgb(4, 10, 18));
            f.fill(0, y, 3, ROW_H - 1, WITH_ME);
        } else if row % 2 == 1 {
            f.fill(0, y, WIDTH, ROW_H - 1, rgb(3, 5, 9));
        }
        // 左: ワールド名と人数
        let title = match g.kind {
            GroupKind::Instance => lead.place,
            GroupKind::Private => "プライベート",
            GroupKind::Web => "Web / スマホ",
        };
        let t: String<96> = fit(title, LEFT_W - 10);
        f.text(&t, 7, y + 1, LEFT_W, if mine { WITH_ME } else { TEXT });
        let mut x = 7;
        if mine {
            x += pill(f, "ME", x, y + 15, WITH_ME, BG) + 4;
        }
        if g.kind == GroupKind::Instance {
            if let Some(u) = lead.users {
                small_text(f, &users_short(u), x, y + 17, SUB);
            }
        }
        f.fill(LEFT_W, y + 3, 1, ROW_H - 7, RULE);
        // 右: 人 (アイコン + 名前 + 時間)
        for (k, &m) in g.members.iter().take(SLOTS).enumerate() {
            let c = &cards[m as usize];
            let sx = LEFT_W + 6 + k as i32 * SLOT_W;
            avatar(f, sx, y + 1, 22, c, status_color(c.status), 2, !c.in_game);
            let right = sx + SLOT_W - 4;
            let n: String<64> = fit(c.name, right - sx - 26);
            f.text(&n, sx + 26, y, right, TEXT);
            let mut nx = sx + 26;
            if c.fresh {
                nx += pill(f, "NEW", nx, y + 14, NEW, BG) + 3;
            }
            if let Some(min) = c.since_min {
                small_text(f, &since_short(min), nx, y + 16, DIMTEXT);
            }
        }
        if g.members.len() > SLOTS {
            let mut s: String<8> = String::new();
            let _ = write!(s, "+{}", g.members.len() - SLOTS);
            small_text(f, &s, WIDTH - 4 - small_width(&s), y + 16, SUB);
        }
    }
}

// ============================================================
// C: 3 人ずつ、全部出す
// ============================================================

/// C の 1 ページの人数
pub const TRIO_PER_PAGE: usize = 3;

fn draw_trio(f: &mut Frame<'_>, cards: &[Card<'_>], page: usize) {
    const CELL: i32 = WIDTH / TRIO_PER_PAGE as i32; // 133
    const D: i32 = 52;
    for (i, c) in cards.iter().skip(page * TRIO_PER_PAGE).take(TRIO_PER_PAGE).enumerate() {
        let x = i as i32 * CELL;
        if i > 0 {
            f.fill(x, 22, 1, 68, RULE);
        }
        let ring = status_color(c.status);
        avatar(f, x + 5, 25, D, c, ring, 3, !c.in_game);
        if c.fresh {
            new_mark(f, x + 2, 20);
        }
        let tx = x + 5 + D + 5;
        let right = x + CELL - 3;
        let w = right - tx;
        let n: String<64> = fit(c.name, w);
        f.text(&n, tx, 20, right, TEXT);
        let (p, pc) = if c.with_me { ("いっしょ", WITH_ME) } else { (place_of(c), SUB) };
        let p: String<96> = fit(p, w);
        f.text(&p, tx, 37, right, pc);
        let mut y = 56;
        if let Some(u) = c.users {
            small_text(f, &users_short(u), tx, y, DIMTEXT);
            y += 10;
        }
        if let Some(m) = c.since_min {
            let mut s: String<16> = String::new();
            let _ = write!(s, "{}", since_short(m));
            small_text(f, &s, tx, y, DIMTEXT);
        }
        if !c.note.is_empty() {
            let note: String<96> = fit(c.note, CELL - 8);
            f.text(&note, x + 5, 80, right, DIMTEXT);
        }
    }
}

// ============================================================
// 全体
// ============================================================

/// 案ごとのページ数
pub fn pages(layout: Layout, cards: &[Card<'_>], me: u32) -> usize {
    match layout {
        Layout::TilesPlus => cards.len().div_ceil(TILES_PER_PAGE).max(1),
        Layout::Worlds => world_pages(cards, me),
        Layout::Trio => cards.len().div_ceil(TRIO_PER_PAGE).max(1),
    }
}

/// 画面全体。`phase` は A の 2 行目の切り替え (数秒ごとに 1 進める)
pub fn draw(f: &mut Frame<'_>, layout: Layout, h: &Head<'_>, cards: &[Card<'_>], page: usize, phase: usize) {
    f.clear(BG);
    let n = pages(layout, cards, h.me.instance);
    let page = page % n;
    head(f, h, page, n);
    if cards.is_empty() {
        empty(f);
        return;
    }
    match layout {
        Layout::TilesPlus => draw_tiles_plus(f, cards, page, phase),
        Layout::Worlds => draw_worlds(f, cards, h.me.instance, page),
        Layout::Trio => draw_trio(f, cards, page),
    }
}

// ============================================================
// ログイン通知
// ============================================================

/// 何の通知か
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NoticeKind {
    /// ゲームに入った
    Online,
    /// Web / スマホでオンラインになった
    Active,
    /// オフラインになった
    Offline,
}

fn notice_words(kind: NoticeKind) -> (&'static str, u16) {
    match kind {
        NoticeKind::Online => ("がログインしたよ", NEW),
        NoticeKind::Active => ("がWebでオンライン", SUB),
        NoticeKind::Offline => ("がオフラインになった", DIMTEXT),
    }
}

/// 案 1: 見出しの帯を数秒だけ通知に替える (下の画面はそのまま)
pub fn draw_banner(f: &mut Frame<'_>, who: &Card<'_>, kind: NoticeKind) {
    let (words, c) = notice_words(kind);
    let bg = rgb(10, 12, 4);
    f.fill(0, 0, WIDTH, 17, bg);
    f.fill(0, 16, WIDTH, 1, c);
    avatar(f, 3, 1, 14, who, status_color(who.status), 1, !who.in_game);
    let n: String<64> = fit(who.name, 150);
    let x = f.text(&n, 22, 1, WIDTH, TEXT);
    let x = f.text(words, x + 2, 1, WIDTH, c);
    if kind == NoticeKind::Online {
        let p: String<96> = fit(place_of(who), WIDTH - x - 16);
        let pw = text_width(&p);
        f.text(&p, WIDTH - 4 - pw, 1, WIDTH, SUB);
    }
}

/// 案 2: 画面全体を数秒だけその人にする
pub fn draw_spotlight_notice(f: &mut Frame<'_>, who: &Card<'_>, kind: NoticeKind) {
    let (words, c) = notice_words(kind);
    f.clear(BG);
    // 左の帯と、アイコンの後ろを通知の色で少し染める
    f.fill(4, 0, 108, HEIGHT, blend(BG, c, 3));
    f.fill(0, 0, 4, HEIGHT, c);
    avatar(f, 16, 8, 80, who, status_color(who.status), 4, !who.in_game);
    let tx = 112;
    f.text(words.trim_start_matches('が'), tx, 8, WIDTH, c);
    let n: String<64> = fit(who.name, (WIDTH - tx - 6) / 2);
    big_text(f, &n, tx, 28, WIDTH - 4, TEXT);
    let p: String<96> = fit(place_of(who), WIDTH - tx - 6);
    f.text(&p, tx, 66, WIDTH - 4, SUB);
    if let Some(u) = who.users {
        let s = users_label(u);
        let w = text_width(&s);
        f.text(&s, WIDTH - 6 - w, 66, WIDTH, DIMTEXT);
    }
    if !who.note.is_empty() {
        let note: String<96> = fit(who.note, WIDTH - tx - 6);
        f.text(&note, tx, 81, WIDTH - 4, DIMTEXT);
    }
}
