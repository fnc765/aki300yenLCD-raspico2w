//! 電力履歴のフラッシュ記録 (`power_log`、1.0.1〜) を NOR フラッシュの模擬で確かめる。
//! 模擬は NOR の規則を守らない操作 (消していない所への書き込み、範囲の外、揃っていない消去) で panic する。

use crate::power::{self, PowerEnergy, PowerHistory, PowerTrend, SHORT_PER_LONG};
use crate::power_log::{AppendError, Log, LogFlash, RECORD_LEN, RECORDS_PER_SECTOR, Record, Region, SECTOR_LEN, SECTORS, Slot};

/// 実機の区画表 (partition/pico2w-ab.json): 表 8 kB、app-a / app-b 1920 kB、data 236 kB
const DATA_START: u32 = 0x2000 + 2 * 1920 * 1024;
const DATA_SIZE: u32 = 236 * 1024;
const FLASH_SIZE: u32 = 4 * 1024 * 1024;

struct Sim {
    /// data 区画の全体 (記録の範囲の外は 0xA5 のまま変わってはいけない)
    data: Vec<u8>,
    region: Region,
    erases: Vec<u32>,
    writes: usize,
    /// 次の書き込みをこのバイト数で止める (電源断)
    tear_write: Option<usize>,
    /// 次の消去をこのバイト数で止める (電源断)
    tear_erase: Option<usize>,
    /// 消去が途中で止まったとき、届かなかった後半が化ける (false ならそのまま残る)
    tear_garbles: bool,
    /// 電源が落ちた: 次の起動 ([`Sim::boot`]) まで消去も書き込みも届かない
    dead: bool,
    fail_erase: bool,
    fail_write: bool,
    /// 書いたふりをして 1 bit 化けさせる
    flip_write: bool,
}

impl Sim {
    fn new() -> Self {
        let region = Region::in_data_partition(DATA_START, DATA_SIZE, FLASH_SIZE).unwrap();
        Self {
            data: vec![0xA5; DATA_SIZE as usize],
            region,
            erases: Vec::new(),
            writes: 0,
            tear_write: None,
            tear_erase: None,
            tear_garbles: true,
            dead: false,
            fail_erase: false,
            fail_write: false,
            flip_write: false,
        }
    }

    fn at(&self, offset: u32, len: usize) -> core::ops::Range<usize> {
        assert!(offset >= self.region.start() && offset + len as u32 <= self.region.end(), "outside the log region: {offset:#x}+{len}");
        let from = (offset - DATA_START) as usize;
        from..from + len
    }

    fn outside_untouched(&self) -> bool {
        let (a, b) = ((self.region.start() - DATA_START) as usize, (self.region.end() - DATA_START) as usize);
        self.data[..a].iter().chain(&self.data[b..]).all(|&v| v == 0xA5)
    }

    /// 起動: 全部読んで正しい記録を集める
    fn boot(&mut self) -> (Log, Vec<Record>) {
        self.dead = false;
        let mut log = Log::new(self.region);
        let mut records = Vec::new();
        let mut sectors = 0;
        loop {
            sectors += 1;
            if !log.scan_next(self, |r| records.push(*r)) {
                break;
            }
        }
        assert_eq!(sectors, SECTORS);
        assert!(log.scanned());
        (log, records)
    }
}

impl LogFlash for Sim {
    type Error = ();

    fn read(&mut self, offset: u32, buf: &mut [u8]) {
        let range = self.at(offset, buf.len());
        buf.copy_from_slice(&self.data[range]);
    }

    fn erase_sector(&mut self, offset: u32) -> Result<(), ()> {
        assert_eq!(offset % SECTOR_LEN, 0, "unaligned erase");
        let range = self.at(offset, SECTOR_LEN as usize);
        if self.fail_erase || self.dead {
            return Err(());
        }
        self.erases.push((offset - self.region.start()) / SECTOR_LEN);
        match self.tear_erase.take() {
            // 途中で電源が落ちた: 前半だけ消え、残りは化けるかそのまま残る
            Some(n) => {
                let garble = if self.tear_garbles { 0x5a } else { 0 };
                for (i, b) in self.data[range].iter_mut().enumerate() {
                    *b = if i < n { 0xff } else { *b | garble };
                }
                self.dead = true;
            }
            None => self.data[range].fill(0xff),
        }
        Ok(())
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), ()> {
        let range = self.at(offset, data.len());
        if self.fail_write || self.dead {
            return Err(());
        }
        assert!(self.data[range.clone()].iter().all(|&b| b == 0xff), "programming over data at {offset:#x}");
        self.writes += 1;
        let n = match self.tear_write.take() {
            Some(n) => {
                self.dead = true;
                n
            }
            None => data.len(),
        };
        self.data[range.clone()][..n].copy_from_slice(&data[..n]);
        if self.flip_write {
            self.data[range.start + 20] ^= 0x10;
        }
        Ok(())
    }
}

fn short(seed: i32) -> [i32; SHORT_PER_LONG] {
    core::array::from_fn(|i| seed * 100 + i as i32)
}

fn append(log: &mut Log, sim: &mut Sim, n: u32) -> Result<(), AppendError> {
    log.append(sim, 1_798_000_000 + n * 120, n as i32, &short(n as i32))
}

#[test]
fn record_round_trips_and_damage_is_detected() {
    let record = Record { seq: 7, unix_start: 1_798_000_000, long: -12345, short: short(3) };
    let bytes = record.encode();
    assert_eq!(Record::decode(&bytes), Slot::Valid(record));
    assert_eq!(Record::decode(&[0xff; RECORD_LEN]), Slot::Empty);
    assert_eq!(Record::decode(&[0; RECORD_LEN]), Slot::Bad);
    // どの 1 bit が化けても、途中で切れても、正しい記録としては読まない
    for bit in 0..RECORD_LEN * 8 {
        let mut b = bytes;
        b[bit / 8] ^= 1 << (bit % 8);
        assert_eq!(Record::decode(&b), Slot::Bad, "bit {bit}");
    }
    for cut in 1..RECORD_LEN {
        let mut b = [0xff; RECORD_LEN];
        b[..cut].copy_from_slice(&bytes[..cut]);
        assert_eq!(Record::decode(&b), Slot::Bad, "cut {cut}");
    }
    // 値が無い所 (MISSING) もそのまま往復する
    let record = Record { seq: u32::MAX, unix_start: u32::MAX, long: power::MISSING + 1, short: [power::MISSING; SHORT_PER_LONG] };
    assert_eq!(Record::decode(&record.encode()), Slot::Valid(record));
}

#[test]
fn region_stays_inside_the_data_partition_and_off_the_other_records() {
    let region = Region::in_data_partition(DATA_START, DATA_SIZE, FLASH_SIZE).unwrap();
    // 先頭のセクタ (persist の Wi-Fi の写し / 入れない版) と最後のセクタ (VRChat のログイン) には重ならない
    assert_eq!(region.start(), DATA_START + 30 * SECTOR_LEN);
    assert_eq!(region.end(), DATA_START + 58 * SECTOR_LEN);
    assert_eq!(region.end() - region.start(), SECTORS * SECTOR_LEN);
    assert_eq!(region.start() % SECTOR_LEN, 0);
    // A/B のイメージ区画には届かない
    assert!(region.start() >= 0x2000 + 2 * 1920 * 1024);
    // 小さい区画 / 揃っていない区画 / フラッシュからはみ出す区画には置かない
    assert_eq!(Region::in_data_partition(DATA_START, 57 * SECTOR_LEN, FLASH_SIZE), None);
    assert_eq!(Region::in_data_partition(DATA_START + 256, DATA_SIZE, FLASH_SIZE), None);
    assert_eq!(Region::in_data_partition(FLASH_SIZE - 16 * SECTOR_LEN, DATA_SIZE, FLASH_SIZE), None);
    assert_eq!(Region::in_data_partition(u32::MAX - SECTOR_LEN + 1, DATA_SIZE, FLASH_SIZE), None);
    assert_eq!(Region::in_data_partition(0, 0, FLASH_SIZE), None);
}

#[test]
fn log_keeps_more_than_a_day_across_wraps_and_reboots() {
    let mut sim = Sim::new();
    // 最初は別のデータ (0xA5) が入っている: 正しい記録は無く、消してから書く
    let (mut log, records) = sim.boot();
    assert!(records.is_empty());
    assert_eq!(append(&mut log, &mut sim, 0), Ok(()));
    assert_eq!(sim.erases, [0]);
    let per_day = 720;
    let total = 5 * SECTORS * RECORDS_PER_SECTOR + 17;
    for n in 1..total {
        // ときどき再起動する (続きの枠から書く)
        if n % 97 == 0 {
            let (rebooted, records) = sim.boot();
            log = rebooted;
            let newest: Vec<i32> = records.iter().map(|r| r.long).collect();
            let kept = newest.len() as u32;
            assert!(kept >= per_day.min(n) && kept <= SECTORS * RECORDS_PER_SECTOR, "{kept} records at {n}");
            // 残っているのは直近の連続した区間で、欠けも重複も無い
            let mut sorted = newest.clone();
            sorted.sort_unstable();
            assert_eq!(sorted, ((n - kept) as i32..n as i32).collect::<Vec<_>>());
        }
        assert_eq!(append(&mut log, &mut sim, n), Ok(()), "record {n}");
    }
    assert!(sim.outside_untouched());
    // 消去はセクタを使い切るごとに 1 回 (70 分に 1 回)、順番に回る
    assert_eq!(sim.erases.len() as u32, total.div_ceil(RECORDS_PER_SECTOR));
    assert!(sim.erases.windows(2).all(|w| w[1] == (w[0] + 1) % SECTORS));
    let (_, records) = sim.boot();
    let last = records.iter().max_by_key(|r| r.seq).unwrap();
    assert_eq!((last.long, last.short, last.unix_start), (total as i32 - 1, short(total as i32 - 1), 1_798_000_000 + (total - 1) * 120));
}

#[test]
fn power_loss_while_writing_or_erasing_loses_at_most_what_was_in_flight() {
    let mut rng = 0x2545_f491u32;
    let mut next = |below: u32| {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        rng % below
    };
    let mut sim = Sim::new();
    let (mut log, _) = sim.boot();
    let mut written: Vec<u32> = Vec::new();
    let mut n = 0;
    let (mut torn_writes, mut torn_erases) = (0, 0);
    for round in 0..600 {
        for _ in 0..next(60) {
            assert_eq!(append(&mut log, &mut sim, n), Ok(()));
            written.push(n);
            n += 1;
        }
        // 次の 1 件の途中で電源が落ちる: 書き込みの途中 (0 バイト〜全部)、消去が要るならその途中 (化ける / 残る)
        sim.tear_write = Some(next(RECORD_LEN as u32 + 1) as usize);
        sim.tear_erase = Some(next(SECTOR_LEN + 1) as usize);
        sim.tear_garbles = round % 2 == 0;
        let result = append(&mut log, &mut sim, n);
        torn_erases += usize::from(sim.tear_erase.is_none());
        torn_writes += usize::from(sim.tear_write.is_none());
        assert!(sim.dead, "round {round}: the power loss was not injected");
        (sim.tear_write, sim.tear_erase) = (None, None);
        let (rebooted, records) = sim.boot();
        log = rebooted;
        let kept: Vec<u32> = records.iter().map(|r| r.long as u32).collect();
        if kept.contains(&n) {
            // 最後のバイトまで届いていた
            assert_eq!(result, Ok(()));
            written.push(n);
        }
        n += 1;
        // 書き終えていた記録は消えない (輪の長さから、消している最中の 1 セクタと書きかけで捨てた枠を除いた分)
        let window = ((SECTORS - 3) * RECORDS_PER_SECTOR) as usize;
        let lost = written.iter().rev().take(window).filter(|v| !kept.contains(v)).count();
        assert_eq!(lost, 0, "round {round}: lost {lost} finished records");
        // 正しく読めた記録は全部、実際に書いたもの (書きかけ / 消しかけを正しい記録として読まない)
        for record in &records {
            assert!(written.contains(&(record.long as u32)), "round {round}: read a record that was never finished");
            assert_eq!(record.short, short(record.long));
        }
        assert_eq!(kept.len(), { let mut k = kept.clone(); k.sort_unstable(); k.dedup(); k.len() });
    }
    assert!(sim.outside_untouched());
    assert!(written.len() > 15_000 && torn_writes > 400 && torn_erases > 10, "{} {torn_writes} {torn_erases}", written.len());
}

#[test]
fn flash_errors_skip_the_slot_and_stop_after_three_in_a_row() {
    let mut sim = Sim::new();
    let (mut log, _) = sim.boot();
    // まだ読み終えていない記録には書かない
    let mut unread = Log::new(sim.region);
    assert_eq!(append(&mut unread, &mut sim, 0), Err(AppendError::NotReady));
    assert_eq!(append(&mut log, &mut sim, 0), Ok(()));
    // 読み戻しが合わない: その枠は捨てて次の枠に書く
    sim.flip_write = true;
    assert_eq!(append(&mut log, &mut sim, 1), Err(AppendError::Verify));
    sim.flip_write = false;
    assert_eq!(append(&mut log, &mut sim, 1), Ok(()));
    // 書き込みの失敗が 2 回 → 成功で数え直す
    sim.fail_write = true;
    assert_eq!(append(&mut log, &mut sim, 2), Err(AppendError::Write));
    assert_eq!(append(&mut log, &mut sim, 2), Err(AppendError::Write));
    sim.fail_write = false;
    assert_eq!(append(&mut log, &mut sim, 2), Ok(()));
    let (_, records) = sim.boot();
    assert_eq!(records.iter().map(|r| r.long).collect::<Vec<_>>(), [0, 1, 2]);
    assert_eq!(records.iter().map(|r| r.seq).collect::<Vec<_>>(), [1, 3, 6]);
    // 3 回続けて失敗したら、この起動の間はもう書かない (フラッシュを叩き続けない)
    sim.fail_write = true;
    for _ in 0..3 {
        assert_eq!(append(&mut log, &mut sim, 3), Err(AppendError::Write));
    }
    sim.fail_write = false;
    let writes = sim.writes;
    assert_eq!(append(&mut log, &mut sim, 3), Err(AppendError::Disabled));
    assert!(log.disabled());
    assert_eq!(sim.writes, writes);
    // 消去の失敗も同じ
    let mut sim = Sim::new();
    let (mut log, _) = sim.boot();
    sim.fail_erase = true;
    for _ in 0..3 {
        assert_eq!(append(&mut log, &mut sim, 0), Err(AppendError::Erase));
    }
    assert_eq!(append(&mut log, &mut sim, 0), Err(AppendError::Disabled));
    assert_eq!(sim.writes, 0);
    // 次の起動ではまた試す
    sim.fail_erase = false;
    let (mut log, _) = sim.boot();
    assert_eq!(append(&mut log, &mut sim, 0), Ok(()));
}

#[test]
fn a_slot_that_is_not_blank_is_never_programmed() {
    let mut sim = Sim::new();
    let (mut log, _) = sim.boot();
    for n in 0..3 {
        assert_eq!(append(&mut log, &mut sim, n), Ok(()));
    }
    // 読んだ後で、次に書く枠に何かが入った (ありえないが、重ね書きだけはしない): 次のセクタを消して続ける
    let offset = sim.region.start() + 3 * RECORD_LEN as u32;
    let range = sim.at(offset, 4);
    sim.data[range].copy_from_slice(&[1, 2, 3, 4]);
    assert_eq!(append(&mut log, &mut sim, 3), Err(AppendError::NotBlank));
    assert_eq!(append(&mut log, &mut sim, 3), Ok(()));
    assert_eq!(sim.erases, [0, 1]);
    let (mut log, records) = sim.boot();
    assert_eq!(records.len(), 4);
    assert_eq!(append(&mut log, &mut sim, 4), Ok(()));
    assert_eq!(sim.erases, [0, 1]);
}

/// 本体と同じ流れ: 計測 → 終わった区間をフラッシュへ → 電源断 → 起動 → 時刻が分かったら読み戻す
#[test]
fn graph_and_cost_come_back_after_a_power_loss() {
    const UNIX: i64 = 1_798_000_000;
    let mut sim = Sim::new();
    let (mut log, _) = sim.boot();
    let mut history = PowerHistory::new();
    let mut cursor = PowerHistory::log_cursor();
    // 26 時間動かす (輪を 1 周する前後をまたぐ)。昼は 800 W、ほかは 120 W
    let lived = 26 * 3600u64;
    for t in (0..lived).step_by(5) {
        let watts = if (t / 3600) % 24 >= 20 { 800_000 } else { 120_000 };
        history.record(t, Some(watts));
        if let Some((next, s)) = history.next_log_sample(cursor, t) {
            log.append(&mut sim, (UNIX + t as i64 - s.age_secs as i64) as u32, s.long, &s.short).unwrap();
            cursor = next;
        }
    }
    let (mut before_trend, mut before_energy) = (PowerTrend::new(), PowerEnergy::new());
    history.plot(lived - 1, 1440, &mut before_trend);
    history.energy(lived - 1, 3100, &mut before_energy);
    assert!(before_energy.full_day());

    // 電源断 3 分。起動して 30 秒後に時刻が分かる
    let (off, synced) = (180u64, 30u64);
    let unix_now = UNIX + (lived + off + synced) as i64;
    let mut history = PowerHistory::new();
    let mut log = Log::new(sim.region);
    let mut restored = 0;
    while log.scan_next(&mut sim, |r| {
        restored += usize::from(history.restore(synced, unix_now, i64::from(r.unix_start), r.long, &r.short));
    }) {}
    assert!(restored >= 718, "{restored}");
    let (mut trend, mut energy) = (PowerTrend::new(), PowerEnergy::new());
    history.plot(synced, 1440, &mut trend);
    history.energy(synced, 3100, &mut energy);
    // グラフ: 3 分半ずれただけで同じ形 (1 列 = 11 分 15 秒)
    let same = (0..power::TREND_POINTS - 2).filter(|&i| trend.points[i] == before_trend.points[i]).count();
    assert!(same >= power::TREND_POINTS - 8, "{same} of {} columns unchanged", power::TREND_POINTS);
    assert_eq!((trend.min, trend.max), (before_trend.min, before_trend.max));
    // 電気代: 止まっていた時間と、最後に書けなかった 2 分以内だけ減る (埋めない)
    assert!(!energy.full_day());
    let gap = before_energy.measured_secs - energy.measured_secs;
    assert!((off + synced..=off + synced + 240).contains(&u64::from(gap)), "{gap}");
    assert!(energy.deciyen() <= before_energy.deciyen() && energy.deciyen() >= before_energy.deciyen() * 99 / 100);
    // 1 時間のグラフも 5 秒ごとの細かさで戻る
    history.plot(synced, 60, &mut trend);
    assert!(trend.points[..110].iter().all(|&v| v == 1200), "{:?}", &trend.points[..110]);
    // 新しい計測は続きの枠に足され、読み戻した分は書き直さない
    let writes = sim.writes;
    let mut cursor = PowerHistory::log_cursor();
    for t in (synced..synced + 300).step_by(5) {
        history.record(t, Some(50_000));
        if let Some((next, s)) = history.next_log_sample(cursor, t) {
            log.append(&mut sim, (unix_now + (t - synced) as i64 - s.age_secs as i64) as u32, s.long, &s.short).unwrap();
            cursor = next;
        }
    }
    assert_eq!(sim.writes - writes, 2);
    assert!(sim.outside_untouched());
}

#[test]
fn late_sync_drains_live_buckets_once_across_a_write_retry() {
    const BOOT: u32 = 1_798_000_000;
    let mut sim = Sim::new();
    let (mut log, _) = sim.boot();
    log.append(&mut sim, BOOT - 120, 987, &short(987)).unwrap();

    let mut history = PowerHistory::new();
    for t in (0..600).step_by(5) {
        history.record(t, Some(100 * (1 + t / 120) as i64));
    }
    let mut log = Log::new(sim.region);
    while log.scan_next(&mut sim, |r| {
        assert!(history.restore(600, i64::from(BOOT) + 600, i64::from(r.unix_start), r.long, &r.short));
    }) {}

    let mut cursor = PowerHistory::log_cursor();
    sim.fail_write = true;
    for now in 600..606 {
        let (next, sample) = history.next_log_sample(cursor, now).unwrap();
        let start = BOOT + (now - sample.age_secs) as u32;
        let result = log.append(&mut sim, start, sample.long, &sample.short);
        if now == 600 {
            assert_eq!(result, Err(AppendError::Write));
            sim.fail_write = false;
        } else {
            result.unwrap();
            cursor = next;
        }
    }
    assert!(history.next_log_sample(cursor, 606).is_none());
    let (_, records) = sim.boot();
    assert_eq!(records.len(), 6);
    assert_eq!(records[0].unix_start, BOOT - 120);
    for (i, r) in records[1..].iter().enumerate() {
        assert_eq!(r.unix_start, BOOT + i as u32 * 120);
        assert_eq!(r.long, i as i32 + 1);
        assert_eq!(r.short, [r.long; SHORT_PER_LONG]);
    }
}
