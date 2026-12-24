use ticker_tests::news::{FeedParser, ITEM_BYTES, NewsCache, TOPICS, request_url};

fn main() {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let mut cache = NewsCache::new();
    let mut urls = heapless::String::<768>::new();
    for (topic, path) in std::env::args().skip(1).enumerate() {
        assert!(topic < TOPICS);
        let bytes = std::fs::read(&path).unwrap();
        let mut scratch = vec![0; ITEM_BYTES];
        let mut parser = FeedParser::new(&mut scratch, Some(now));
        for chunk in bytes.chunks(2048) {
            assert!(parser.push(chunk));
        }
        assert!(parser.complete(), "incomplete RSS: {path}");
        cache.replace(topic, parser.headlines());
        assert!(request_url(ticker_tests::news::Topics::defaults(), topic, &mut urls));
        println!(
            "topic={topic} bytes={} items={} skipped={} selected={} url={urls}",
            bytes.len(),
            parser.items,
            parser.skipped,
            parser
                .headlines()
                .iter()
                .filter(|h| !h.title.is_empty())
                .count()
        );
        for h in parser.headlines().iter().filter(|h| !h.title.is_empty()) {
            println!(
                "selected_json={}",
                format!(
                    "{{\"topic\":{topic},\"published\":{},\"title\":{:?},\"source\":{:?}}}",
                    h.published,
                    h.title.as_str(),
                    h.source.as_str()
                )
            );
        }
    }
    let mut text = heapless::String::<512>::new();
    for _ in 0..TOPICS * 2 {
        if cache.write_next(&mut text, Some(now)) {
            println!("scroll={text}");
        }
    }
}
