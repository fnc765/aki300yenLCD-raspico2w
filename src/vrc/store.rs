//! フラッシュ (data 区画) に置く記録の形 (純粋、ホストでテストする)
//!
//! data 区画 (236 kB、4 kB セクタ × 59) の使い方:
//! - 先頭のセクタ: ticker の記録 (`persist.rs`)。ここは触らない
//! - 最後のセクタ: ログイン ([`TokenRecord`]、256 B の 1 ページ)
//! - その間: アイコンのキャッシュ (1 セクタに 1 人、[`IconSlot`])
//!
//! **注意**: ログインのクッキーは平文で残る (Wi-Fi のパスワードの写しと同じ。picotool で読み出せる)。

use heapless::String;

/// CRC-32 (IEEE、zlib と同じ)
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

// ============================================================
// ログイン
// ============================================================

pub const TOKEN_RECORD_LEN: usize = 256;
const TOKEN_MAGIC: &[u8; 4] = b"VRCT";
const TOKEN_VERSION: u8 = 1;
const TOKEN_MAX: usize = 120;
const NAME_MAX: usize = 64;

/// 保存するログイン (`auth` クッキーの値と、自分の表示名)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TokenRecord {
    pub token: String<TOKEN_MAX>,
    pub name: String<NAME_MAX>,
}

impl TokenRecord {
    pub fn encode(&self) -> [u8; TOKEN_RECORD_LEN] {
        let mut page = [0xffu8; TOKEN_RECORD_LEN];
        page[..4].copy_from_slice(TOKEN_MAGIC);
        page[4] = TOKEN_VERSION;
        page[5] = self.token.len() as u8;
        page[6] = self.name.len() as u8;
        page[7] = 0;
        page[8..8 + self.token.len()].copy_from_slice(self.token.as_bytes());
        page[128..128 + self.name.len()].copy_from_slice(self.name.as_bytes());
        let crc = crc32(&page[..252]);
        page[252..].copy_from_slice(&crc.to_le_bytes());
        page
    }

    /// 壊れている / 形が違う / 消してある (0xff) なら None
    pub fn decode(page: &[u8]) -> Option<Self> {
        if page.len() < TOKEN_RECORD_LEN || &page[..4] != TOKEN_MAGIC || page[4] != TOKEN_VERSION {
            return None;
        }
        let crc = u32::from_le_bytes(page[252..256].try_into().ok()?);
        if crc32(&page[..252]) != crc {
            return None;
        }
        let token_len = usize::from(page[5]);
        let name_len = usize::from(page[6]);
        if token_len == 0 || token_len > TOKEN_MAX || name_len > NAME_MAX {
            return None;
        }
        let token = core::str::from_utf8(&page[8..8 + token_len]).ok()?;
        if !token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
            return None;
        }
        let name = core::str::from_utf8(&page[128..128 + name_len]).ok()?;
        Some(Self { token: String::try_from(token).ok()?, name: String::try_from(name).ok()? })
    }
}

// ============================================================
// アイコンのキャッシュ
// ============================================================

/// 保存するアイコンの大きさ (正方形、RGB565)。タイルの丸 (内側 38 px) に縮めて描く
pub const ICON_SIZE: usize = 40;
pub const ICON_PIXELS: usize = ICON_SIZE * ICON_SIZE;
/// 見出し (128 B) + 画素 (3200 B) = 3328 B (256 B のページ 13 枚)
pub const ICON_HEADER_LEN: usize = 128;
pub const ICON_SLOT_LEN: usize = ICON_HEADER_LEN + ICON_PIXELS * 2;
const ICON_MAGIC: &[u8; 4] = b"VRIC";
const ICON_VERSION: u8 = 1;
const KEY_MAX: usize = 64;

/// アイコンのセクタの見出し
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IconSlot {
    /// [`crate::vrc::api::IconRequest::key`]
    pub key: String<KEY_MAX>,
    /// 書いた順番 (いちばん古いものから上書きする)
    pub seq: u32,
    /// 画素の CRC-32
    pub crc: u32,
}

impl IconSlot {
    /// 見出しと画素を 1 つの書き込み用の並びにする (`out` は [`ICON_SLOT_LEN`] 以上)
    pub fn encode(key: &str, seq: u32, pixels: &[u16; ICON_PIXELS], out: &mut [u8]) -> usize {
        out[..ICON_SLOT_LEN].fill(0xff);
        let key = &key.as_bytes()[..key.len().min(KEY_MAX)];
        out[..4].copy_from_slice(ICON_MAGIC);
        out[4] = ICON_VERSION;
        out[5] = ICON_SIZE as u8;
        out[6] = key.len() as u8;
        out[7] = 0;
        out[8..8 + key.len()].copy_from_slice(key);
        for (i, p) in pixels.iter().enumerate() {
            out[ICON_HEADER_LEN + 2 * i..ICON_HEADER_LEN + 2 * i + 2].copy_from_slice(&p.to_le_bytes());
        }
        let crc = crc32(&out[ICON_HEADER_LEN..ICON_SLOT_LEN]);
        out[72..76].copy_from_slice(&crc.to_le_bytes());
        out[76..80].copy_from_slice(&seq.to_le_bytes());
        ICON_SLOT_LEN
    }

    /// 見出しだけを読む (画素の CRC は [`IconSlot::pixels_ok`] で別に確かめる)
    pub fn decode(header: &[u8]) -> Option<Self> {
        if header.len() < 80 || &header[..4] != ICON_MAGIC || header[4] != ICON_VERSION || usize::from(header[5]) != ICON_SIZE {
            return None;
        }
        let len = usize::from(header[6]);
        if len == 0 || len > KEY_MAX {
            return None;
        }
        let key = core::str::from_utf8(&header[8..8 + len]).ok()?;
        Some(Self {
            key: String::try_from(key).ok()?,
            crc: u32::from_le_bytes(header[72..76].try_into().ok()?),
            seq: u32::from_le_bytes(header[76..80].try_into().ok()?),
        })
    }

    /// 画素 (セクタの [`ICON_HEADER_LEN`] から) を読み、CRC が合えば `out` に入れる
    pub fn pixels_ok(&self, raw: &[u8], out: &mut [u16; ICON_PIXELS]) -> bool {
        if raw.len() < ICON_PIXELS * 2 || crc32(&raw[..ICON_PIXELS * 2]) != self.crc {
            return false;
        }
        for (i, p) in out.iter_mut().enumerate() {
            *p = u16::from_le_bytes([raw[2 * i], raw[2 * i + 1]]);
        }
        true
    }
}

/// 新しいアイコンを書くスロットを選ぶ: 空き → 今いる人に使われていない中で一番古い → 一番古い
/// 今いる人の絵を追い出さずに書ける枠 (空き、または使っていない絵の枠) があるか。
/// 無いのにサムネイルを書くと、アイコンとサムネイルが互いを追い出し合って取り直し続ける
pub fn has_spare_slot(slots: &[Option<IconSlot>], in_use: impl Fn(&str) -> bool) -> bool {
    slots.iter().any(|s| s.as_ref().is_none_or(|s| !in_use(&s.key)))
}

pub fn pick_slot(slots: &[Option<IconSlot>], in_use: impl Fn(&str) -> bool) -> usize {
    if let Some(i) = slots.iter().position(Option::is_none) {
        return i;
    }
    let oldest = |filter: &dyn Fn(&IconSlot) -> bool| {
        slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.as_ref().filter(|s| filter(s)).map(|s| (i, s.seq)))
            .min_by_key(|&(_, seq)| seq)
            .map(|(i, _)| i)
    };
    oldest(&|s| !in_use(&s.key)).or_else(|| oldest(&|_| true)).unwrap_or(0)
}
