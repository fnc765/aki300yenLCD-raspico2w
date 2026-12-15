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

fn copy_str<const N: usize>(dst: &mut String<N>, src: &str) {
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

    /// 問い合わせ間隔 (秒)。0 や異常値は 5 秒、上限 60 秒
    pub fn poll_secs(&self) -> u32 {
        match self.interval {
            0 => 5,
            n => n.min(60),
        }
    }

    /// 有効期限 (秒)。0 は仕様の例の 300 秒
    pub fn lifetime_secs(&self) -> u32 {
        match self.expires_in {
            0 => 300,
            n => n.min(3600),
        }
    }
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

/// お気に入りのフレンド (ID と、入っているグループ)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Favorites {
    pub ids: Vec<UserId, FAVORITES_MAX>,
    /// group_0〜group_2 ごとの人数
    pub per_group: [u16; FAVORITE_GROUPS],
    /// 上限で入らなかった数
    pub dropped: u16,
}

impl Favorites {
    pub fn contains(&self, id: &str) -> bool {
        self.ids.iter().any(|x| x.as_str() == id)
    }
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
                    if out.ids.push(self.id.clone()).is_err() {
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
}

/// 1 ページ分を読み、お気に入りの人だけを `out` に足す
#[derive(Debug, Default)]
pub struct FriendsReader {
    /// このページの件数
    pub entries: u16,
    /// このページで見たお気に入りの数 (上限で落ちた分も含む)
    pub matched: u16,
    current: OnlineFriend,
}

impl FriendsReader {
    pub fn on_event(&mut self, event: &Event<'_>, favorites: &Favorites, out: &mut Vec<OnlineFriend, ONLINE_MAX>) {
        match *event {
            Event::Start { kind: Kind::Object, depth: 2, .. } => self.current = OnlineFriend::default(),
            Event::Str { depth: 2, key, value, .. } => match key {
                "id" => copy_str(&mut self.current.id, value),
                "displayName" => copy_str(&mut self.current.name, value),
                "status" => self.current.status = UserStatus::parse(value),
                "location" => self.current.in_game = !value.is_empty() && value != "offline",
                _ => {}
            },
            Event::End { kind: Kind::Object, depth: 2 } => {
                self.entries = self.entries.saturating_add(1);
                if favorites.contains(&self.current.id) && !out.iter().any(|f| f.id == self.current.id) {
                    self.matched = self.matched.saturating_add(1);
                    let _ = out.push(core::mem::take(&mut self.current));
                }
            }
            _ => {}
        }
    }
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
