//! Matter power configuration and sample freshness, independent of hardware.
use core::fmt::Write as _;
use heapless::String;

pub const CONFIG_MAX: usize = 256;
pub const STALE_MS: u32 = 15_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerDisplay { Normal, Large, Graph, Cost }

impl PowerDisplay {
    pub fn parse(value: &str) -> Option<Self> {
        if value.eq_ignore_ascii_case("normal") { Some(Self::Normal) }
        else if value.eq_ignore_ascii_case("large") { Some(Self::Large) }
        else if value.eq_ignore_ascii_case("graph") { Some(Self::Graph) }
        else if value.eq_ignore_ascii_case("cost") { Some(Self::Cost) }
        else { None }
    }
    pub const fn name(self) -> &'static str {
        match self { Self::Normal => "normal", Self::Large => "large", Self::Graph => "graph", Self::Cost => "cost" }
    }
}

pub const HISTORY_RANGES: [u16; 6] = [1, 5, 30, 60, 360, 1440];
pub const TREND_POINTS: usize = 128;
/// Reserved marker. All valid samples, including zero and negative power, differ from it.
pub const MISSING: i32 = i32::MIN;
const HISTORY_SLOTS: usize = 721;
const SHORT_STEP: u64 = 5;
const LONG_STEP: u64 = 120;
/// 5-second buckets in one 2-minute bucket (one flash log record, `power_log`).
pub const SHORT_PER_LONG: usize = (LONG_STEP / SHORT_STEP) as usize;
/// Bucket time is uptime plus this, so samples restored from before this boot keep non-negative
/// buckets. A multiple of both steps: the bucket boundaries stay where uptime alone puts them.
const HISTORY_BASE_SECS: u64 = 2 * 86_400;
const _: () = assert!(HISTORY_BASE_SECS.is_multiple_of(LONG_STEP) && LONG_STEP.is_multiple_of(SHORT_STEP));
const _: () = assert!(HISTORY_BASE_SECS >= HISTORY_SLOTS as u64 * LONG_STEP);

pub fn range_label(minutes: u16) -> &'static str {
    match minutes { 1 => "1m", 30 => "30m", 60 => "1h", 360 => "6h", 1440 => "24h", _ => "5m" }
}

/// Fixed RAM, deciwatt averages: 5-second buckets for one hour and 2-minute buckets for one day.
/// Uptime timestamps keep history independent of NTP adjustments and the millisecond counter wrap.
/// Finished 2-minute buckets go to the flash log ([`PowerHistory::next_log_sample`]) and come back
/// after a power loss ([`PowerHistory::restore`]), placed by wall-clock age.
pub struct PowerHistory { short: HistoryRing, long: HistoryRing }

/// One finished 2-minute bucket, ready for the flash log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogSample {
    /// Seconds from the start of the bucket to now.
    pub age_secs: u64,
    pub long: i32,
    /// The same two minutes in 5-second buckets, oldest first ([`MISSING`] where there was no reading
    /// or the bucket is older than the one-hour ring).
    pub short: [i32; SHORT_PER_LONG],
}

struct HistoryRing {
    values: [i32; HISTORY_SLOTS],
    bucket: Option<u64>,
    sum: i64,
    count: u32,
}

impl HistoryRing {
    const fn new() -> Self {
        Self { values: [MISSING; HISTORY_SLOTS], bucket: None, sum: 0, count: 0 }
    }
    fn advance(&mut self, bucket: u64) {
        if let Some(old) = self.bucket {
            if bucket <= old { return; }
            if bucket - old >= HISTORY_SLOTS as u64 {
                self.values.fill(MISSING);
            } else {
                for b in old + 1..=bucket { self.values[b as usize % HISTORY_SLOTS] = MISSING; }
            }
        }
        self.bucket = Some(bucket);
        self.sum = 0;
        self.count = 0;
    }
    fn record(&mut self, bucket: u64, value: Option<i32>) {
        if self.bucket.is_some_and(|old| bucket < old) { return; }
        self.advance(bucket);
        if let Some(value) = value.filter(|_| self.count < u32::MAX) {
            self.sum += i64::from(value);
            self.count += 1;
            self.values[bucket as usize % HISTORY_SLOTS] = (self.sum / i64::from(self.count)) as i32;
        }
    }
    fn get(&self, bucket: i64) -> i32 {
        let Some(latest) = self.bucket else { return MISSING; };
        if bucket < 0 || bucket as u64 > latest || latest - bucket as u64 >= HISTORY_SLOTS as u64 {
            MISSING
        } else { self.values[bucket as usize % HISTORY_SLOTS] }
    }
    /// Put back a value from the flash log. Only into an empty bucket older than the current one
    /// and still inside the ring: readings of this boot always win.
    fn restore(&mut self, bucket: i64, value: i32) -> bool {
        let Some(latest) = self.bucket else { return false; };
        if value == MISSING || bucket < 0 || bucket as u64 >= latest || latest - bucket as u64 >= HISTORY_SLOTS as u64 {
            return false;
        }
        let slot = &mut self.values[bucket as usize % HISTORY_SLOTS];
        if *slot != MISSING { return false; }
        *slot = value;
        true
    }
}

#[derive(Debug)]
pub struct PowerTrend {
    pub points: [i32; TREND_POINTS],
    /// A partially missing column can show an average dot, but never connect a line across the gap.
    pub complete: [bool; TREND_POINTS],
    /// Vertical bounds in 0.1 W units; always include zero and have a nonzero span.
    pub min: i32,
    pub max: i32,
    pub minutes: u16,
    pub has_data: bool,
}

impl PowerTrend {
    pub const fn new() -> Self {
        Self { points: [MISSING; TREND_POINTS], complete: [false; TREND_POINTS], min: 0, max: 10, minutes: 5, has_data: false }
    }
}

/// Electricity cost window: the last 24 hours of the 2-minute ring.
pub const ENERGY_WINDOW_SECS: u64 = 86_400;
/// Default unit price, 31 yen/kWh (the household estimate used for appliance labels in Japan), in 0.01 yen.
pub const DEFAULT_PRICE_CENTIYEN: u32 = 3100;
/// `power_price=` accepts 0.01 ..= 999.99 yen/kWh.
pub const PRICE_MAX_CENTIYEN: u32 = 99_999;

/// Energy of the measured part of the last 24 hours. Missing buckets (before boot, read failures)
/// are not counted and not filled in; `measured_secs` says how much time the total covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerEnergy {
    /// 0.1 W x seconds (36,000 per Wh)
    pub deciwatt_secs: i64,
    pub measured_secs: u32,
    pub price_centiyen: u32,
}

impl PowerEnergy {
    pub const fn new() -> Self {
        Self { deciwatt_secs: 0, measured_secs: 0, price_centiyen: DEFAULT_PRICE_CENTIYEN }
    }
    pub const fn has_data(&self) -> bool { self.measured_secs > 0 }
    pub const fn full_day(&self) -> bool { self.measured_secs as u64 >= ENERGY_WINDOW_SECS }
    /// Cost in 0.1 yen, rounded half away from zero.
    pub fn deciyen(&self) -> i64 {
        // yen = Wh / 1000 * price; Wh = dW*s / 36,000; price = centiyen / 100.
        div_round(i128::from(self.deciwatt_secs) * i128::from(self.price_centiyen), 360_000_000)
    }
    /// `82.4` below 1,000 yen, whole yen above (the large digits have no thousands separator).
    pub fn cost_text(&self) -> String<24> {
        let deciyen = self.deciyen();
        if deciyen.unsigned_abs() < 10_000 { fixed(i128::from(deciyen), 1) }
        else { fixed(div_round(i128::from(deciyen), 10).into(), 0) }
    }
    /// `2.648 kWh`, `12.34 kWh`, `123.4 kWh`
    pub fn kwh_text(&self) -> String<24> {
        let wh = div_round(i128::from(self.deciwatt_secs), 36_000);
        let mut text = if wh.unsigned_abs() < 10_000 { fixed(i128::from(wh), 3) }
            else if wh.unsigned_abs() < 100_000 { fixed(div_round(i128::from(self.deciwatt_secs), 360_000).into(), 2) }
            else { fixed(div_round(i128::from(self.deciwatt_secs), 3_600_000).into(), 1) };
        let _ = text.push_str(" kWh");
        text
    }
}

impl Default for PowerEnergy { fn default() -> Self { Self::new() } }

fn div_round(value: i128, by: i128) -> i64 {
    let q = (value.abs() + by / 2) / by;
    let q = if value < 0 { -q } else { q };
    q.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

/// Fixed-point `value / 10^decimals` with a sign only when the shown value is nonzero.
fn fixed(value: i128, decimals: u32) -> String<24> {
    let mut text = String::new();
    let scale = 10u128.pow(decimals);
    let magnitude = value.unsigned_abs();
    if value < 0 { let _ = text.push('-'); }
    let _ = write!(text, "{}", magnitude / scale);
    if decimals > 0 { let _ = write!(text, ".{:0width$}", magnitude % scale, width = decimals as usize); }
    text
}

/// `31`, `29.84`, `31.5` (yen/kWh) -> 0.01 yen. Up to two decimals, 0.01 ..= 999.99.
pub fn parse_price(text: &str) -> Option<u32> {
    let (whole, frac) = match text.split_once('.') { Some((w, f)) => (w, f), None => (text, "") };
    if whole.is_empty() || whole.len() > 3 || frac.len() > 2 || (text.contains('.') && frac.is_empty())
        || !whole.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut value: u32 = whole.parse().ok()?;
    value *= 100;
    if !frac.is_empty() {
        let f: u32 = frac.parse().ok()?;
        value += if frac.len() == 1 { f * 10 } else { f };
    }
    (1..=PRICE_MAX_CENTIYEN).contains(&value).then_some(value)
}

/// The shortest form `parse_price` reads back: `31`, `31.5`, `29.84`.
pub fn price_text(centiyen: u32) -> String<16> {
    let mut text = String::new();
    let (whole, frac) = (centiyen / 100, centiyen % 100);
    let _ = match frac {
        0 => write!(text, "{whole}"),
        f if f % 10 == 0 => write!(text, "{whole}.{}", f / 10),
        f => write!(text, "{whole}.{f:02}"),
    };
    text
}

impl PowerHistory {
    pub const fn new() -> Self { Self { short: HistoryRing::new(), long: HistoryRing::new() } }
    /// `now_secs` is uptime here and in every other method.
    pub fn record(&mut self, now_secs: u64, milliwatts: Option<i64>) {
        let now = now_secs + HISTORY_BASE_SECS;
        let value = milliwatts.map(|v| (v / 100).clamp(i64::from(i32::MIN) + 1, i64::from(i32::MAX)) as i32);
        self.short.record(now / SHORT_STEP, value);
        self.long.record(now / LONG_STEP, value);
    }
    /// Rebuild only on new readings, settings changes, or a five-second timer, never every frame.
    pub fn plot(&mut self, now_secs: u64, minutes: u16, out: &mut PowerTrend) {
        let now = now_secs + HISTORY_BASE_SECS;
        let minutes = if HISTORY_RANGES.contains(&minutes) { minutes } else { 5 };
        let (ring, step) = if minutes <= 60 { (&mut self.short, SHORT_STEP as i64) } else { (&mut self.long, LONG_STEP as i64) };
        ring.advance(now / step as u64);
        out.minutes = minutes;
        out.min = 0;
        out.max = 0;
        out.has_data = false;
        let span = i64::from(minutes) * 60;
        let end = now as i64 + 1;
        for (i, point) in out.points.iter_mut().enumerate() {
            let a = end - span + i as i64 * span / TREND_POINTS as i64;
            let b = end - span + (i + 1) as i64 * span / TREND_POINTS as i64 - 1;
            let first = a.div_euclid(step);
            let last = b.max(a).div_euclid(step);
            let mut sum = 0i64;
            let mut count = 0i64;
            let mut missing = false;
            for bucket in first..=last {
                let v = ring.get(bucket);
                if v == MISSING { missing = true; continue; }
                sum += i64::from(v);
                count += 1;
            }
            out.complete[i] = !missing && count > 0;
            *point = if count == 0 { MISSING } else { (sum / count) as i32 };
            if *point != MISSING {
                out.has_data = true;
                out.min = out.min.min(*point);
                out.max = out.max.max(*point);
            }
        }
        if out.min == out.max { out.max = out.min.saturating_add(10); }
    }
    /// Integrate the 2-minute averages over the last 24 hours. Each average stands for its whole
    /// bucket (the current one up to now). Cheap enough to rebuild every five seconds.
    pub fn energy(&mut self, now_secs: u64, price_centiyen: u32, out: &mut PowerEnergy) {
        let now = now_secs + HISTORY_BASE_SECS;
        self.long.advance(now / LONG_STEP);
        let end = now + 1;
        let start = end.saturating_sub(ENERGY_WINDOW_SECS);
        let mut total = 0i64;
        let mut measured = 0u64;
        for bucket in start / LONG_STEP..=now / LONG_STEP {
            let value = self.long.get(bucket as i64);
            if value == MISSING { continue; }
            let secs = ((bucket + 1) * LONG_STEP).min(end) - (bucket * LONG_STEP).max(start);
            total += i64::from(value) * secs as i64;
            measured += secs;
        }
        *out = PowerEnergy { deciwatt_secs: total, measured_secs: measured as u32, price_centiyen };
    }
    /// Where [`next_log_sample`](Self::next_log_sample) starts after boot: nothing older belongs to this boot.
    pub const fn log_cursor() -> u64 { HISTORY_BASE_SECS / LONG_STEP }
    /// The oldest finished 2-minute bucket with data at or after `cursor`, and the cursor after it.
    /// `None`: nothing to save yet. Buckets without readings are skipped, never saved as zero.
    pub fn next_log_sample(&self, cursor: u64, now_secs: u64) -> Option<(u64, LogSample)> {
        let now = now_secs + HISTORY_BASE_SECS;
        let current = now / LONG_STEP;
        let first = cursor.max(current.saturating_sub(HISTORY_SLOTS as u64 - 1));
        for bucket in first..current {
            let long = self.long.get(bucket as i64);
            if long == MISSING { continue; }
            let mut short = [MISSING; SHORT_PER_LONG];
            for (i, value) in short.iter_mut().enumerate() {
                *value = self.short.get((bucket * SHORT_PER_LONG as u64 + i as u64) as i64);
            }
            return Some((bucket + 1, LogSample { age_secs: now - bucket * LONG_STEP, long, short }));
        }
        None
    }
    /// Put one flash log record back. `unix_start` is the wall-clock start of its two minutes,
    /// `unix_now` the wall clock at uptime `now_secs`: the record lands where its age puts it, so the
    /// time the device was off stays empty. Bucket boundaries of the earlier boot differ, so a value
    /// moves by up to half a bucket. Records from this boot, the future, or older than the rings are
    /// ignored. Returns whether anything was restored.
    pub fn restore(&mut self, now_secs: u64, unix_now: i64, unix_start: i64, long: i32, short: &[i32; SHORT_PER_LONG]) -> bool {
        let now = now_secs + HISTORY_BASE_SECS;
        self.short.advance(now / SHORT_STEP);
        self.long.advance(now / LONG_STEP);
        let Some(age) = unix_now.checked_sub(unix_start).filter(|age| (0..=2 * ENERGY_WINDOW_SECS as i64).contains(age)) else {
            return false;
        };
        // The start of the record on this boot's time axis; everything from boot on is this boot's own.
        let start = now as i64 - age;
        let boot = HISTORY_BASE_SECS as i64;
        let mut restored = false;
        let bucket = (start + LONG_STEP as i64 / 2).div_euclid(LONG_STEP as i64);
        if (bucket + 1) * LONG_STEP as i64 <= boot {
            restored |= self.long.restore(bucket, long);
        }
        for (i, &value) in short.iter().enumerate() {
            let at = start + (i as u64 * SHORT_STEP) as i64;
            let bucket = (at + SHORT_STEP as i64 / 2).div_euclid(SHORT_STEP as i64);
            if (bucket + 1) * SHORT_STEP as i64 <= boot {
                restored |= self.short.restore(bucket, value);
            }
        }
        restored
    }
}

impl Default for PowerHistory { fn default() -> Self { Self::new() } }
impl Default for PowerTrend { fn default() -> Self { Self::new() } }

/// Private controller identity. Intentionally does not implement Debug.
#[derive(Clone, Copy)]
pub struct PowerConfig {
    pub seed: [u8; 32],
    pub device_node: u64,
}

impl PowerConfig {
    pub fn parse(bytes: &[u8]) -> Result<Self, &'static str> {
        let text = core::str::from_utf8(bytes).map_err(|_| "MATTER.TXT: not UTF-8")?;
        let mut seed = None;
        let mut device_node = 0x110;
        for line in text.trim_start_matches('\u{feff}').lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let (key, value) = line.split_once('=').ok_or("MATTER.TXT: expected key=value")?;
            match key.trim() {
                "controller_seed" => {
                    if seed.is_some() {
                        return Err("MATTER.TXT: duplicate seed");
                    }
                    let value = value.trim().as_bytes();
                    if value.len() != 64 {
                        return Err("MATTER.TXT: seed needs 64 hex digits");
                    }
                    let mut parsed = [0; 32];
                    for (out, pair) in parsed.iter_mut().zip(value.chunks_exact(2)) {
                        let digit = |b: u8| -> Result<u8, &'static str> {
                            match b {
                                b'0'..=b'9' => Ok(b - b'0'),
                                b'a'..=b'f' => Ok(b - b'a' + 10),
                                b'A'..=b'F' => Ok(b - b'A' + 10),
                                _ => Err("MATTER.TXT: seed is not hex"),
                            }
                        };
                        *out = digit(pair[0])? * 16 + digit(pair[1])?;
                    }
                    if parsed == [0; 32] {
                        return Err("MATTER.TXT: empty identity");
                    }
                    seed = Some(parsed);
                }
                "device_node" => {
                    let value = value.trim();
                    device_node = if let Some(hex) = value.strip_prefix("0x") { u64::from_str_radix(hex, 16) } else { value.parse() }
                        .map_err(|_| "MATTER.TXT: bad node id")?;
                    if device_node == 0 || device_node > 0xffff_ffef_ffff_ffff {
                        return Err("MATTER.TXT: bad node id");
                    }
                }
                _ => return Err("MATTER.TXT: unknown key"),
            }
        }
        Ok(Self { seed: seed.ok_or("MATTER.TXT: seed missing")?, device_node })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerStatus {
    Disabled,
    Waiting,
    Fresh,
    Stale,
    Unavailable,
    Unsupported,
    ConfigError,
}

#[derive(Clone, Copy, Debug)]
pub struct PowerView {
    pub milliwatts: Option<i64>,
    pub status: PowerStatus,
    pub age_secs: u32,
}

#[derive(Clone, Copy)]
pub struct PowerState {
    pub status: PowerStatus,
    sample: Option<(i64, u32)>,
}

impl PowerState {
    pub const fn new(status: PowerStatus) -> Self {
        Self { status, sample: None }
    }
    pub fn received(&mut self, value: Option<i64>, now_ms: u32) {
        self.sample = value.map(|v| (v, now_ms));
        self.status = if value.is_some() { PowerStatus::Fresh } else { PowerStatus::Unavailable };
    }
    pub fn failed(&mut self) {
        self.status = if self.sample.is_some() { PowerStatus::Stale } else { PowerStatus::Waiting };
    }
    pub fn view(&self, now_ms: u32) -> PowerView {
        let age = self.sample.map(|(_, at)| now_ms.wrapping_sub(at)).unwrap_or(0);
        let status = if self.status == PowerStatus::Fresh && age > STALE_MS { PowerStatus::Stale } else { self.status };
        PowerView { milliwatts: self.sample.map(|(v, _)| v), status, age_secs: age / 1000 }
    }
}

/// One decimal place, rounded to nearest 0.1 W, including negative and i64::MIN.
pub fn watts(value: i64) -> String<32> {
    let mut text = String::new();
    let tenths = (value.unsigned_abs() + 50) / 100;
    let sign = if value < 0 && tenths != 0 { "-" } else { "" };
    let _ = write!(text, "{sign}{}.{:01} W", tenths / 10, tenths % 10);
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The 5-second bucket of uptime 0.
    const S0: i64 = (HISTORY_BASE_SECS / SHORT_STEP) as i64;
    #[test]
    fn history_averages_zero_signed_samples_and_never_invents_missing_power() {
        let mut h = PowerHistory::new();
        h.record(0, Some(0));
        h.record(1, Some(1000));
        assert_eq!(h.short.get(S0), 5);
        h.record(5, None);
        assert_eq!(h.short.get(S0 + 1), MISSING);
        h.record(10, Some(-500));
        assert_eq!(h.short.get(S0 + 2), -5);
        h.record(15, Some(i64::MIN));
        assert_ne!(h.short.get(S0 + 3), MISSING);
        h.record(20, Some(i64::MAX));
        assert_eq!(h.short.get(S0 + 4), i32::MAX);
        assert!(core::mem::size_of::<PowerHistory>() < 6000);
    }
    #[test]
    fn history_retains_one_day_and_expires_short_samples_without_timestamp_wrap() {
        let mut h = PowerHistory::new();
        let start = u64::from(u32::MAX) / 1000 - 10;
        for t in (start..=start + 86400).step_by(5) { h.record(t, Some(343300)); }
        assert_eq!(h.short.get(S0 + (start / 5) as i64), MISSING);
        let mut trend = PowerTrend::new();
        for minutes in HISTORY_RANGES {
            h.plot(start + 86400, minutes, &mut trend);
            assert!(trend.has_data);
            assert_eq!(trend.minutes, minutes);
            assert!(trend.points.iter().filter(|&&v| v != MISSING).all(|&v| v == 3433));
        }
        h.plot(start + 2 * 86400 + 120, 1440, &mut trend);
        assert!(!trend.has_data);
    }
    #[test]
    fn plot_keeps_missing_gaps_and_shows_partial_startup_in_a_24_hour_window() {
        let mut h = PowerHistory::new();
        let mut trend = PowerTrend::new();
        h.record(0, Some(343300));
        h.plot(0, 1440, &mut trend);
        assert!(trend.has_data);
        assert_eq!(*trend.points.last().unwrap(), 3433);
        assert!(!*trend.complete.last().unwrap());
        for t in (0..=300).step_by(5) {
            h.record(t, if (100..200).contains(&t) { None } else { Some(0) });
        }
        h.plot(300, 5, &mut trend);
        assert!(trend.has_data);
        assert!(trend.points[45..80].iter().all(|&v| v == MISSING));
        assert!(trend.points.iter().any(|&v| v == 0));
        assert!(trend.max > trend.min);
    }
    #[test]
    fn energy_integrates_one_day_and_reports_partial_coverage() {
        let mut h = PowerHistory::new();
        let mut e = PowerEnergy::new();
        h.energy(0, DEFAULT_PRICE_CENTIYEN, &mut e);
        assert!(!e.has_data());
        // 100 W for one full day (plus a stale day before it that must be ignored).
        for t in (0..=2 * 86_400).step_by(5) { h.record(t, Some(if t < 86_400 { 999_000 } else { 100_000 })); }
        h.energy(2 * 86_400 + 119, DEFAULT_PRICE_CENTIYEN, &mut e);
        assert!(e.full_day());
        assert_eq!(e.measured_secs, 86_400);
        assert_eq!(e.kwh_text().as_str(), "2.400 kWh");
        assert_eq!(e.cost_text().as_str(), "74.4");
        // Two hours after boot: only the measured time counts, nothing is extrapolated.
        let mut h = PowerHistory::new();
        for t in (0..7200).step_by(5) { h.record(t, Some(343_300)); }
        h.energy(7199, 3100, &mut e);
        assert_eq!(e.measured_secs, 7200);
        assert!(!e.full_day());
        assert_eq!(e.kwh_text().as_str(), "0.687 kWh");
        assert_eq!(e.cost_text().as_str(), "21.3");
        // A gap is excluded from both energy and measured time.
        let mut h = PowerHistory::new();
        for t in (0..3600).step_by(5) { h.record(t, if (1200..2400).contains(&t) { None } else { Some(1_000_000) }); }
        h.energy(3599, 3100, &mut e);
        assert_eq!(e.measured_secs, 2400);
        assert_eq!(e.kwh_text().as_str(), "0.667 kWh");
        // Large, negative and extreme values neither overflow nor lose their sign.
        let mut h = PowerHistory::new();
        for t in (0..=86_400).step_by(5) { h.record(t, Some(-3_000_000)); }
        h.energy(86_400, 3100, &mut e);
        assert_eq!(e.cost_text().as_str(), "-2232");
        assert_eq!(e.kwh_text().as_str(), "-72.00 kWh");
        let mut h = PowerHistory::new();
        for t in (0..=86_400).step_by(60) { h.record(t, Some(i64::MAX)); }
        h.energy(86_400, PRICE_MAX_CENTIYEN, &mut e);
        assert!(e.deciyen() > 0);
    }
    #[test]
    fn finished_buckets_are_exported_once_and_gaps_are_skipped() {
        let mut h = PowerHistory::new();
        let cursor = PowerHistory::log_cursor();
        assert_eq!(h.next_log_sample(cursor, 0), None);
        // Bucket 0: 100 W, bucket 1: no readings, bucket 2: Matter null only, bucket 3: 200 W (still running).
        for t in (0..120).step_by(5) { h.record(t, Some(100_000)); }
        for t in (240..360).step_by(5) { h.record(t, None); }
        for t in (360..400).step_by(5) { h.record(t, Some(200_000)); }
        // The running bucket is not exported.
        assert_eq!(h.next_log_sample(cursor, 119), None);
        let (next, sample) = h.next_log_sample(cursor, 400).unwrap();
        assert_eq!((next, sample.long, sample.age_secs), (cursor + 1, 1000, 400));
        assert_eq!(sample.short, [1000; SHORT_PER_LONG]);
        assert_eq!(h.next_log_sample(next, 400), None);
        // Without further readings the last bucket still finishes by the clock alone.
        let (next, sample) = h.next_log_sample(next, 480).unwrap();
        assert_eq!((next, sample.long, sample.age_secs), (cursor + 4, 2000, 120));
        assert_eq!(sample.short[..8], [2000; 8]);
        assert_eq!(sample.short[8..], [MISSING; 16]);
        assert_eq!(h.next_log_sample(next, 100_000), None);
        // A cursor far behind is bounded by the ring, and old buckets lose their 5-second detail.
        let mut h = PowerHistory::new();
        for t in (0..=90_000).step_by(5) { h.record(t, Some(i64::from(t as i32) * 10)); }
        let (next, sample) = h.next_log_sample(0, 90_000).unwrap();
        assert_eq!(next, cursor + 90_000 / 120 - 720 + 1);
        assert_eq!(sample.short, [MISSING; SHORT_PER_LONG]);
    }
    /// Save every finished bucket of `h` the way the firmware does, as (unix_start, long, short).
    fn export(h: &PowerHistory, cursor: &mut u64, now_secs: u64, unix_now: i64, out: &mut Vec<(i64, i32, [i32; SHORT_PER_LONG])>) {
        while let Some((next, s)) = h.next_log_sample(*cursor, now_secs) {
            *cursor = next;
            out.push((unix_now - s.age_secs as i64, s.long, s.short));
        }
    }
    #[test]
    fn history_survives_a_power_loss_with_the_outage_left_empty() {
        const UNIX: i64 = 1_798_000_000;
        // First boot: 100 W for the first 20 hours, 300 W for the last 4, exported as it goes.
        let mut h = PowerHistory::new();
        let (mut cursor, mut log) = (PowerHistory::log_cursor(), Vec::new());
        let lived = 86_400u64;
        for t in (0..lived).step_by(5) {
            h.record(t, Some(if t < 72_000 { 100_000 } else { 300_000 }));
            export(&h, &mut cursor, t, UNIX + t as i64, &mut log);
        }
        assert_eq!(log.len(), 719);
        let mut before = PowerEnergy::new();
        h.energy(lived - 1, 3100, &mut before);
        // Power is lost for 10 minutes; the new boot gets the time 47 s after it starts
        // (not a multiple of any bucket) and then restores.
        let (off, synced) = (600u64, 47u64);
        let unix_now = UNIX + (lived + off + synced) as i64;
        let mut h = PowerHistory::new();
        h.record(40, Some(500_000));
        let restored = log.iter().filter(|(start, long, short)| h.restore(synced, unix_now, *start, *long, short)).count();
        // Everything that still fits the one-day ring: the oldest 647 s (outage + sync) have moved out of it.
        assert_eq!(restored, 719 - (off + synced) as usize / 120);
        // Restoring twice changes nothing.
        assert!(!log.iter().any(|(start, long, short)| h.restore(synced, unix_now, *start, *long, short)));
        // 24 hours: both levels are back, in order, and the reading of this boot is kept.
        let mut trend = PowerTrend::new();
        h.plot(synced, 1440, &mut trend);
        assert_eq!(trend.points[10], 1000);
        assert_eq!(trend.points[120], 3000);
        assert_eq!(*trend.points.last().unwrap(), 5000);
        // The step from 100 W to 300 W was 4 h 10 min 47 s before the sync, within half a bucket.
        let step_age = (lived - 72_000 + off + synced) as usize;
        let column = TREND_POINTS - 1 - step_age * TREND_POINTS / 86_400;
        assert_eq!((trend.points[column - 1], trend.points[column + 1]), (1000, 3000));
        // One hour: the 5-second detail is back up to the last export, then the outage is empty.
        h.plot(synced, 60, &mut trend);
        assert_eq!(trend.points[0], 3000);
        let outage_from = TREND_POINTS - (off + synced) as usize * TREND_POINTS / 3600;
        assert!(trend.points[outage_from..TREND_POINTS - 1].iter().all(|&v| v == MISSING));
        assert!(trend.points[..outage_from - 8].iter().all(|&v| v == 3000));
        // The cost continues from the measured time only: the outage is not filled in.
        let mut after = PowerEnergy::new();
        h.energy(synced, 3100, &mut after);
        assert!(!after.full_day());
        assert!((after.measured_secs as i64 - (86_400 - (off + synced) as i64)).abs() <= 240, "{}", after.measured_secs);
        let lost = before.deciwatt_secs - after.deciwatt_secs;
        assert!(lost > 0 && lost < before.deciwatt_secs / 50, "{lost}");
        // Only this boot's buckets are exported afterwards: restored ones are not written again.
        let mut cursor = PowerHistory::log_cursor();
        let mut again = Vec::new();
        export(&h, &mut cursor, 120, unix_now + 120 - synced as i64, &mut again);
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].1, 5000);
    }
    #[test]
    fn restore_rejects_records_that_do_not_belong_before_this_boot() {
        const UNIX: i64 = 1_798_000_000;
        let short = [777; SHORT_PER_LONG];
        let empty = |h: &mut PowerHistory, now| {
            let mut trend = PowerTrend::new();
            h.plot(now, 1440, &mut trend);
            let day = trend.has_data;
            h.plot(now, 60, &mut trend);
            !day && !trend.has_data
        };
        let mut h = PowerHistory::new();
        // From the future (clock set back), from this boot, far too old, or without a value.
        assert!(!h.restore(300, UNIX, UNIX + 1, 777, &short));
        assert!(!h.restore(300, UNIX, UNIX - 200, 777, &short));
        assert!(!h.restore(300, UNIX, UNIX - 90_000, 777, &short));
        assert!(!h.restore(300, UNIX, i64::MIN, 777, &short));
        assert!(!h.restore(300, UNIX, UNIX - 3600, MISSING, &[MISSING; SHORT_PER_LONG]));
        assert!(empty(&mut h, 300));
        // A record that ended just as this boot began is taken; one that straddles the boot is not.
        assert!(h.restore(300, UNIX, UNIX - 300 - 120, 777, &short));
        let mut h = PowerHistory::new();
        assert!(!h.restore(300, UNIX, UNIX - 300 - 30, 777, &[MISSING; SHORT_PER_LONG]));
        // Older than an hour: only the 2-minute value comes back.
        let mut h = PowerHistory::new();
        assert!(h.restore(300, UNIX, UNIX - 7200, 777, &short));
        let mut trend = PowerTrend::new();
        h.plot(300, 60, &mut trend);
        assert!(!trend.has_data);
        h.plot(300, 1440, &mut trend);
        assert!(trend.has_data);
        // Late restore after a day of uptime: nothing older than the ring is put back, nothing is overwritten.
        let mut h = PowerHistory::new();
        for t in (0..=90_000).step_by(5) { h.record(t, Some(100_000)); }
        assert!(!h.restore(90_000, UNIX, UNIX - 90_000 - 120, 777, &short));
        h.plot(90_000, 1440, &mut trend);
        assert!(trend.points.iter().all(|&v| v == 1000));
    }
    #[test]
    fn unit_price_round_trips_and_rejects_bad_values() {
        assert_eq!(parse_price("31"), Some(3100));
        assert_eq!(parse_price("31.5"), Some(3150));
        assert_eq!(parse_price("29.84"), Some(2984));
        assert_eq!(parse_price("0.01"), Some(1));
        assert_eq!(parse_price("999.99"), Some(PRICE_MAX_CENTIYEN));
        for bad in ["", "0", "0.00", "1000", "-31", "31.", ".5", "31.555", "3e1", "31 yen", "+31"] {
            assert_eq!(parse_price(bad), None, "{bad}");
        }
        for v in [1, 10, 3100, 3150, 2984, PRICE_MAX_CENTIYEN] {
            assert_eq!(parse_price(&price_text(v)), Some(v));
        }
        assert_eq!(price_text(3150).as_str(), "31.5");
        assert_eq!(price_text(3105).as_str(), "31.05");
    }
    #[test]
    fn null_and_failed_reads_never_become_zero_or_fresh() {
        let mut state = PowerState::new(PowerStatus::Waiting);
        state.received(Some(343336), 1000);
        assert_eq!(state.view(16_000).status, PowerStatus::Fresh);
        assert_eq!(state.view(16_001).status, PowerStatus::Stale);
        state.failed();
        assert_eq!(state.view(1100).status, PowerStatus::Stale);
        assert_eq!(state.view(1100).milliwatts, Some(343336));
        state.received(None, 1200);
        assert_eq!(state.view(1200).milliwatts, None);
        assert_eq!(state.view(1200).status, PowerStatus::Unavailable);
        state.received(Some(0), u32::MAX - 1000);
        assert_eq!(state.view(1000).age_secs, 2);
        assert_eq!(watts(0).as_str(), "0.0 W");
    }
    #[test]
    fn signed_milliwatts_round_without_overflow() {
        assert_eq!(watts(343336).as_str(), "343.3 W");
        assert_eq!(watts(50).as_str(), "0.1 W");
        assert_eq!(watts(-50).as_str(), "-0.1 W");
        assert_eq!(watts(-49).as_str(), "0.0 W");
        assert_eq!(watts(i64::MIN).as_str(), "-9223372036854775.8 W");
    }
    #[test]
    fn identity_parser_rejects_partial_or_corrupted_secrets() {
        assert!(PowerConfig::parse(b"controller_seed=1234").is_err());
        assert!(PowerConfig::parse(b"").is_err());
        let config =
            PowerConfig::parse(b"controller_seed=0102030405060708090A0B0C0D0E0F101112131415161718191A1B1C1D1E1F20\ndevice_node=0x110")
                .unwrap();
        assert_eq!(config.seed[31], 32);
        assert_eq!(config.device_node, 0x110);
        assert!(PowerConfig::parse(b"controller_seed=0000000000000000000000000000000000000000000000000000000000000000").is_err());
    }
}
