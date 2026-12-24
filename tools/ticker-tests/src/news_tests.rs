use crate::{config::TickerConfig, news::*};
use heapless::String as FixedString;

fn item(title: &str, source: &str, date: &str) -> String {
    format!(
        "<item><title>{title}</title><description><![CDATA[<title>fake</title></item>]]></description><pubDate>{date}</pubDate><source url=\"https://example.org\">{source}</source></item>"
    )
}

fn feed(items: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><rss version=\"2.0\"><channel>{items}</channel></rss>"
    )
}

fn parse(xml: &str, chunk: usize, now: Option<i64>) -> ([Headline; PER_TOPIC], usize, usize) {
    let mut scratch = vec![0; ITEM_BYTES];
    let mut parser = FeedParser::new(&mut scratch, now);
    for bytes in xml.as_bytes().chunks(chunk) {
        assert!(parser.push(bytes));
    }
    assert!(parser.complete());
    (parser.headlines().clone(), parser.items, parser.skipped)
}

#[test]
fn stream_boundaries_entities_cdata_and_publisher_suffix() {
    let xml = feed(&item(
        "<![CDATA[VRChat </item>]]> &amp; &#38651;&#x5B50; &quot;更新&quot; - 配信元",
        "配信元",
        "Thu, 08 Oct 2026 01:02:03 GMT",
    ));
    let expected = "VRChat </item> & 電子 \"更新\"";
    for size in [1, 2, 3, 7, 9, 31, 2048] {
        let (items, count, skipped) = parse(&xml, size, None);
        assert_eq!(count, 1);
        assert_eq!(skipped, 0);
        assert_eq!(items[0].title, expected);
        assert_eq!(items[0].source, "配信元");
        assert_eq!(items[0].published, 1_791_421_323);
    }
}

#[test]
fn newest_two_and_newer_duplicate_win_regardless_of_feed_order() {
    let xml = feed(
        &[
            item("重複 - 元", "元", "Mon, 05 Oct 2026 00:00:00 GMT"),
            item("別記事 - 元", "元", "Tue, 06 Oct 2026 00:00:00 GMT"),
            item("重複 - 元", "元", "Thu, 08 Oct 2026 00:00:00 GMT"),
            item("最新 - 元", "元", "Thu, 08 Oct 2026 01:00:00 GMT"),
        ]
        .concat(),
    );
    let (items, _, _) = parse(&xml, 1, None);
    assert_eq!(items[0].title, "最新");
    assert_eq!(items[1].title, "重複");
    assert!(items[0].published > items[1].published);
}

#[test]
fn huge_item_is_skipped_and_next_item_survives() {
    let xml = feed(
        &(item(
            &"a".repeat(ITEM_BYTES + 1),
            "元",
            "Thu, 08 Oct 2026 00:00:00 GMT",
        ) + &item("正常 - 元", "元", "Thu, 08 Oct 2026 01:00:00 GMT")),
    );
    let (items, count, skipped) = parse(&xml, 2048, None);
    assert_eq!((count, skipped), (2, 1));
    assert_eq!(items[0].title, "正常");
}

#[test]
fn interrupted_invalid_or_over_budget_response_cannot_be_committed() {
    let valid = feed(&item("記事", "元", "Thu, 08 Oct 2026 00:00:00 GMT"));
    for xml in [
        &valid[..valid.len() - 6],
        "<html><item></item></html>",
        "<rss><!--",
        "<rss><item><item></item></rss>",
        "<!DOCTYPE rss><rss></rss>",
    ] {
        let mut scratch = vec![0; ITEM_BYTES];
        let mut parser = FeedParser::new(&mut scratch, None);
        let _ = parser.push(xml.as_bytes());
        assert!(!parser.complete(), "{xml}");
    }
    let mut scratch = vec![0; ITEM_BYTES];
    let mut parser = FeedParser::new(&mut scratch, None);
    assert!(parser.push(b"<rss></rss>"));
    assert!(!parser.push(&vec![b' '; MAX_FEED_BYTES]));
    assert!(!parser.complete());
}

#[test]
fn unknown_entities_missing_source_and_stale_dates_are_skipped() {
    let now = parse_date("Thu, 08 Oct 2026 12:00:00 GMT").unwrap();
    let xml = feed(
        &[
            item("bad &undefined;", "元", "Thu, 08 Oct 2026 00:00:00 GMT"),
            item("出所不明", "", "Thu, 08 Oct 2026 00:00:00 GMT"),
            item("古い", "元", "Wed, 30 Sep 2026 00:00:00 GMT"),
            item("未来", "元", "Sat, 10 Oct 2026 00:00:00 GMT"),
            item("正常", "元", "Thu, 08 Oct 2026 00:00:00 GMT"),
        ]
        .concat(),
    );
    let (items, count, skipped) = parse(&xml, 7, Some(now));
    assert_eq!((count, skipped), (5, 4));
    assert_eq!(items[0].title, "正常");
}

#[test]
fn unicode_headlines_are_bounded_without_broken_utf8() {
    let (items, _, _) = parse(
        &feed(&item(
            &"漢字".repeat(300),
            "元",
            "Thu, 08 Oct 2026 00:00:00 GMT",
        )),
        3,
        None,
    );
    assert!(items[0].title.len() <= 240);
    assert!(items[0].title.ends_with('…'));
    assert!(core::str::from_utf8(items[0].title.as_bytes()).is_ok());
}

#[test]
fn dates_validate_calendar_and_timezone() {
    let epoch = parse_date("Thu, 08 Oct 2026 01:02:03 GMT").unwrap();
    assert_eq!(epoch, parse_date("08 Oct 2026 10:02:03 +0900").unwrap());
    assert_eq!(epoch, parse_date("07 Oct 2026 20:02:03 -0500").unwrap());
    for bad in [
        "31 Feb 2026 00:00:00 GMT",
        "29 Feb 2026 00:00:00 GMT",
        "08 Oct 2026 24:00:00 GMT",
        "08 Oct 2026 01:00:00 +2460",
        "08 Oct 2026 01:00:00 +あ",
        "garbage",
    ] {
        assert!(parse_date(bad).is_none(), "{bad}");
    }
    assert!(parse_date("29 Feb 2028 00:00:00 GMT").is_some());
}

#[test]
fn cache_alternates_genres_retains_old_batch_on_failure_and_expires() {
    let (items, _, _) = parse(
        &feed(&item("見出し", "元", "Thu, 08 Oct 2026 00:00:00 GMT")),
        9,
        None,
    );
    let mut cache = NewsCache::new();
    for topic in 0..TOPICS {
        cache.replace(topic, &items);
    }
    let mut text: FixedString<512> = FixedString::new();
    for label in LABELS.into_iter().cycle().take(TOPICS * 2) {
        assert!(cache.write_next(&mut text, None));
        assert!(text.starts_with(&format!("【{label}】見出し")));
        assert!(text.ends_with("/ 元 (10/8)"));
    }
    // No replacement is made when a fetch is incomplete: the previous headlines survive.
    assert!(cache.write_next(&mut text, None));
    assert!(!cache.write_next(&mut text, Some(items[0].published + 8 * 86400)));
    assert!(!cache.write_next(&mut text, Some(items[0].published - 2 * 86400)));
}

#[test]
fn urls_and_news_source_selection_are_bounded() {
    let mut url: FixedString<768> = FixedString::new();
    for topic in 0..TOPICS {
        assert!(request_url(Topics::defaults(), topic, &mut url));
        assert!(url.starts_with("https://news.google.com/rss/search?q="));
        assert!(url.is_ascii());
        assert!(url.ends_with("&hl=ja&gl=JP&ceid=JP%3Aja"));
    }
    assert!(!request_url(Topics::defaults(), TOPICS, &mut url));
    assert!(!request_url(Topics::defaults(), 0, &mut FixedString::<20>::new()));
    assert!(TickerConfig::parse(b"news=1\n").0.news);
    assert!(!TickerConfig::parse(b"news=0\n").0.news);
    let local = TickerConfig::parse("news=1\nmessage=固定文字\n".as_bytes()).0;
    assert!(local.news && local.local_message);
    assert!(crate::config::valid_value("news", "1"));
    assert!(crate::config::valid_value("news", "0"));
    assert!(!crate::config::valid_value("news", "2"));
}

#[test]
fn arbitrary_topics_encode_search_terms_and_keep_explicit_time_ranges() {
    let topics = Topics::parse("KiCad & RP2350|C#|宇宙 when:1d").unwrap();
    let mut url: FixedString<768> = FixedString::new();
    assert!(request_url(topics, 0, &mut url));
    assert!(url.contains("q=KiCad%20%26%20RP2350%20when%3A7d&"));
    assert!(request_url(topics, 1, &mut url));
    assert!(url.contains("q=C%23%20when%3A7d&"));
    assert!(request_url(topics, 2, &mut url));
    assert!(url.contains("%E5%AE%87%E5%AE%99%20when%3A1d&"));
    assert!(!url.contains("when%3A7d"));
    assert!(!request_url(topics, 3, &mut url));
}

#[test]
fn topic_limits_reject_overflow_and_sd_line_injection() {
    let full = vec!["a".repeat(TOPIC_BYTES); TOPICS].join("|");
    assert_eq!(full.len(), TOPICS_TEXT_MAX);
    assert!(crate::config::valid_value("news_topics", &full));
    for invalid in ["a|b|c|d|e|f", "a||b", "a|", "a\tb", "a\nrotate=0", "a\rpower_display=normal", "a\u{85}b"] {
        assert!(!crate::config::valid_value("news_topics", invalid), "{invalid:?}");
    }
    assert!(!crate::config::valid_value("news_topics", &"a".repeat(81)));
    assert!(!crate::config::valid_value("news_topics", &"電".repeat(27)));
    assert!(crate::config::valid_value("news_topics", &"電".repeat(26)));
    assert!(crate::config::valid_value("news_topics", ""));
    assert!(crate::config::valid_value("news_topics", "C#"));
}

#[test]
fn changing_topic_order_discards_old_articles_and_uses_only_active_slots() {
    let (items, _, _) = parse(&feed(&item("見出し", "元", "Thu, 08 Oct 2026 00:00:00 GMT")), 9, None);
    let mut cache = NewsCache::new();
    let mut text: FixedString<512> = FixedString::new();
    cache.set_topics(Topics::parse("KiCad|宇宙").unwrap());
    cache.replace(0, &items);
    cache.replace(1, &items);
    assert!(cache.write_next(&mut text, None));
    assert!(text.starts_with("【KiCad】"));
    cache.set_topics(Topics::parse("KiCad|宇宙").unwrap());
    assert!(cache.write_next(&mut text, None));
    assert!(text.starts_with("【宇宙】"));
    cache.set_topics(Topics::parse("宇宙|KiCad").unwrap());
    assert!(!cache.write_next(&mut text, None));
    cache.set_topics(Topics::parse("KiCad").unwrap());
    cache.replace(0, &items);
    cache.replace(4, &items);
    for _ in 0..6 {
        assert!(cache.write_next(&mut text, None));
        assert!(text.starts_with("【KiCad】"));
    }
}

#[test]
fn saving_topics_preserves_v064_rotation_power_and_unrelated_sd_settings() {
    let old = "# existing device\nrotate=180\npower_display=graph\npower_minutes=1440\nlayout=dock\ncustom_key=keep\n";
    let mut rewritten = [0; crate::config::CONFIG_MAX];
    let n = crate::config::rewrite(old.as_bytes(), &[("news_topics", Some("KiCad|C#")), ("news", Some("1"))], &mut rewritten).unwrap();
    let text = core::str::from_utf8(&rewritten[..n]).unwrap();
    assert!(text.starts_with(old));
    let config = TickerConfig::parse(&rewritten[..n]).0;
    assert!(config.rotate_180 && config.news);
    assert_eq!(config.power_display, crate::power::PowerDisplay::Graph);
    assert_eq!(config.power_minutes, 1440);
    assert_eq!(config.news_topics.as_str(), "KiCad|C#");
    assert_eq!(TickerConfig::parse(b"news_topics=\n").0.news_topics.as_str(), DEFAULT_TOPICS);
    assert_eq!(TickerConfig::parse(b"news_topics=a|b|c|d|e|f\n").0.news_topics.as_str(), DEFAULT_TOPICS);
}

#[test]
fn repeated_full_settings_save_replaces_hash_topics_once_and_keeps_price() {
    use crate::config::{rewrite, CONFIG_MAX};
    let updates = [
        ("place", Some("東京")), ("lat", Some("35")), ("lon", Some("139")),
        ("tz", Some("9")), ("layout", Some("glass")), ("rotate", Some("180")),
        ("slide", Some("30")), ("status", Some("auto")), ("scroll", Some("2")),
        ("message", None), ("message_url", None), ("images", None),
        ("show_settings", Some("0")), ("power_display", Some("graph")),
        ("power_minutes", Some("60")), ("power_price", Some("29.84")),
        ("news", Some("1")), ("news_topics", Some("C#|電子工作")),
    ];
    let mut first = [0; CONFIG_MAX];
    let mut second = [0; CONFIG_MAX];
    let n = rewrite(b"news_topics=Rust|F#\r\npower_price=31\r\n", &updates, &mut first).unwrap();
    let m = rewrite(&first[..n], &updates, &mut second).unwrap();
    assert_eq!(first[..n], second[..m]);
    let text = core::str::from_utf8(&second[..m]).unwrap();
    assert_eq!(text.matches("news_topics=").count(), 1);
    assert_eq!(text.matches("news=").count(), 1);
    let (cfg, valid) = TickerConfig::parse(&second[..m]);
    assert!(valid);
    assert_eq!(cfg.news_topics.as_str(), "C#|電子工作");
    assert_eq!(cfg.power_price_centiyen, 2984);
}

#[test]
fn unavailable_first_feed_does_not_block_rotation_and_can_rejoin() {
    let (articles, _, _) = parse(&feed(&item("見出し", "元", "Thu, 08 Oct 2026 01:00:00 GMT")), 7, None);
    let topics = Topics::parse("VRChat|電子工作|AI").unwrap();
    let mut cache = NewsCache::new();
    cache.set_topics(topics);
    // As on a cold boot with the first query rate-limited, only feeds 2 and 3 have a result.
    cache.replace(1, &articles);
    cache.replace(2, &articles);
    let mut text = FixedString::<512>::new();
    for label in ["電子工作", "AI", "電子工作", "AI"] {
        assert!(cache.write_next(&mut text, None));
        assert_eq!(text.as_str(), format!("【{label}】見出し  / 元 (10/8)"));
    }
    cache.replace(0, &articles);
    for label in ["VRChat", "電子工作", "AI"] {
        assert!(cache.write_next(&mut text, None));
        assert!(text.starts_with(&format!("【{label}】")));
    }
}
