//! VRChat API の要求の組み立てと応答の解釈 (純粋、ホストでテストする)
//!
//! 出典 (2026-12-15 に読んだ): vrchatapi/specification の `components/paths/authentication.yaml` /
//! `friends.yaml` / `favorites.yaml`、`schemas/DeviceCode*.yaml`、VRCX `src/views/Login/components/QrLogin.vue`。

use heapless::{String, Vec};

use super::json_scan::{Event, Kind};

/// API のホスト
pub const HOST: &str = "api.vrchat.cloud";
/// API の URL の先頭
pub const BASE: &str = "https://api.vrchat.cloud/api/1";
/// VRChat は `<アプリ名>/<版> <連絡先>` を求める (Creator Guidelines、仕様の description)
pub const USER_AGENT: &str = concat!(
    "aki300yenLCD-vrc-probe/",
    env!("CARGO_PKG_VERSION"),
    " https://github.com/fnc765/aki300yenLCD-raspico2w"
);

/// `usr_` + UUID = 40 文字
pub const USER_ID_MAX: usize = 40;
/// 表示名 (VRChat は 15 文字程度までだが、UTF-8 で長くなるので余裕を持つ)
pub const NAME_MAX: usize = 64;
/// お気に入りの上限 (3 グループ × 150、VRCX の favorite.js のコメント)
pub const FAVORITES_MAX: usize = 450;
/// 画面に出すオンラインのお気に入りの上限
pub const ONLINE_MAX: usize = 48;
/// お気に入りのグループ数 (group_0〜group_2)
pub const FAVORITE_GROUPS: usize = 3;

pub type UserId = String<USER_ID_MAX>;
pub type Name = String<NAME_MAX>;

pub(crate) fn copy_str<const N: usize>(dst: &mut String<N>, src: &str) {
    dst.clear();
    let mut end = src.len().min(N);
    while !src.is_char_boundary(end) {
        end -= 1;
    }
    let _ = dst.push_str(&src[..end]);
}

// ============================================================
// デバイスコード (QR ログイン)
// ============================================================

/// `POST /auth/device/code` の応答
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceCode {
    /// `checkDeviceCode` に渡す (`dc_…`)
    pub device_code: String<64>,
    /// 人が見る 8 文字 (`U4RQANX4`)
    pub user_code: String<16>,
    /// `https://vrchat.com/home/device`
    pub url: String<64>,
    /// コード入りの URL (これを QR にする)
    pub url_complete: String<160>,
    pub expires_in: u32,
    pub interval: u32,
}

impl DeviceCode {
    /// 最上位のキーだけを拾う
    pub fn on_event(&mut self, event: &Event<'_>) {
        match *event {
            Event::Str { depth: 1, key, value, truncated: false } => match key {
                "deviceCode" => copy_str(&mut self.device_code, value),
                "userCode" => copy_str(&mut self.user_code, value),
                "verificationUrl" => copy_str(&mut self.url, value),
                "verificationUrlComplete" => copy_str(&mut self.url_complete, value),
                _ => {}
            },
            Event::Lit { depth: 1, key, value } => match key {
                "expiresIn" => self.expires_in = value.parse().unwrap_or(0),
                "interval" => self.interval = value.parse().unwrap_or(0),
                _ => {}
            },
            _ => {}
        }
    }

    /// 使える応答か (コードが空でない、QR の URL が https で、コードに変な文字が無い)
    pub fn is_valid(&self) -> bool {
        !self.device_code.is_empty()
            && self.device_code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            && !self.user_code.is_empty()
            && self.url_complete.starts_with("https://vrchat.com/")
    }

    /// サーバー指定の最短間隔。未指定は 5 秒。
    pub fn poll_secs(&self) -> u32 {
        match self.interval {
            0 => 5,
            n => n,
        }
    }

    /// QR を表示してよい残り秒数。429 待機中も有効期限を優先する。
    pub fn remaining_secs(&self, elapsed: u32) -> u32 {
        self.lifetime_secs().saturating_sub(elapsed)
    }

    /// 有効期限 (秒)。0 は仕様の例の 300 秒
    pub fn lifetime_secs(&self) -> u32 {
        match self.expires_in {
            0 => 300,
            n => n.min(3600),
        }
    }
}

/// Only emit known category names, never the response itself.
pub fn limit_kind(body: &[u8]) -> &'static str {
    let contains = |needle: &[u8]| body.windows(needle.len()).any(|v| v.eq_ignore_ascii_case(needle));
    if contains(b"slow_down") {
        "slow_down"
    } else if contains(b"cloudflare") || contains(b"<html") {
        "html-or-cloudflare"
    } else if contains(b"rate limit") || contains(b"too many requests") {
        "rate-limit"
    } else {
        "unknown"
    }
}

/// A renewed code belongs to the same login attempt. Keep the reduced rate.
/// Never shorten a larger server-provided minimum.
pub fn next_poll_secs(previous: u32, minimum: u32) -> u32 {
    previous.saturating_mul(2).clamp(10, 60).max(minimum)
}

/// Leave five seconds for the final HTTP round trip. If even the minimum
/// interval will miss this window, stop offering the code.
pub fn poll_delay(interval: u32, minimum: u32, remaining: u32) -> Option<u32> {
    let available = remaining.saturating_sub(5);
    (available >= minimum).then_some(interval.max(minimum).min(available))
}

/// Do not offer a QR code if approval cannot be checked before it expires.
pub fn qr_usable(remaining: u32, blocked: u32) -> bool {
    remaining > blocked
}

/// `POST /auth/device/status` の本文 `{"deviceCode":"…"}`。コードに変な文字があれば None
pub fn status_body(device_code: &str) -> Option<String<96>> {
    if device_code.is_empty() || !device_code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return None;
    }
    let mut body = String::new();
    body.push_str("{\"deviceCode\":\"").ok()?;
    body.push_str(device_code).ok()?;
    body.push_str("\"}").ok()?;
    Some(body)
}

/// `checkDeviceCode` の結果
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceStatus {
    /// まだ承認されていない (`status: pending` / `authorization_pending`)
    Pending,
    /// 問い合わせが速すぎる (`slow_down`、OAuth にならい間隔を 5 秒延ばす)
    SlowDown,
    /// 期限切れか不明なコード (`expired_token`) → コードを作り直す
    Expired,
    /// 承認された (`user` がある。`auth` クッキーは Set-Cookie)
    Approved,
    /// 読めなかった
    Unknown,
}

/// `checkDeviceCode` の応答を読む。承認されたら `user.displayName` も拾う
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusReader {
    pub status: DeviceStatus,
    pub display_name: Name,
    in_user: bool,
    in_error: bool,
}

impl Default for StatusReader {
    fn default() -> Self {
        Self { status: DeviceStatus::Unknown, display_name: String::new(), in_user: false, in_error: false }
    }
}

impl StatusReader {
    pub fn on_event(&mut self, event: &Event<'_>) {
        match *event {
            Event::Start { kind: Kind::Object, depth: 2, key: "user" } => {
                self.in_user = true;
                self.status = DeviceStatus::Approved;
            }
            Event::Start { kind: Kind::Object, depth: 2, key: "error" } => self.in_error = true,
            Event::End { depth: 2, .. } => {
                self.in_user = false;
                self.in_error = false;
            }
            Event::Str { depth: 1, key: "status", value, .. } if self.status != DeviceStatus::Approved => {
                self.status = classify_status_text(value);
            }
            Event::Str { depth: 2, key: "displayName", value, .. } if self.in_user => copy_str(&mut self.display_name, value),
            Event::Str { depth: 2, key: "message", value, .. } if self.in_error && self.status != DeviceStatus::Approved => {
                self.status = classify_status_text(value);
            }
            _ => {}
        }
    }
}

fn classify_status_text(text: &str) -> DeviceStatus {
    if text == "pending" || text.contains("authorization_pending") {
        DeviceStatus::Pending
    } else if text.contains("slow_down") {
        DeviceStatus::SlowDown
    } else if text.contains("expired_token") || text.contains("expired") || text.contains("not found") {
        DeviceStatus::Expired
    } else {
        DeviceStatus::Unknown
    }
}

/// `Set-Cookie` の値から `auth` クッキーの値を取り出す (`auth=authcookie_…; Max-Age=…`)。
/// `auth=` が空 (ログアウトで消す応答) や、名前が `auth` でないものは None
pub fn auth_cookie(set_cookie: &str) -> Option<&str> {
    let first = set_cookie.split(';').next()?.trim();
    let (name, value) = first.split_once('=')?;
    if name.trim() != "auth" {
        return None;
    }
    let value = value.trim();
    if value.is_empty() || value.len() > 120 || !value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return None;
    }
    Some(value)
}

/// `Cookie: auth=…` の値
pub fn cookie_header(token: &str) -> Option<String<128>> {
    let mut s = String::new();
    s.push_str("auth=").ok()?;
    s.push_str(token).ok()?;
    Some(s)
}

// ============================================================
// お気に入り (`GET /favorites?type=friend`)
// ============================================================

/// お気に入りのフレンド (ID と、入っているグループ)。ID は RAM を節約するため 64 bit のハッシュ
/// ([`user_key`]) で持つ (450 人でも 3.6 KB。ぶつかる確率は無視できる)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Favorites {
    pub ids: Vec<u64, FAVORITES_MAX>,
    /// group_0〜group_2 ごとの人数
    pub per_group: [u16; FAVORITE_GROUPS],
    /// 上限で入らなかった数
    pub dropped: u16,
}

impl Favorites {
    pub fn contains(&self, id: &str) -> bool {
        let key = user_key(id);
        self.ids.contains(&key)
    }

    /// ID を足す (もう入っていれば何もしない)。上限で入らなければ false
    pub fn insert(&mut self, id: &str) -> bool {
        let key = user_key(id);
        self.ids.contains(&key) || self.ids.push(key).is_ok()
    }
}

/// フレンドの ID のハッシュ (FNV-1a 64 bit)
pub fn user_key(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// 1 ページ分を読む ([`Favorites`] に足していく)
#[derive(Debug, Default)]
pub struct FavoritesReader {
    /// このページの件数 (n より少なければ最後のページ)
    pub entries: u16,
    id: UserId,
    in_tags: bool,
    groups: [bool; FAVORITE_GROUPS],
    is_friend: bool,
}

impl FavoritesReader {
    pub fn on_event(&mut self, event: &Event<'_>, out: &mut Favorites) {
        match *event {
            Event::Start { kind: Kind::Object, depth: 2, .. } => {
                self.id.clear();
                self.groups = [false; FAVORITE_GROUPS];
                self.is_friend = true;
            }
            Event::Start { kind: Kind::Array, depth: 3, key: "tags" } => self.in_tags = true,
            Event::End { kind: Kind::Array, depth: 3 } => self.in_tags = false,
            Event::Str { depth: 2, key: "favoriteId", value, truncated: false } => copy_str(&mut self.id, value),
            Event::Str { depth: 2, key: "type", value, .. } => self.is_friend = value == "friend",
            Event::Str { depth: 3, value, .. } if self.in_tags => {
                if let Some(n) = value.strip_prefix("group_").and_then(|n| n.parse::<usize>().ok())
                    && n < FAVORITE_GROUPS
                {
                    self.groups[n] = true;
                }
            }
            Event::End { kind: Kind::Object, depth: 2 } => {
                self.entries = self.entries.saturating_add(1);
                if self.is_friend && self.id.starts_with("usr_") && !out.contains(&self.id) {
                    if !out.insert(&self.id) {
                        out.dropped = out.dropped.saturating_add(1);
                        return;
                    }
                    for (n, on) in self.groups.iter().enumerate() {
                        if *on {
                            out.per_group[n] = out.per_group[n].saturating_add(1);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

// ============================================================
// オンラインのフレンド (`GET /auth/user/friends?offline=false`)
// ============================================================

/// フレンドの状態 (`status`)。色は VRChat の表示にならう
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UserStatus {
    /// join me (青)
    JoinMe,
    /// active = Online (緑)
    #[default]
    Active,
    /// ask me (橙)
    AskMe,
    /// busy (赤)
    Busy,
    /// offline
    Offline,
}

impl UserStatus {
    pub fn parse(text: &str) -> Self {
        match text {
            "join me" => Self::JoinMe,
            "ask me" => Self::AskMe,
            "busy" => Self::Busy,
            "offline" => Self::Offline,
            _ => Self::Active,
        }
    }
}

/// 画面に出すオンラインのお気に入り
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OnlineFriend {
    pub id: UserId,
    pub name: Name,
    pub status: UserStatus,
    /// ゲームの中 (location が offline でない) か、Web / スマホだけか
    pub in_game: bool,
    /// 一言 (`statusDescription`)
    pub note: Note,
    /// いるワールド (`wrld_…`)。見えないときは空
    pub world: WorldId,
    /// インスタンスの種類
    pub place: Place,
    /// アイコンの元の URL ([`pick_icon`] で選んだもの)。無ければ空
    pub icon: IconUrl,
    /// インスタンスの鍵 (居場所の文字列の hash、[`instance_key`]。0 = 分からない / プライベート / Web)。
    /// 文字列そのものは端末側のインスタンスの表にだけ置く (RAM を食うので)
    pub instance: u32,
    /// 今の居場所を初めて確認した時刻 (起動からの秒 + 1。0 = 計測対象外)
    pub moved_at: u32,
    /// ログインした時刻 (同上)。端末側で書く
    pub online_at: u32,
    /// 一覧の読み直しでまだ確かめられていない (読み直しが最後まで済んだら、これが残っている人を外す)
    pub stale: bool,
}

impl OnlineFriend {
    /// 一覧と移動通知で同じ基準を使う。private は非公開状態が続いている時間。
    pub fn observe_location(&mut self, previous: Option<&Self>, now: u32) {
        self.moved_at = if !self.in_game || matches!(self.place, Place::None | Place::Traveling) {
            0
        } else if let Some(old) = previous
            && old.moved_at != 0 && old.world == self.world && old.instance == self.instance && old.place == self.place
        {
            old.moved_at
        } else {
            now
        };
    }
}

/// 一言 (VRChat は 32 文字まで。UTF-8 で長くなるので余裕を持つ)
pub type Note = String<96>;
/// `wrld_` + UUID = 41 文字
pub type WorldId = String<48>;
/// ワールド名
pub type WorldName = String<64>;
/// 居場所の文字列 (`wrld_…:12345~friends(usr_…)~region(jp)~nonce(…)`)
pub type Location = String<192>;
/// 画像の URL (`https://api.vrchat.cloud/api/1/file/file_<uuid>/<版>/file` で 100 文字ほど)
pub type IconUrl = String<192>;

/// インスタンスの種類 (`location` の `~…` から)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    /// ゲームの外 (Web / スマホ)、または不明
    #[default]
    None,
    /// 居場所を隠している (`private`)
    Private,
    /// ワールドの間を移動中 (`traveling`)
    Traveling,
    Public,
    /// フレンド+ (`~hidden(`)
    FriendsPlus,
    /// フレンド (`~friends(`)
    Friends,
    /// インバイト+ (`~private(` + `~canRequestInvite`)
    InvitePlus,
    /// インバイト (`~private(`)
    Invite,
    /// グループ (`~group(`)
    Group,
}

impl Place {
    /// 画面に出す短い名前 (ワールド名が分からないとき)
    pub fn label(self) -> &'static str {
        match self {
            Place::None => "",
            Place::Private => "プライベート",
            Place::Traveling => "移動中",
            Place::Public => "パブリック",
            Place::FriendsPlus => "フレンド+",
            Place::Friends => "フレンド",
            Place::InvitePlus => "インバイト+",
            Place::Invite => "インバイト",
            Place::Group => "グループ",
        }
    }
}

/// HTTP の `Date` (`Wed, 16 Dec 2026 07:15:18 GMT`) を UNIX 時刻 (UTC の秒) にする。画面の時計に使う
pub fn http_date_unix(date: &str) -> Option<u64> {
    let mut w = date.split_ascii_whitespace();
    w.next()?; // 曜日
    let day: i64 = w.next()?.parse().ok()?;
    let mon = w.next()?;
    let year: i64 = w.next()?.parse().ok()?;
    let t = w.next()?;
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let month = MONTHS.iter().position(|m| *m == mon)? as i64 + 1;
    let tb = t.as_bytes();
    if tb.len() != 8 || tb[2] != b':' || tb[5] != b':' {
        return None;
    }
    let num = |r: core::ops::Range<usize>| t.get(r).and_then(|s| s.parse::<i64>().ok());
    let (h, m, s) = (num(0..2)?, num(3..5)?, num(6..8)?);
    if !(1..=31).contains(&day) || !(1970..=9999).contains(&year) || h > 23 || m > 59 || s > 60 {
        return None;
    }
    unix_from_civil(year, month, day, h, m, s)
}

/// ISO 8601 の UTC (`2026-12-14T12:34:56.789Z`) を UNIX 時刻にする。`GET /auth/user` の `last_login` に使う
pub fn iso_unix(t: &str) -> Option<u64> {
    let b = t.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' || !t.ends_with('Z') {
        return None;
    }
    let num = |r: core::ops::Range<usize>| t.get(r).and_then(|s| s.parse::<i64>().ok());
    let (y, mo, d, h, mi, s) = (num(0..4)?, num(5..7)?, num(8..10)?, num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || y < 1970 || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    unix_from_civil(y, mo, d, h, mi, s)
}

/// UTC の年月日時分秒を UNIX 時刻へ (Howard Hinnant の days_from_civil)
fn unix_from_civil(year: i64, month: i64, day: i64, h: i64, m: i64, s: i64) -> Option<u64> {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86400 + h * 3600 + m * 60 + s.min(59)).ok()
}

/// `location` (`wrld_…:12345~hidden(usr_…)~region(jp)` / `private` / `offline` / `traveling`) を読む。
/// (ゲームの中か, ワールド ID, 種類)。ワールド ID は分かるときだけ
pub fn parse_location(location: &str) -> (bool, Option<&str>, Place) {
    match location {
        "" | "offline" => return (false, None, Place::None),
        "private" => return (true, None, Place::Private),
        _ => {}
    }
    if location.starts_with("traveling") {
        return (true, None, Place::Traveling);
    }
    let (world, rest) = location.split_once(':').unwrap_or((location, ""));
    let world = world
        .starts_with("wrld_")
        .then_some(world)
        .filter(|w| w.len() <= 48 && w.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'));
    let place = if rest.contains("~group(") {
        Place::Group
    } else if rest.contains("~private(") {
        if rest.contains("~canRequestInvite") { Place::InvitePlus } else { Place::Invite }
    } else if rest.contains("~hidden(") {
        Place::FriendsPlus
    } else if rest.contains("~friends(") {
        Place::Friends
    } else if world.is_some() {
        Place::Public
    } else {
        Place::Private
    };
    (true, world, place)
}

/// インスタンスを指す居場所の文字列なら、そのまま返す (`GET /instances/{これ}` に使える)。
/// ワールドが無い (プライベート、移動中、Web)、長すぎる、パスに入れられない文字があれば None
pub fn instance_location(location: &str) -> Option<&str> {
    let (world, instance) = location.split_once(':')?;
    let ok = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'~' | b'(' | b')' | b'.' | b':');
    (world.starts_with("wrld_")
        && !instance.is_empty()
        && location.len() < 192
        && parse_location(location).1.is_some()
        && location.bytes().all(ok))
    .then_some(location)
}

/// 居場所の文字列を `f` に書く (ゲームの中か、ワールド、種類、インスタンス)
pub fn set_location(f: &mut OnlineFriend, value: &str) {
    let (in_game, world, place) = parse_location(value);
    f.in_game = in_game;
    copy_str(&mut f.world, world.unwrap_or(""));
    f.place = place;
    f.instance = instance_key(value);
}

/// インスタンスの鍵 (同じインスタンスなら同じ値。インスタンスを指さない居場所は 0)
pub fn instance_key(location: &str) -> u32 {
    instance_location(location).map_or(0, |l| fnv1a(l.as_bytes()).max(1))
}

/// アイコンに使う画像を選ぶ (VRCX の `userImage` と同じ順: VRC+ のアイコン → プロフィール画像 → アバター)
pub fn pick_icon<'a>(user_icon: &'a str, profile_thumb: &'a str, avatar_thumb: &'a str) -> Option<&'a str> {
    [user_icon, profile_thumb, avatar_thumb].into_iter().find(|u| u.starts_with("https://"))
}

/// アイコンの取り方
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconRequest {
    /// キャッシュの鍵 (`file_<uuid>:<版>`、それ以外の URL は URL の hash)
    pub key: String<64>,
    /// `api.vrchat.cloud` の `/image/…/128` (BASE からのパス) なら Some
    pub api_path: Option<String<96>>,
}

/// 32 bit FNV-1a
pub fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5u32, |h, &b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

/// 画像の URL から、取りに行く先とキャッシュの鍵を決める。VRCX の `convertFileUrlToImageUrl` にならい、
/// `…/file/file_<uuid>/<版>[/file]` と `…/image/file_<uuid>/<版>/<大きさ>` は `/image/file_<uuid>/<版>/128`
/// (128 px の縮小版) にする。それ以外 (古い CDN の URL) は URL のまま取りに行く
pub fn icon_request(url: &str) -> Option<IconRequest> {
    if !url.starts_with("https://") {
        return None;
    }
    let is_id = |p: &str| p.len() <= 48 && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    let mut it = url.split('/').skip_while(|p| !p.starts_with("file_"));
    if url.starts_with("https://api.vrchat.cloud/")
        && let (Some(file), Some(version)) = (it.next(), it.next())
        && is_id(file)
        && !version.is_empty()
        && version.len() <= 6
        && version.bytes().all(|b| b.is_ascii_digit())
    {
        let mut key = String::new();
        let mut path = String::new();
        let _ = core::fmt::Write::write_fmt(&mut key, format_args!("{file}:{version}"));
        core::fmt::Write::write_fmt(&mut path, format_args!("/image/{file}/{version}/128")).ok()?;
        return Some(IconRequest { key, api_path: Some(path) });
    }
    let mut key = String::new();
    let _ = core::fmt::Write::write_fmt(&mut key, format_args!("url:{:08x}", fnv1a(url.as_bytes())));
    Some(IconRequest { key, api_path: None })
}

/// 1 ページ分を読み、お気に入りの人だけを `out` に足す
#[derive(Debug, Default)]
pub struct FriendsReader {
    observed_at: u32,
    game_only: bool,
    /// このページの件数
    pub entries: u16,
    /// このページで見たお気に入りの数 (上限で落ちた分も含む)
    pub matched: u16,
    current: OnlineFriend,
    location: Location,
    location_ready: bool,
    user: UserFields,
}

impl FriendsReader {
    /// 常時表示はゲーム内の人だけ。診断用の default は Web も含む。
    pub fn in_game(observed_at: u32) -> Self {
        Self { observed_at, game_only: true, ..Self::default() }
    }

    /// id と location の順に依存せず、確定したお気に入りの居場所だけを返す。
    pub fn take_location(&mut self) -> Option<&str> {
        core::mem::take(&mut self.location_ready).then_some(self.location.as_str())
    }

    pub fn on_event(&mut self, event: &Event<'_>, favorites: &Favorites, out: &mut Vec<OnlineFriend, ONLINE_MAX>) {
        match *event {
            Event::Start { kind: Kind::Object, depth: 2, .. } => {
                self.current = OnlineFriend::default();
                self.location.clear();
                self.location_ready = false;
                self.user = UserFields::default();
            }
            Event::Str { depth: 2, key, value, truncated } => match key {
                "id" => copy_str(&mut self.current.id, value),
                "location" => {
                    set_location(&mut self.current, value);
                    self.location.clear();
                    if !truncated && instance_location(value).is_some() {
                        let _ = self.location.push_str(value);
                    }
                }
                _ => self.user.on_field(key, value),
            },
            Event::End { kind: Kind::Object, depth: 2 } => {
                self.entries = self.entries.saturating_add(1);
                if favorites.contains(&self.current.id) {
                    self.location_ready = !self.location.is_empty();
                    self.matched = self.matched.saturating_add(1);
                    // ページ件数は全員を数え、表示枠と画像取得はゲーム中の人だけに使う。
                    if self.game_only && !self.current.in_game {
                        return;
                    }
                    self.user.apply(&mut self.current);
                    let mut f = core::mem::take(&mut self.current);
                    // 一覧にいれば書き換える (読み直しの途中で失敗しても、前の一覧が残るように)。
                    if let Some(o) = out.iter_mut().find(|o| o.id == f.id) {
                        f.online_at = o.online_at;
                        f.observe_location(Some(o), self.observed_at);
                        *o = f;
                        return;
                    }
                    f.observe_location(None, self.observed_at);
                    // 埋まっていれば、まだ確かめていない人を先に外す
                    if out.is_full()
                        && let Some(i) = out.iter().position(|o| o.stale)
                    {
                        out.remove(i);
                    }
                    let _ = out.push(f);
                }
            }
            _ => {}
        }
    }
}

/// ユーザーの表示に使う項目 (REST の一覧と pipeline の `user` で共通)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserFields {
    pub name: Option<Name>,
    pub status: Option<UserStatus>,
    pub note: Option<Note>,
    user_icon: IconUrl,
    profile_thumb: IconUrl,
    avatar_thumb: IconUrl,
    /// 画像のどれかの項目があった (pipeline の `friend-update` で項目が無いときに消さない)
    has_images: bool,
}

impl UserFields {
    pub fn on_field(&mut self, key: &str, value: &str) {
        match key {
            "displayName" => self.name = Some(Name::try_from(trim_to::<NAME_MAX>(value)).unwrap_or_default()),
            "status" => self.status = Some(UserStatus::parse(value)),
            "statusDescription" => {
                let mut n = Note::new();
                copy_str(&mut n, value);
                self.note = Some(n);
            }
            "iconUrl" | "userIcon" => {
                if value.starts_with("https://") || self.user_icon.is_empty() {
                    copy_str(&mut self.user_icon, value);
                }
                self.has_images = true;
            }
            "profilePicOverrideThumbnail" => {
                copy_str(&mut self.profile_thumb, value);
                self.has_images = true;
            }
            "currentAvatarImageUrl" | "currentAvatarThumbnailImageUrl" => {
                if value.starts_with("https://") || self.avatar_thumb.is_empty() {
                    copy_str(&mut self.avatar_thumb, value);
                }
                self.has_images = true;
            }
            _ => {}
        }
    }

    /// 読めた項目だけを `f` に書く
    pub fn apply(&self, f: &mut OnlineFriend) {
        if let Some(name) = &self.name {
            f.name = name.clone();
        }
        if let Some(status) = self.status {
            f.status = status;
        }
        if let Some(note) = &self.note {
            f.note = note.clone();
        }
        if self.has_images {
            copy_str(&mut f.icon, pick_icon(&self.user_icon, &self.profile_thumb, &self.avatar_thumb).unwrap_or(""));
        }
    }
}

fn trim_to<const N: usize>(s: &str) -> &str {
    let mut end = s.len().min(N);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// アイコンが用意できた人から通知。画像未取得の人が後続の通知を止めないようにする。
pub fn take_ready_notice(
    pending: &mut Vec<UserId, 4>, friends: &[OnlineFriend], now: u32,
    lookup: impl Fn(&str) -> Option<usize>,
) -> Option<(UserId, usize)> {
    pending.retain(|id| friends.iter().any(|f| f.id == *id && now.saturating_sub(f.online_at) < 60));
    for (i, id) in pending.iter().enumerate() {
        let friend = friends.iter().find(|f| f.id == *id)?;
        if let Some(slot) = icon_request(&friend.icon).and_then(|r| lookup(&r.key)) {
            return Some((pending.remove(i), slot));
        }
    }
    None
}

/// 一覧の並べ方: ゲーム内 → join me → 緑 → ask me → busy、同じなら名前順
pub fn sort_online(list: &mut [OnlineFriend]) {
    fn rank(f: &OnlineFriend) -> (u8, u8) {
        let s = match f.status {
            UserStatus::JoinMe => 0,
            UserStatus::Active => 1,
            UserStatus::AskMe => 2,
            UserStatus::Busy => 3,
            UserStatus::Offline => 4,
        };
        (u8::from(!f.in_game), s)
    }
    list.sort_unstable_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.name.as_str().cmp(b.name.as_str())));
}

/// エラー応答 `{"error":{"message":"…","status_code":N}}` の message
#[derive(Debug, Default)]
pub struct ErrorReader {
    pub message: String<96>,
    in_error: bool,
}

impl ErrorReader {
    pub fn on_event(&mut self, event: &Event<'_>) {
        match *event {
            Event::Start { kind: Kind::Object, depth: 2, key: "error" } => self.in_error = true,
            Event::End { depth: 2, .. } => self.in_error = false,
            Event::Str { depth: 2, key: "message", value, .. } if self.in_error => copy_str(&mut self.message, value),
            _ => {}
        }
    }
}

/// 最上位の 1 つの文字列だけを拾う (`GET /auth` の `token`、`GET /auth/user` の `displayName`、
/// `GET /worlds/{id}` の `name`)
#[derive(Debug)]
pub struct TopString<const N: usize> {
    key: &'static str,
    pub value: Option<String<N>>,
}

impl<const N: usize> TopString<N> {
    pub fn new(key: &'static str) -> Self {
        Self { key, value: None }
    }

    pub fn on_event(&mut self, event: &Event<'_>) {
        if let Event::Str { depth: 1, key, value, truncated: false } = *event
            && key == self.key
        {
            let mut s = String::new();
            copy_str(&mut s, value);
            self.value = Some(s);
        }
    }
}

/// `GET /instances/{location}` の人数と定員 (`n_users` / `userCount`、`capacity`)
#[derive(Debug, Default)]
pub struct InstanceReader {
    n_users: Option<u16>,
    user_count: Option<u16>,
    capacity: u16,
}

impl InstanceReader {
    pub fn on_event(&mut self, event: &Event<'_>) {
        if let Event::Lit { depth: 1, key, value } = *event {
            let n = value.parse::<u32>().ok().map(|n| n.min(u32::from(u16::MAX)) as u16);
            match key {
                "n_users" => self.n_users = n,
                "userCount" => self.user_count = n,
                "capacity" => self.capacity = n.unwrap_or(0),
                _ => {}
            }
        }
    }

    /// (人数, 定員)。定員が分からなければ 0
    pub fn result(&self) -> Option<(u16, u16)> {
        self.n_users.or(self.user_count).map(|u| (u, self.capacity))
    }
}

/// `GET /auth/user` から自分の居場所を読む (`location`、無ければ `presence.world` + `presence.instance`)
#[derive(Debug, Default)]
pub struct MyLocationReader {
    location: Location,
    world: WorldId,
    instance: Location,
    in_presence: bool,
}

impl MyLocationReader {
    pub fn on_event(&mut self, event: &Event<'_>) {
        match *event {
            Event::Start { kind: Kind::Object, depth: 2, key } => self.in_presence = key == "presence",
            Event::End { kind: Kind::Object, depth: 2 } => self.in_presence = false,
            Event::Str { depth: 1, key: "location", value, truncated: false } => copy_str(&mut self.location, value),
            Event::Str { depth: 2, key, value, truncated: false } if self.in_presence => match key {
                "world" => copy_str(&mut self.world, value),
                "instance" => copy_str(&mut self.instance, value),
                _ => {}
            },
            _ => {}
        }
    }

    /// 居場所の文字列 (分からなければ空)
    pub fn result(&self) -> Location {
        if instance_location(&self.location).is_some() || self.location.as_str() == "private" || self.location.starts_with("traveling") {
            return self.location.clone();
        }
        let mut s = Location::new();
        if !self.world.is_empty() && !self.instance.is_empty() {
            let _ = core::fmt::Write::write_fmt(&mut s, format_args!("{}:{}", self.world, self.instance));
            if instance_location(&s).is_none() {
                s.clear();
            }
        }
        s
    }
}

/// pipeline 用のトークン (`GET /auth` の `token`)。クッキーと同じ文字種だけを受ける
pub fn pipeline_path(token: &str) -> Option<String<160>> {
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return None;
    }
    let mut s = String::new();
    s.push_str("/?authToken=").ok()?;
    s.push_str(token).ok()?;
    Some(s)
}

/// pipeline (WebSocket) のホスト
pub const PIPELINE_HOST: &str = "pipeline.vrchat.cloud";
