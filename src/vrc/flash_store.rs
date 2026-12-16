//! data 区画への読み書き (ファームだけ。形は [`super::store`])
//!
//! - 先頭のセクタは ticker の記録 (`persist.rs`) なので使わない
//! - 最後のセクタにログイン、その間のセクタにアイコン (1 セクタ 1 人)
//!
//! 書き込みは 4 kB のセクタを消して書く (割り込み禁止 ≈ 50〜400 ms。LCD の DMA は SRAM だけを読む)。
//! 読み出しはキャッシュを通らない `0x1C00_0000` の窓から (書いた直後でも古い内容が見えない)。

use heapless::Vec;
use crate::sdcard::{SdVolumeManager, set_fast, with_deadline};
use embedded_sdmmc::{Mode, VolumeIdx};

const CACHE_FILE: &str = "VRCIMG.BIN";

use super::api::fnv1a;
use super::store::{ICON_HEADER_LEN, ICON_PIXELS, ICON_SLOT_LEN, IconSlot, TOKEN_RECORD_LEN, TokenRecord, pick_slot};
use crate::ab_boot::{FLAGS_ACCEPTS_FAMILY_DATA, PartitionTable};
use crate::ota::slot::{self, OtaFlash, SECTOR_SIZE, XIP_NOTRANSLATE_BASE};

const SECTOR: u32 = SECTOR_SIZE as u32;
/// アイコンのスロットの上限 (data 区画 236 kB なら 57)
pub const MAX_ICON_SLOTS: usize = 64;

/// data 区画の範囲 (ストレージオフセット)
#[derive(Clone, Copy, Debug, defmt::Format)]
pub struct DataArea {
    pub start: u32,
    pub end: u32,
}

impl DataArea {
    /// パーティションテーブルの `data` 区画 (3 セクタ以上あるとき)
    pub fn find() -> Option<Self> {
        let table = PartitionTable::read().ok()?;
        if !table.present {
            return None;
        }
        let p = table
            .partitions()
            .find(|p| p.name() == "data" || p.has_flag(FLAGS_ACCEPTS_FAMILY_DATA))?;
        (p.size() >= 3 * SECTOR).then_some(Self { start: p.start_offset(), end: p.end_offset() })
    }

    fn token_offset(&self) -> u32 {
        self.end - SECTOR
    }

    fn icon_first(&self) -> u32 {
        self.start + SECTOR
    }

    fn icon_count(&self) -> usize {
        (((self.end - self.start) / SECTOR) as usize).saturating_sub(2).min(MAX_ICON_SLOTS)
    }
}

/// 保存したログインを読む
pub fn load_token(area: &DataArea) -> Option<TokenRecord> {
    let mut page = [0u8; TOKEN_RECORD_LEN];
    slot::read_storage(area.token_offset(), &mut page);
    TokenRecord::decode(&page)
}

/// ログインを保存する (同じなら書かない)
pub fn save_token(flash: &mut OtaFlash, area: &DataArea, record: &TokenRecord) -> Result<(), &'static str> {
    if load_token(area).as_ref() == Some(record) {
        return Ok(());
    }
    let offset = area.token_offset();
    flash.blocking_erase(offset, offset + SECTOR).map_err(|_| "erase failed")?;
    flash.blocking_write(offset, &record.encode()).map_err(|_| "write failed")?;
    if load_token(area).as_ref() == Some(record) { Ok(()) } else { Err("readback mismatch") }
}

/// ログインを消す (ログアウト、ログインが切れたとき)
pub fn erase_token(flash: &mut OtaFlash, area: &DataArea) -> Result<(), &'static str> {
    let offset = area.token_offset();
    flash.blocking_erase(offset, offset + SECTOR).map_err(|_| "erase failed")
}

/// 見出しは RAM に持ち、画素は data 区画または SD から読む。
pub struct IconCache {
    first: u32,
    count: usize,
    slots: [Option<IconSlot>; MAX_ICON_SLOTS],
    seq: u32,
    /// 取れなかったアイコンの鍵 (hash)。読み直し (一覧の取り直し) のときに空にする
    failed: Vec<u32, 64>,
}

impl IconCache {
    pub const fn new() -> Self {
        Self { first: 0, count: 0, slots: [const { None }; MAX_ICON_SLOTS], seq: 0, failed: Vec::new() }
    }

    /// 起動時に全スロットの見出しを読む (画素の CRC も確かめる)
    pub fn scan(&mut self, area: &DataArea) {
        self.first = area.icon_first();
        self.count = area.icon_count();
        self.seq = 0;
        for i in 0..self.count {
            let offset = self.first + i as u32 * SECTOR;
            let mut head = [0u8; ICON_HEADER_LEN];
            slot::read_storage(offset, &mut head);
            self.slots[i] = IconSlot::decode(&head).filter(|s| {
                super::store::crc32(Self::raw(offset)) == s.crc
            });
            if let Some(s) = &self.slots[i] {
                self.seq = self.seq.max(s.seq.wrapping_add(1));
            }
        }
    }

    pub fn slots(&self) -> usize {
        self.count
    }

    pub fn cached(&self) -> usize {
        self.slots[..self.count].iter().filter(|s| s.is_some()).count()
    }

    fn raw(offset: u32) -> &'static [u8] {
        // Safety: 0x1C00_0000 + オフセットはフラッシュのミラーで、読み出しは常に安全 (slot::read_storage と同じ)
        unsafe { core::slice::from_raw_parts((XIP_NOTRANSLATE_BASE + offset + ICON_HEADER_LEN as u32) as *const u8, ICON_PIXELS * 2) }
    }

    /// Standalone boards have no data partition. Keep the same slot format on SD.
    #[inline(never)]
    pub fn scan_sd(&mut self, sd: &SdVolumeManager) -> Result<(), &'static str> {
        set_fast(sd, true);
        let result = with_deadline(8000, || {
            let volume = sd.open_volume(VolumeIdx(0)).map_err(|_| "SD volume")?;
            let root = volume.open_root_dir().map_err(|_| "SD root")?;
            let file = root.open_file_in_dir(CACHE_FILE, Mode::ReadWriteCreateOrAppend).map_err(|_| "SD cache open")?;
            file.seek_from_start(0).map_err(|_| "SD seek")?;
            let mut buf = [0u8; ICON_SLOT_LEN];
            for slot in &mut self.slots {
                if file.read(&mut buf).map_err(|_| "SD cache read")? != buf.len() {
                    break;
                }
                *slot = IconSlot::decode(&buf).filter(|s| super::store::crc32(&buf[ICON_HEADER_LEN..]) == s.crc);
                if let Some(s) = slot {
                    self.seq = self.seq.max(s.seq.wrapping_add(1));
                }
            }
            self.count = MAX_ICON_SLOTS;
            Ok(())
        });
        set_fast(sd, false);
        result
    }

    pub fn index(&self, key: &str) -> Option<usize> {
        self.slots[..self.count].iter().position(|s| s.as_ref().is_some_and(|s| s.key.as_str() == key))
    }

    pub fn index_hash(&self, hash: u32) -> Option<usize> {
        self.slots[..self.count].iter().position(|s| s.as_ref().is_some_and(|s| fnv1a(s.key.as_bytes()) == hash))
    }

    /// Only one tile's pixels need to be resident at a time.
    #[inline(never)]
    pub fn load<'a>(&self, sd: &SdVolumeManager, i: usize, out: &'a mut [u16; ICON_PIXELS]) -> Option<&'a [u16]> {
        let slot = self.slots.get(i)?.as_ref()?;
        if self.first != 0 {
            out.copy_from_slice(self.pixels(i));
            return Some(out);
        }
        set_fast(sd, true);
        let result = with_deadline(1500, || {
            let volume = sd.open_volume(VolumeIdx(0)).ok()?;
            let root = volume.open_root_dir().ok()?;
            let file = root.open_file_in_dir(CACHE_FILE, Mode::ReadOnly).ok()?;
            file.seek_from_start((i * ICON_SLOT_LEN + ICON_HEADER_LEN) as u32).ok()?;
            let mut buf = [0u8; ICON_PIXELS * 2];
            (file.read(&mut buf).ok()? == buf.len() && slot.pixels_ok(&buf, out)).then_some(())
        });
        set_fast(sd, false);
        result?;
        Some(out)
    }

    fn pixels(&self, i: usize) -> &'static [u16] {
        let offset = self.first + i as u32 * SECTOR + ICON_HEADER_LEN as u32;
        // Safety: 同上。セクタの先頭 + 128 なので 2 バイト境界に揃っている。リトルエンディアンで書いてある
        unsafe { core::slice::from_raw_parts((XIP_NOTRANSLATE_BASE + offset) as *const u16, ICON_PIXELS) }
    }

    pub fn is_failed(&self, key: &str) -> bool {
        self.failed.contains(&fnv1a(key.as_bytes()))
    }

    pub fn mark_failed(&mut self, key: &str) {
        let h = fnv1a(key.as_bytes());
        if !self.failed.contains(&h) && self.failed.push(h).is_err() {
            self.failed.remove(0);
            let _ = self.failed.push(h);
        }
    }

    pub fn clear_failed(&mut self) {
        self.failed.clear();
    }

    /// 今いる人の絵 (`in_use`) を追い出さずに書けるか ([`super::store::has_spare_slot`])
    pub fn has_spare(&self, in_use: impl Fn(&str) -> bool) -> bool {
        self.count > 0 && super::store::has_spare_slot(&self.slots[..self.count], in_use)
    }

    /// アイコンを書く。`in_use` は今いる人のアイコンの鍵か (そのスロットはなるべく残す)。
    /// `buf` は [`ICON_SLOT_LEN`] 以上の作業用
    #[allow(clippy::too_many_arguments)]
    pub fn store(
        &mut self,
        sd: &SdVolumeManager,
        flash: &mut OtaFlash,
        key: &str,
        pixels: &[u16; ICON_PIXELS],
        in_use: impl Fn(&str) -> bool,
        buf: &mut [u8],
    ) -> Result<(), &'static str> {
        if self.count == 0 {
            return Err("no slots");
        }
        let i = pick_slot(&self.slots[..self.count], in_use);
        let offset = self.first + i as u32 * SECTOR;
        let len = IconSlot::encode(key, self.seq, pixels, buf);
        self.slots[i] = None;
        if self.first == 0 {
            with_deadline(4000, || {
                let volume = sd.open_volume(VolumeIdx(0)).map_err(|_| "SD volume")?;
                let root = volume.open_root_dir().map_err(|_| "SD root")?;
                let file = root.open_file_in_dir(CACHE_FILE, Mode::ReadWriteAppend).map_err(|_| "SD open")?;
                file.seek_from_start((i * ICON_SLOT_LEN) as u32).map_err(|_| "SD seek")?;
                file.write(&buf[..len]).map_err(|_| "SD write")?;
                file.close().map_err(|_| "SD close")
            })?;
            self.slots[i] = IconSlot::decode(buf);
            self.seq = self.seq.wrapping_add(1);
            return Ok(());
        }
        flash.blocking_erase(offset, offset + SECTOR).map_err(|_| "erase failed")?;
        flash.blocking_write(offset, &buf[..len]).map_err(|_| "write failed")?;
        let mut head = [0u8; ICON_HEADER_LEN];
        slot::read_storage(offset, &mut head);
        let slot = IconSlot::decode(&head).filter(|s| super::store::crc32(Self::raw(offset)) == s.crc).ok_or("readback mismatch")?;
        self.slots[i] = Some(slot);
        self.seq = self.seq.wrapping_add(1);
        Ok(())
    }
}

impl Default for IconCache {
    fn default() -> Self {
        Self::new()
    }
}

const _: () = assert!(ICON_SLOT_LEN <= SECTOR_SIZE);
