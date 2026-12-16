//! VRChat の pipeline (WebSocket で届くお知らせ) の解釈 (純粋、ホストでテストする)
//!
//! 1 つのメッセージは `{"type":"friend-online","content":"{\"userId\":…}"}`。`content` は JSON を文字列に
//! したもの (二重にエンコードされている)。[`split`] で外側を読み、`content` をその場で元の JSON に戻す。
//! フレンドの出入りは次の種類 (VRCX の `websocket.js`、vrchatapi の pipeline の説明):
//!
//! | type | content |
//! |---|---|
//! | `friend-online` | `userId`, `platform`, `location`, `user{…}` (ゲームに入った) |
//! | `friend-active` | `userId`, `platform: "web"`, `user{…}` (Web / スマホでオンライン) |
//! | `friend-offline` | `userId`, `platform` |
//! | `friend-location` | `userId`, `location`, `world{…}`, `user{…}` |
//! | `friend-update` | `userId`, `user{…}` (状態や一言、アイコンが変わった) |
//! | `user-location` | `userId`, `location`, `world{…}` (自分の居場所。VRCX の説明より、まだ実機で確かめていない) |
//!
//! お気に入りの増減は流れてこないので、一覧は時々 REST で読み直す。

use crate::vrc::api::{IconUrl, Location, OnlineFriend, Place, UserFields, UserId, WorldId, WorldName, copy_str, parse_location, set_location};
use crate::vrc::json_scan::{Event, Kind};

/// お知らせの種類
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    Online,
    Active,
    Offline,
    Location,
    Update,
    /// 自分の居場所が変わった (`user-location`)
    MyLocation,
    /// 自分に関係のないもの (通知、自分の情報など)
    Other,
}

impl EventKind {
    pub fn parse(t: &[u8]) -> Self {
        match t {
            b"friend-online" => Self::Online,
            b"friend-active" => Self::Active,
            b"friend-offline" => Self::Offline,
            b"friend-location" => Self::Location,
            b"friend-update" => Self::Update,
            b"user-location" => Self::MyLocation,
            _ => Self::Other,
        }
    }
}

/// 外側の `{"type":…,"content":…}` を読み、`content` (の JSON) の範囲を返す。
/// `content` が文字列ならその場でエスケープを戻す (戻した方が短いので上書きできる)
pub fn split(payload: &mut [u8]) -> Option<(EventKind, core::ops::Range<usize>)> {
    let mut i = skip_ws(payload, 0);
    if payload.get(i) != Some(&b'{') {
        return None;
    }
    i += 1;
    let mut kind = EventKind::Other;
    let mut content: Option<core::ops::Range<usize>> = None;
    let mut content_is_string = false;
    loop {
        i = skip_ws(payload, i);
        match payload.get(i)? {
            b'}' => break,
            b',' => {
                i += 1;
                continue;
            }
            b'"' => {}
            _ => return None,
        }
        let key = string_span(payload, i)?;
        i = skip_ws(payload, key.end + 1);
        if payload.get(i) != Some(&b':') {
            return None;
        }
        i = skip_ws(payload, i + 1);
        let key_bytes = &payload[key.start + 1..key.end];
        let is_type = key_bytes == b"type";
        let is_content = key_bytes == b"content";
        let value_start = i;
        let value_end = skip_value(payload, i)?;
        if is_type && payload[value_start] == b'"' {
            kind = EventKind::parse(&payload[value_start + 1..value_end - 1]);
        } else if is_content {
            content_is_string = payload[value_start] == b'"';
            content = Some(value_start..value_end);
        }
        i = value_end;
    }
    let mut range = content?;
    if content_is_string {
        let len = unescape_in_place(&mut payload[range.start + 1..range.end - 1])?;
        range = range.start + 1..range.start + 1 + len;
    }
    Some((kind, range))
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    i
}

/// `b[i] == '"'` から閉じ `"` まで。返す範囲は開き `"` から閉じ `"` (含まない) まで
fn string_span(b: &[u8], i: usize) -> Option<core::ops::Range<usize>> {
    let mut j = i + 1;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 2,
            b'"' => return Some(i..j),
            _ => j += 1,
        }
    }
    None
}

/// 値を飛ばし、値の直後の位置を返す
fn skip_value(b: &[u8], i: usize) -> Option<usize> {
    match *b.get(i)? {
        b'"' => string_span(b, i).map(|r| r.end + 1),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut j = i;
            while j < b.len() {
                match b[j] {
                    b'"' => {
                        j = string_span(b, j)?.end + 1;
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(j + 1);
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            None
        }
        _ => {
            let mut j = i;
            while j < b.len() && !matches!(b[j], b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n') {
                j += 1;
            }
            (j > i).then_some(j)
        }
    }
}

fn hex4(b: &[u8]) -> Option<u32> {
    let s = core::str::from_utf8(b.get(..4)?).ok()?;
    u32::from_str_radix(s, 16).ok()
}

/// JSON 文字列の中身のエスケープをその場で戻す。戻した長さを返す
fn unescape_in_place(b: &mut [u8]) -> Option<usize> {
    let mut r = 0;
    let mut w = 0;
    while r < b.len() {
        let c = b[r];
        if c != b'\\' {
            b[w] = c;
            w += 1;
            r += 1;
            continue;
        }
        let e = *b.get(r + 1)?;
        r += 2;
        let out = match e {
            b'"' => b'"',
            b'\\' => b'\\',
            b'/' => b'/',
            b'b' => 0x08,
            b'f' => 0x0c,
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'u' => {
                let mut cp = hex4(&b[r..])?;
                r += 4;
                if (0xD800..0xDC00).contains(&cp) && b.get(r) == Some(&b'\\') && b.get(r + 1) == Some(&b'u') {
                    let lo = hex4(&b[r + 2..])?;
                    if (0xDC00..0xE000).contains(&lo) {
                        cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                        r += 6;
                    }
                }
                let ch = char::from_u32(cp).unwrap_or('\u{FFFD}');
                let mut tmp = [0u8; 4];
                let s = ch.encode_utf8(&mut tmp);
                // 書く位置は常に読む位置より後ろにならない (\uXXXX の 6 文字 → 最大 3 バイト)
                b[w..w + s.len()].copy_from_slice(s.as_bytes());
                w += s.len();
                continue;
            }
            _ => return None,
        };
        b[w] = out;
        w += 1;
    }
    Some(w)
}

/// `content` の中身を読む ([`super::json_scan::Scanner`] のイベントを与える)
#[derive(Debug, Default)]
pub struct FriendEvent {
    pub user_id: UserId,
    /// `location` があった (friend-online / friend-location)
    pub location: Option<(bool, WorldId, Place)>,
    /// `location` の文字列そのまま
    pub location_raw: Location,
    /// `platform` (`web` なら Web / スマホだけ)
    pub web: bool,
    /// `world.name` (friend-location に付いてくる)
    pub world_name: Option<WorldName>,
    /// `world.thumbnailImageUrl` (無ければ空)
    pub world_thumb: IconUrl,
    pub user: UserFields,
    in_user: bool,
    in_world: bool,
}

impl FriendEvent {
    pub fn on_event(&mut self, event: &Event<'_>) {
        match *event {
            Event::Start { kind: Kind::Object, depth: 2, key } => {
                self.in_user = key == "user";
                self.in_world = key == "world";
            }
            Event::End { kind: Kind::Object, depth: 2 } => {
                self.in_user = false;
                self.in_world = false;
            }
            Event::Str { depth: 1, key, value, .. } => match key {
                "userId" => copy_str(&mut self.user_id, value),
                "location" => {
                    let (in_game, world, place) = parse_location(value);
                    let mut w = WorldId::new();
                    copy_str(&mut w, world.unwrap_or(""));
                    self.location = Some((in_game, w, place));
                    copy_str(&mut self.location_raw, value);
                }
                "platform" => self.web = value == "web",
                _ => {}
            },
            Event::Str { depth: 2, key, value, .. } if self.in_user => self.user.on_field(key, value),
            Event::Str { depth: 2, key: "name", value, truncated: false } if self.in_world => {
                let mut n = WorldName::new();
                copy_str(&mut n, value);
                self.world_name = Some(n);
            }
            Event::Str { depth: 2, key: "thumbnailImageUrl", value, truncated: false } if self.in_world => {
                copy_str(&mut self.world_thumb, value);
            }
            _ => {}
        }
    }

    /// 一覧に入れる / 書き換えるときの姿。`base` は今の姿 (いなければ既定値)
    pub fn merged(&self, kind: EventKind, base: Option<&OnlineFriend>) -> OnlineFriend {
        let mut f = base.cloned().unwrap_or_default();
        if f.id.is_empty() {
            f.id = self.user_id.clone();
        }
        self.user.apply(&mut f);
        match kind {
            EventKind::Active => {
                set_location(&mut f, "");
                f.in_game = false;
                f.place = Place::None;
            }
            EventKind::Online | EventKind::Location => {
                if let Some((in_game, _, _)) = &self.location {
                    set_location(&mut f, &self.location_raw);
                    // friend-online は location が "offline" でもゲームに入った (読み込み中) 扱い
                    f.in_game = *in_game || (kind == EventKind::Online && !self.web);
                } else if kind == EventKind::Online {
                    f.in_game = !self.web;
                }
            }
            _ => {}
        }
        f
    }
}

/// ログに出す種類の名前
pub fn kind_label(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Online => "online",
        EventKind::Active => "active",
        EventKind::Offline => "offline",
        EventKind::Location => "location",
        EventKind::Update => "update",
        EventKind::MyLocation => "my-location",
        EventKind::Other => "other",
    }
}
