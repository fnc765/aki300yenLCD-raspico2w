//! 電力履歴のフラッシュ記録 (1.0.1〜、純粋、ホストでテストする)
//!
//! 電力のグラフと電気代 (`power::PowerHistory`) は RAM だけにあり、電源が落ちると消えていた。
//! 終わった 2 分の区間を 1 件ずつ data 区画に追記し、次の起動で時刻が分かったら読み戻す。
//!
//! # なぜ SD ではなくフラッシュか
//!
//! 書くのは「電源が落ちる直前まで」なので、書いている最中に電源が落ちることを前提にする。
//! FAT はそれに耐えない (ルートディレクトリや FAT のセクタが壊れると `wifi.txt` / `ticker.txt` を巻き込み、
//! Wi-Fi につながらない = OTA に届かない機体になる)。フラッシュの追記なら壊れるのは書きかけの 1 件だけで、
//! CRC で捨てられる。SD が無くても残る。
//!
//! # 形
//!
//! data 区画 (236 kB、4 kB セクタ × 59) の使い方は `vrc::store` の表のとおり: 先頭は `persist` の記録、
//! 最後は VRChat のログイン。電力の記録は [`FIRST_SECTOR`] から [`SECTORS`] 個 (どちらにも重ならない。
//! `vrc_friends` のアイコンのキャッシュとは重なるが、同じ機体で両方を使うと互いに消し合うだけで壊れない。
//! どちらも CRC で確かめてから使う)。
//!
//! 1 セクタに [`RECORD_LEN`] バイトの記録を [`RECORDS_PER_SECTOR`] 件 (70 分ぶん)、全体で約 32 時間ぶんの輪。
//! 記録は通し番号 (`seq`) を持ち、一番新しい番号の次へ書く。セクタを使い切ったら次のセクタを消して進む
//! (消すのは 70 分に 1 回、1 セクタあたり約 33 時間に 1 回 = 10 万回の寿命に対して数百年)。
//!
//! 壊れ方と扱い:
//! - 書きかけの記録 (CRC が合わない): 捨てる。その枠は飛ばして次の枠に書く (書いた上に重ね書きしない)
//! - 消しかけのセクタ: 中身は全部捨てられ、次に入るときにもう一度消す
//! - 消去 / 書き込み / 読み戻しの失敗が [`MAX_FAILURES`] 回続いたら、その起動の間は書かない

use super::power::SHORT_PER_LONG;

pub const SECTOR_LEN: u32 = 4096;
/// data 区画の中の最初のセクタ
pub const FIRST_SECTOR: u32 = 30;
pub const SECTORS: u32 = 28;
pub const RECORD_LEN: usize = 16 + 4 * SHORT_PER_LONG + 4;
pub const RECORDS_PER_SECTOR: u32 = SECTOR_LEN / RECORD_LEN as u32;
pub const MAX_FAILURES: u8 = 3;
const MAGIC: [u8; 2] = *b"PL";
const VERSION: u8 = 1;
const _: () = assert!(RECORD_LEN == 116 && RECORDS_PER_SECTOR == 35);
// 輪は 24 時間 + 消している最中の 1 セクタぶんより長い
const _: () = assert!((SECTORS - 1) * RECORDS_PER_SECTOR * 120 >= 86_400 + 3600);

/// 終わった 2 分の区間 1 つ
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    pub seq: u32,
    /// 区間の始まり (UTC の UNIX 秒)
    pub unix_start: u32,
    /// 2 分の平均 (0.1 W)
    pub long: i32,
    /// 同じ 2 分の 5 秒ごとの平均 (古い順、無いところは `power::MISSING`)
    pub short: [i32; SHORT_PER_LONG],
}

/// 記録の枠 1 つの中身
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// 消したまま (全部 0xFF)
    Empty,
    Valid(Record),
    /// 書きかけ / 別のデータ
    Bad,
}

impl Record {
    pub fn encode(&self) -> [u8; RECORD_LEN] {
        let mut out = [0u8; RECORD_LEN];
        out[..2].copy_from_slice(&MAGIC);
        out[2] = VERSION;
        out[4..8].copy_from_slice(&self.seq.to_le_bytes());
        out[8..12].copy_from_slice(&self.unix_start.to_le_bytes());
        out[12..16].copy_from_slice(&self.long.to_le_bytes());
        let (chunks, _) = out[16..RECORD_LEN - 4].as_chunks_mut::<4>();
        for (chunk, value) in chunks.iter_mut().zip(self.short) {
            chunk.copy_from_slice(&value.to_le_bytes());
        }
        let crc = crc32(&out[..RECORD_LEN - 4]);
        out[RECORD_LEN - 4..].copy_from_slice(&crc.to_le_bytes());
        out
    }

    pub fn decode(bytes: &[u8; RECORD_LEN]) -> Slot {
        if bytes.iter().all(|&b| b == 0xff) {
            return Slot::Empty;
        }
        let word = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        if bytes[..2] != MAGIC || bytes[2] != VERSION || bytes[3] != 0 || word(RECORD_LEN - 4) != crc32(&bytes[..RECORD_LEN - 4]) {
            return Slot::Bad;
        }
        let mut short = [0; SHORT_PER_LONG];
        for (i, value) in short.iter_mut().enumerate() {
            *value = word(16 + 4 * i) as i32;
        }
        Slot::Valid(Record { seq: word(4), unix_start: word(8), long: word(12) as i32, short })
    }
}

/// CRC-32 (IEEE、zlib と同じ。`boot_policy::crc32` と同じ計算)
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { crc >> 1 ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// フラッシュの操作 (本体は `OtaFlash`、ホストのテストは NOR の規則を確かめる模擬)。オフセットはストレージの先頭から
pub trait LogFlash {
    type Error;

    fn read(&mut self, offset: u32, buf: &mut [u8]);
    /// `offset` から 1 セクタ ([`SECTOR_LEN`]) を消す
    fn erase_sector(&mut self, offset: u32) -> Result<(), Self::Error>;
    /// 消してある所へ書く (ページの境目をまたいでよい)
    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Self::Error>;
}

/// 記録を置く範囲 (ストレージのオフセット)。この外は読みも書きもしない
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    start: u32,
}

impl Region {
    /// data 区画 (`data_start` から `data_size` バイト) の中の範囲。区画が小さい / セクタに揃っていない /
    /// フラッシュ (`flash_size`) からはみ出すなら None (記録しない)
    pub fn in_data_partition(data_start: u32, data_size: u32, flash_size: u32) -> Option<Self> {
        let first = FIRST_SECTOR * SECTOR_LEN;
        let end = first + SECTORS * SECTOR_LEN;
        let fits = data_start.is_multiple_of(SECTOR_LEN) && data_size >= end && data_start.checked_add(end).is_some_and(|e| e <= flash_size);
        fits.then(|| Self { start: data_start + first })
    }

    pub const fn start(&self) -> u32 {
        self.start
    }

    pub const fn end(&self) -> u32 {
        self.start + SECTORS * SECTOR_LEN
    }

    fn sector(&self, sector: u32) -> u32 {
        self.start + (sector % SECTORS) * SECTOR_LEN
    }

    fn slot(&self, sector: u32, slot: u32) -> u32 {
        self.sector(sector) + (slot % RECORDS_PER_SECTOR) * RECORD_LEN as u32
    }
}

/// 次に書く場所
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Head {
    sector: u32,
    slot: u32,
    seq: u32,
    /// 書く前にこのセクタを消す
    erase: bool,
}

impl Head {
    fn next_sector(self) -> Self {
        Self { sector: (self.sector + 1) % SECTORS, slot: 0, erase: true, ..self }
    }

    fn next_slot(self) -> Self {
        if self.slot + 1 >= RECORDS_PER_SECTOR { self.next_sector() } else { Self { slot: self.slot + 1, ..self } }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// まだ全部は読んでいない (これまでで一番新しい記録の通し番号とセクタ)
    Scanning { next: u32, newest: Option<(u32, u32)> },
    Ready(Head),
    /// 失敗が続いた: この起動の間は書かない
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppendError {
    /// まだ読み終えていない (読み戻す前に書くと、どこが一番新しいか分からない)
    NotReady,
    /// 失敗が続いて止めた
    Disabled,
    Erase,
    /// 書く枠が消えていなかった (次のセクタへ進んだ)
    NotBlank,
    Write,
    /// 読み戻しが合わない
    Verify,
}

impl AppendError {
    pub fn label(self) -> &'static str {
        match self {
            Self::NotReady => "not ready",
            Self::Disabled => "disabled",
            Self::Erase => "erase failed",
            Self::NotBlank => "slot not blank",
            Self::Write => "write failed",
            Self::Verify => "readback mismatch",
        }
    }
}

/// 電力履歴の記録。起動後に [`scan_next`](Log::scan_next) で全セクタを 1 回読み (読み戻しを兼ねる)、
/// それから [`append`](Log::append) で 1 件ずつ足す
pub struct Log {
    region: Region,
    state: State,
    failures: u8,
}

impl Log {
    pub const fn new(region: Region) -> Self {
        Self { region, state: State::Scanning { next: 0, newest: None }, failures: 0 }
    }

    pub const fn region(&self) -> Region {
        self.region
    }

    /// 全セクタを読み終えた (書ける、または失敗で止めた)
    pub const fn scanned(&self) -> bool {
        !matches!(self.state, State::Scanning { .. })
    }

    pub const fn disabled(&self) -> bool {
        matches!(self.state, State::Failed)
    }

    /// 次のセクタを 1 つ読み、正しい記録を `each` に渡す。全部読み終えたら false
    /// (1 回に 1 セクタ = 35 件の CRC: 呼び出し側が間に他のタスクへ譲れる)
    pub fn scan_next(&mut self, flash: &mut impl LogFlash, mut each: impl FnMut(&Record)) -> bool {
        let State::Scanning { next, mut newest } = self.state else {
            return false;
        };
        let mut buf = [0u8; RECORD_LEN];
        for slot in 0..RECORDS_PER_SECTOR {
            flash.read(self.region.slot(next, slot), &mut buf);
            if let Slot::Valid(record) = Record::decode(&buf) {
                if newest.is_none_or(|(seq, _)| record.seq >= seq) {
                    newest = Some((record.seq, next));
                }
                each(&record);
            }
        }
        if next + 1 < SECTORS {
            self.state = State::Scanning { next: next + 1, newest };
            return true;
        }
        self.state = State::Ready(match newest {
            // 何も無い: 先頭から (消してから書く)
            None => Head { sector: 0, slot: 0, seq: 1, erase: true },
            Some((seq, sector)) => {
                // 一番新しい記録のあるセクタの、最後に使った枠の次 (書きかけの枠は使わない)
                let mut used = 0;
                for slot in 0..RECORDS_PER_SECTOR {
                    flash.read(self.region.slot(sector, slot), &mut buf);
                    if Record::decode(&buf) != Slot::Empty {
                        used = slot + 1;
                    }
                }
                let head = Head { sector, slot: used, seq: seq.wrapping_add(1), erase: false };
                if used >= RECORDS_PER_SECTOR { head.next_sector() } else { head }
            }
        });
        false
    }

    /// 記録を 1 件足す (必要ならセクタを 1 つ消す。消去は割り込み禁止で 50〜400 ms)。
    /// 失敗しても次の呼び出しは別の枠を使う。呼び出し側は Err のとき同じ区間をもう一度渡してよい
    pub fn append(&mut self, flash: &mut impl LogFlash, unix_start: u32, long: i32, short: &[i32; SHORT_PER_LONG]) -> Result<(), AppendError> {
        let mut head = match self.state {
            State::Ready(head) => head,
            State::Scanning { .. } => return Err(AppendError::NotReady),
            State::Failed => return Err(AppendError::Disabled),
        };
        if head.erase {
            if flash.erase_sector(self.region.sector(head.sector)).is_err() {
                return Err(self.fail(head, AppendError::Erase));
            }
            head.erase = false;
            self.state = State::Ready(head);
        }
        let offset = self.region.slot(head.sector, head.slot);
        let mut back = [0u8; RECORD_LEN];
        flash.read(offset, &mut back);
        if back.iter().any(|&b| b != 0xff) {
            return Err(self.fail(head.next_sector(), AppendError::NotBlank));
        }
        let bytes = Record { seq: head.seq, unix_start, long, short: *short }.encode();
        // ここから先は枠が汚れたとみなして、成否にかかわらず次の枠へ進む
        let next = Head { seq: head.seq.wrapping_add(1), ..head.next_slot() };
        if flash.write(offset, &bytes).is_err() {
            return Err(self.fail(next, AppendError::Write));
        }
        flash.read(offset, &mut back);
        if back != bytes {
            return Err(self.fail(next, AppendError::Verify));
        }
        self.failures = 0;
        self.state = State::Ready(next);
        Ok(())
    }

    fn fail(&mut self, head: Head, error: AppendError) -> AppendError {
        self.failures += 1;
        self.state = if self.failures >= MAX_FAILURES { State::Failed } else { State::Ready(head) };
        error
    }
}
