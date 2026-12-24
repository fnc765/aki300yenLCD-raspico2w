//! Pico-only news: bounded RSS item parsing using a loaned drawing buffer.
//! No document-sized allocation, HTML fetching, or generated summaries.

use core::fmt::Write;
use heapless::String;

pub const TOPICS: usize = 5;
pub const TOPIC_BYTES: usize = 80;
pub const TOPICS_TEXT_MAX: usize = TOPICS * TOPIC_BYTES + TOPICS - 1;
pub const DEFAULT_TOPICS: &str = "VRChat|電子工作|AI|アイマス|FF14";
pub const PER_TOPIC: usize = 2;
pub const ITEM_BYTES: usize = 16 * 1024;
pub const MAX_FEED_BYTES: usize = 256 * 1024;
pub const FETCH_BUDGET_MS: u64 = 10_000;
pub const REFRESH_SECS: u64 = 300;
// Leave time for a long headline and publisher at the default 1 px/frame speed.
pub const ROTATE_SECS: u64 = 60;

pub const LABELS: [&str; TOPICS] = ["VRChat", "電子工作", "AI", "アイマス", "FF14"];
const QUERIES: [&str; TOPICS] = [
    "VRChat when:7d",
    "(電子工作 OR \"Raspberry Pi\" OR Arduino OR ESP32) when:7d",
    "(生成AI OR 人工知能) when:1d",
    "(アイドルマスター OR アイマス) when:7d",
    "(FF14 OR FFXIV) when:7d",
];

/// Borrowed, validated topic list. The on-disk separator is `|`; Web uses lines.
#[derive(Clone, Copy)]
pub struct Topics<'a> {
    text: &'a str,
    count: usize,
}

impl<'a> Topics<'a> {
    pub fn parse(text: &'a str) -> Option<Self> {
        if text.len() > TOPICS_TEXT_MAX || text.chars().any(char::is_control) { return None; }
        let mut count = 0;
        for topic in text.split('|') {
            let topic = topic.trim();
            if topic.is_empty() || topic.len() > TOPIC_BYTES || topic.chars().any(char::is_control) {
                return None;
            }
            count += 1;
            if count > TOPICS { return None; }
        }
        Some(Self { text, count })
    }

    pub const fn defaults() -> Self { Self { text: DEFAULT_TOPICS, count: TOPICS } }
    pub fn count(self) -> usize { self.count }
    pub fn label(self, topic: usize) -> Option<&'a str> { self.text.split('|').nth(topic).map(str::trim) }
}

pub fn request_url<const N: usize>(topics: Topics<'_>, topic: usize, out: &mut String<N>) -> bool {
    out.clear();
    let Some(label) = topics.label(topic) else {
        return false;
    };
    // Keep the original synonym searches for the five defaults; other topics are arbitrary keywords.
    let query = LABELS.iter().position(|&name| name == label).map(|i| QUERIES[i]).unwrap_or(label);
    if out
        .push_str("https://news.google.com/rss/search?q=")
        .is_err()
    {
        return false;
    }
    for b in query.bytes() {
        let result = if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char)
        } else {
            write!(out, "%{b:02X}").map_err(|_| ())
        };
        if result.is_err() {
            return false;
        }
    }
    if !query.split_whitespace().any(|part| part.starts_with("when:")) && out.push_str("%20when%3A7d").is_err() {
        return false;
    }
    out.push_str("&hl=ja&gl=JP&ceid=JP%3Aja").is_ok()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Headline {
    pub title: String<240>,
    pub source: String<72>,
    pub published: i64,
    pub hash: u64,
}

impl Headline {
    pub const fn new() -> Self {
        Self {
            title: String::new(),
            source: String::new(),
            published: 0,
            hash: 0,
        }
    }
}

impl Default for Headline {
    fn default() -> Self {
        Self::new()
    }
}

/// Temporary selection is committed only after a complete, valid RSS response.
pub struct FeedParser<'a> {
    item: &'a mut [u8],
    len: usize,
    tail: [u8; 9],
    inside: bool,
    oversized: bool,
    cdata: bool,
    comment: bool,
    saw_rss: bool,
    closed_rss: bool,
    rejected: bool,
    bytes: usize,
    pub items: usize,
    pub skipped: usize,
    now: Option<i64>,
    best: [Headline; PER_TOPIC],
}

impl<'a> FeedParser<'a> {
    pub fn new(item: &'a mut [u8], now: Option<i64>) -> Self {
        Self {
            item,
            len: 0,
            tail: [0; 9],
            inside: false,
            oversized: false,
            cdata: false,
            comment: false,
            saw_rss: false,
            closed_rss: false,
            rejected: false,
            bytes: 0,
            items: 0,
            skipped: 0,
            now,
            best: [const { Headline::new() }; PER_TOPIC],
        }
    }

    pub fn push(&mut self, bytes: &[u8]) -> bool {
        self.bytes = self.bytes.saturating_add(bytes.len());
        if self.bytes > MAX_FEED_BYTES {
            self.rejected = true;
            return false;
        }
        for &b in bytes {
            if self.inside {
                if self.len < self.item.len() {
                    self.item[self.len] = b;
                    self.len += 1;
                } else {
                    self.oversized = true;
                }
            }
            self.tail.rotate_left(1);
            self.tail[8] = b;
            if self.cdata {
                if self.tail.ends_with(b"]]>") {
                    self.cdata = false;
                }
                continue;
            }
            if self.comment {
                if self.tail.ends_with(b"-->") {
                    self.comment = false;
                }
                continue;
            }
            if self.tail == *b"<![CDATA[" {
                self.cdata = true;
                continue;
            }
            if self.tail.ends_with(b"<!--") {
                self.comment = true;
                continue;
            }
            if self.tail == *b"<!DOCTYPE" {
                self.rejected = true;
                return false;
            }
            if self.tail.ends_with(b"<rss") {
                self.saw_rss = true;
            }
            if self.tail.ends_with(b"</rss>") {
                self.closed_rss = true;
            }
            if self.tail.ends_with(b"<item>") {
                if self.inside || self.closed_rss {
                    self.rejected = true;
                    return false;
                }
                self.inside = true;
                self.len = 0;
                self.oversized = false;
            } else if self.tail.ends_with(b"</item>") && self.inside {
                self.inside = false;
                self.items += 1;
                if self.oversized {
                    self.skipped += 1;
                    continue;
                }
                let raw = &self.item[..self.len.saturating_sub(7)];
                if let Some(article) = parse_item(raw, self.now) {
                    insert(&mut self.best, article);
                } else {
                    self.skipped += 1;
                }
            }
        }
        true
    }

    pub fn complete(&self) -> bool {
        self.saw_rss
            && self.closed_rss
            && !self.inside
            && !self.cdata
            && !self.comment
            && !self.rejected
    }

    pub fn headlines(&self) -> &[Headline; PER_TOPIC] {
        &self.best
    }
}

fn find(bytes: &[u8], needle: &[u8]) -> Option<usize> {
    bytes.windows(needle.len()).position(|w| w == needle)
}

/// Find a real XML field, ignoring markup inside CDATA and comments.
fn field<'a>(raw: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    let mut i = 0;
    while i < raw.len() {
        let part = &raw[i..];
        if part.starts_with(b"<![CDATA[") {
            i += 9 + find(&part[9..], b"]]>")? + 3;
        } else if part.starts_with(b"<!--") {
            i += 4 + find(&part[4..], b"-->")? + 3;
        } else if part.starts_with(b"<")
            && part[1..].starts_with(name)
            && part
                .get(1 + name.len())
                .is_some_and(|b| *b == b'>' || b.is_ascii_whitespace())
        {
            let start = i + find(part, b">")? + 1;
            let mut end = start;
            while end < raw.len() {
                let p = &raw[end..];
                if p.starts_with(b"<![CDATA[") {
                    end += 9 + find(&p[9..], b"]]>")? + 3;
                } else if p.starts_with(b"<!--") {
                    end += 4 + find(&p[4..], b"-->")? + 3;
                } else if p.starts_with(b"</")
                    && p[2..].starts_with(name)
                    && p.get(2 + name.len()) == Some(&b'>')
                {
                    return Some(&raw[start..end]);
                } else {
                    end += 1;
                }
            }
            return None;
        } else {
            i += 1;
        }
    }
    None
}

fn push_text<const N: usize>(out: &mut String<N>, s: &str) {
    for ch in s.chars() {
        let ch = if ch.is_control() || ch.is_whitespace() {
            ' '
        } else {
            ch
        };
        if ch == ' ' && (out.is_empty() || out.ends_with(' ')) {
            continue;
        }
        if out.push(ch).is_err() {
            break;
        }
    }
}

fn decode<const N: usize>(raw: &[u8], out: &mut String<N>) -> Option<()> {
    let text = core::str::from_utf8(raw).ok()?;
    out.clear();
    let mut s = text;
    while !s.is_empty() {
        if let Some(tail) = s.strip_prefix("<![CDATA[") {
            let end = tail.find("]]>")?;
            push_text(out, &tail[..end]);
            s = &tail[end + 3..];
        } else if let Some(tail) = s.strip_prefix("<!--") {
            s = &tail[tail.find("-->")? + 3..];
        } else if s.starts_with('&') {
            let end = s.find(';').filter(|n| *n <= 16)?;
            let entity = &s[1..end];
            let ch = match entity {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                _ => {
                    let number = if let Some(n) = entity
                        .strip_prefix("#x")
                        .or_else(|| entity.strip_prefix("#X"))
                    {
                        u32::from_str_radix(n, 16).ok()?
                    } else {
                        entity.strip_prefix('#')?.parse().ok()?
                    };
                    char::from_u32(number)?
                }
            };
            let mut utf8 = [0; 4];
            push_text(out, ch.encode_utf8(&mut utf8));
            s = &s[end + 1..];
        } else {
            let ch = s.chars().next()?;
            push_text(out, &s[..ch.len_utf8()]);
            s = &s[ch.len_utf8()..];
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    Some(())
}

fn parse_item(raw: &[u8], now: Option<i64>) -> Option<Headline> {
    let mut title: String<1024> = String::new();
    let mut source: String<72> = String::new();
    let mut date: String<80> = String::new();
    decode(field(raw, b"title")?, &mut title)?;
    decode(field(raw, b"source")?, &mut source)?;
    decode(field(raw, b"pubDate")?, &mut date)?;
    let published = parse_date(&date)?;
    if now.is_some_and(|n| published < n - 7 * 86400 || published > n + 86400) {
        return None;
    }
    if let Some((head, suffix)) = title.rsplit_once(" - ")
        && suffix == source.as_str()
    {
        title.truncate(head.len());
    }
    if title.is_empty() || source.is_empty() || title.contains("おすすめ人気ランキング")
    {
        return None;
    }
    let mut result = Headline::new();
    result.published = published;
    result.hash = title.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    });
    result.source = source;
    for ch in title.chars() {
        if result.title.len() + ch.len_utf8() + '…'.len_utf8() > result.title.capacity() {
            let _ = result.title.push('…');
            break;
        }
        let _ = result.title.push(ch);
    }
    Some(result)
}

fn insert(best: &mut [Headline; PER_TOPIC], article: Headline) {
    if let Some(index) = best
        .iter()
        .position(|a| !a.title.is_empty() && a.hash == article.hash)
    {
        if best[index].published >= article.published {
            return;
        }
        for j in index..PER_TOPIC - 1 {
            best[j] = best[j + 1].clone();
        }
        best[PER_TOPIC - 1] = Headline::new();
    }
    for i in 0..PER_TOPIC {
        if best[i].title.is_empty() || article.published > best[i].published {
            for j in (i + 1..PER_TOPIC).rev() {
                best[j] = best[j - 1].clone();
            }
            best[i] = article;
            return;
        }
    }
}

/// RFC 822 dates emitted by the search RSS, including numeric timezone offsets.
pub fn parse_date(s: &str) -> Option<i64> {
    let (_, s) = s.split_once(',').unwrap_or(("", s));
    let mut parts = s.split_whitespace();
    let day: u8 = parts.next()?.parse().ok()?;
    let month_name = parts.next()?;
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .iter()
    .position(|m| *m == month_name)?;
    let year: i32 = parts.next()?.parse().ok()?;
    let mut time = parts.next()?.split(':');
    let hour: i64 = time.next()?.parse().ok()?;
    let minute: i64 = time.next()?.parse().ok()?;
    let second: i64 = time.next()?.parse().ok()?;
    let zone = parts.next()?;
    if parts.next().is_some()
        || time.next().is_some()
        || !(1970..=2200).contains(&year)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
        || hour < 0
        || minute < 0
        || second < 0
    {
        return None;
    }
    let month = month as i32 + 1;
    let y = year - i32::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + i32::from(day) - 1;
    let days = i64::from(era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468);
    if super::civil::civil_from_days(days) != (year, month as u8, day) {
        return None;
    }
    let offset = if zone == "GMT" || zone == "UT" || zone == "+0000" {
        0
    } else if zone.len() == 5
        && matches!(zone.as_bytes()[0], b'+' | b'-')
        && zone[1..].bytes().all(|b| b.is_ascii_digit())
    {
        let h: i64 = zone[1..3].parse().ok()?;
        let m: i64 = zone[3..5].parse().ok()?;
        if h > 23 || m > 59 {
            return None;
        }
        (h * 3600 + m * 60) * if zone.starts_with('-') { -1 } else { 1 }
    } else {
        return None;
    };
    Some(days * 86400 + hour * 3600 + minute * 60 + second - offset)
}

pub struct NewsCache {
    pub next_topic: usize,
    cursor: usize,
    topics: String<TOPICS_TEXT_MAX>,
    articles: [[Headline; PER_TOPIC]; TOPICS],
}

impl NewsCache {
    pub const fn new() -> Self {
        Self {
            next_topic: 0,
            cursor: 0,
            topics: String::new(),
            articles: [const { [const { Headline::new() }; PER_TOPIC] }; TOPICS],
        }
    }
    /// Discard old articles when topic names or their order change, so labels cannot be reassigned.
    pub fn set_topics(&mut self, topics: Topics<'_>) {
        if self.topics.as_str() == topics.text { return; }
        self.next_topic = 0;
        self.cursor = 0;
        for article in self.articles.iter_mut().flatten() {
            article.title.clear();
            article.source.clear();
            article.published = 0;
            article.hash = 0;
        }
        self.topics.clear();
        let _ = self.topics.push_str(topics.text);
    }
    pub fn replace(&mut self, topic: usize, articles: &[Headline; PER_TOPIC]) {
        if let Some(slot) = self.articles.get_mut(topic) {
            slot.clone_from(articles);
        }
    }
    pub fn write_next<const N: usize>(&mut self, out: &mut String<N>, now: Option<i64>) -> bool {
        let topics = Topics::parse(&self.topics).unwrap_or_else(Topics::defaults);
        let count = topics.count();
        for _ in 0..count * PER_TOPIC {
            let index = self.cursor;
            self.cursor = (self.cursor + 1) % (count * PER_TOPIC);
            let topic = index % count;
            let article = &self.articles[topic][index / count];
            if article.title.is_empty()
                || now.is_some_and(|n| {
                    article.published < n - 7 * 86400 || article.published > n + 86400
                })
            {
                continue;
            }
            out.clear();
            let _ = write!(
                out,
                "【{}】{}  / {}",
                topics.label(topic).unwrap_or(""), article.title, article.source
            );
            let date = super::civil::from_unix(article.published, 9 * 3600);
            let _ = write!(out, " ({}/{})", date.month, date.day);
            return true;
        }
        false
    }
}

impl Default for NewsCache {
    fn default() -> Self {
        Self::new()
    }
}
