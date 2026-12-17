//! 常時表示版 (`vrc_friends`) の部品のテスト: 場所の読み方、アイコンの URL、フラッシュの記録、
//! WebSocket、pipeline のお知らせ、PNG

use crate::vrc::api::*;
use crate::vrc::json_scan::Scanner;
use crate::vrc::pipeline::{self, EventKind, FriendEvent};
use crate::vrc::png::{Format, PngError, PngIcon};
use crate::vrc::store::*;
use crate::vrc::ws::{self, Decoder, Frame, HandshakeError};

// ------------------------------------------------------------
// api: location / アイコン
// ------------------------------------------------------------

#[test]
fn location_kinds() {
    let w = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b";
    assert_eq!(parse_location("offline"), (false, None, Place::None));
    assert_eq!(parse_location(""), (false, None, Place::None));
    assert_eq!(parse_location("private"), (true, None, Place::Private));
    assert_eq!(parse_location("traveling"), (true, None, Place::Traveling));
    assert_eq!(parse_location(&format!("{w}:12345")), (true, Some(w), Place::Public));
    assert_eq!(parse_location(&format!("{w}:1~hidden(usr_x)~region(jp)")), (true, Some(w), Place::FriendsPlus));
    assert_eq!(parse_location(&format!("{w}:1~friends(usr_x)~region(us)")), (true, Some(w), Place::Friends));
    assert_eq!(parse_location(&format!("{w}:1~private(usr_x)~canRequestInvite~region(jp)")), (true, Some(w), Place::InvitePlus));
    assert_eq!(parse_location(&format!("{w}:1~private(usr_x)~region(jp)")), (true, Some(w), Place::Invite));
    assert_eq!(parse_location(&format!("{w}:1~group(grp_x)~groupAccessType(members)")), (true, Some(w), Place::Group));
}

#[test]
fn icon_order_and_requests() {
    let a = "https://api.vrchat.cloud/api/1/file/file_aaaa-1111/3/file";
    let b = "https://api.vrchat.cloud/api/1/image/file_bbbb-2222/7/256";
    assert_eq!(pick_icon("", b, a), Some(b));
    assert_eq!(pick_icon(a, b, ""), Some(a));
    assert_eq!(pick_icon("", "", ""), None);

    let r = icon_request(a).unwrap();
    assert_eq!(r.key.as_str(), "file_aaaa-1111:3");
    assert_eq!(r.api_path.as_deref(), Some("/image/file_aaaa-1111/3/128"));
    let r = icon_request(b).unwrap();
    assert_eq!(r.key.as_str(), "file_bbbb-2222:7");
    assert_eq!(r.api_path.as_deref(), Some("/image/file_bbbb-2222/7/128"));

    // 古い CDN の URL はそのまま (鍵は URL の hash)
    let c = "https://d348imysud55la.cloudfront.net/thumbnails/123.thumbnail-500.png";
    let r = icon_request(c).unwrap();
    assert!(r.api_path.is_none());
    assert!(r.key.starts_with("url:"));
    // http や変な版は受けない / api の形にしない
    assert!(icon_request("http://x/file_a/1/file").is_none());
    assert!(icon_request("https://api.vrchat.cloud/api/1/file/file_a/x1/file").unwrap().api_path.is_none());
}

#[test]
fn friends_reader_keeps_note_place_and_icon() {
    let fav_json = r#"[{"favoriteId":"usr_a","type":"friend","tags":["group_0"]}]"#;
    let mut fav = Favorites::default();
    let mut fr = FavoritesReader::default();
    let mut sc = Scanner::new();
    sc.feed(fav_json.as_bytes(), |e| fr.on_event(&e, &mut fav));
    sc.finish(|e| fr.on_event(&e, &mut fav));

    let json = r#"[{"id":"usr_a","displayName":"Mikan","status":"join me","statusDescription":"みんなおいで",
        "location":"wrld_x:1~hidden(usr_b)~region(jp)","userIcon":"",
        "profilePicOverrideThumbnail":"https://api.vrchat.cloud/api/1/image/file_p/2/256",
        "currentAvatarThumbnailImageUrl":"https://api.vrchat.cloud/api/1/image/file_c/9/256"}]"#;
    let mut out = heapless::Vec::<OnlineFriend, ONLINE_MAX>::new();
    let mut r = FriendsReader::default();
    let mut sc = Scanner::new();
    sc.feed(json.as_bytes(), |e| r.on_event(&e, &fav, &mut out));
    sc.finish(|e| r.on_event(&e, &fav, &mut out));
    assert_eq!(out.len(), 1);
    let f = &out[0];
    assert_eq!(f.name.as_str(), "Mikan");
    assert_eq!(f.note.as_str(), "みんなおいで");
    assert_eq!(f.world.as_str(), "wrld_x");
    assert_eq!(f.place, Place::FriendsPlus);
    assert!(f.icon.contains("file_p"));
}

#[test]
fn top_string_and_pipeline_path() {
    let mut t = TopString::<128>::new("token");
    let mut sc = Scanner::new();
    sc.feed(br#"{"ok":true,"token":"authcookie_abc-123"}"#, |e| t.on_event(&e));
    sc.finish(|e| t.on_event(&e));
    assert_eq!(t.value.as_deref(), Some("authcookie_abc-123"));
    assert_eq!(pipeline_path("authcookie_abc-123").as_deref(), Some("/?authToken=authcookie_abc-123"));
    assert!(pipeline_path("a b").is_none());
    assert!(pipeline_path("").is_none());
}

// ------------------------------------------------------------
// store
// ------------------------------------------------------------

#[test]
fn crc32_matches_zlib() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

#[test]
fn token_record_round_trip_and_rejects_damage() {
    let rec = TokenRecord { token: "authcookie_0123-abcd".try_into().unwrap(), name: "ちょこ".try_into().unwrap() };
    let page = rec.encode();
    assert_eq!(TokenRecord::decode(&page), Some(rec.clone()));
    assert_eq!(TokenRecord::decode(&page[..TOKEN_RECORD_LEN - 1]), None);
    let mut forged = page;
    forged[8] = b'\r';
    let crc = crc32(&forged[..252]);
    forged[252..].copy_from_slice(&crc.to_le_bytes());
    assert_eq!(TokenRecord::decode(&forged), None);
    let mut bad = page;
    bad[10] ^= 1;
    assert_eq!(TokenRecord::decode(&bad), None);
    assert_eq!(TokenRecord::decode(&[0xff; 256]), None);
}

#[test]
fn icon_slot_round_trip_and_choice() {
    let mut px = [0u16; ICON_PIXELS];
    for (i, p) in px.iter_mut().enumerate() {
        *p = i as u16 * 7;
    }
    let mut buf = vec![0u8; ICON_SLOT_LEN];
    assert_eq!(IconSlot::encode("file_a:3", 42, &px, &mut buf), ICON_SLOT_LEN);
    let slot = IconSlot::decode(&buf[..ICON_HEADER_LEN]).unwrap();
    assert_eq!(slot.key.as_str(), "file_a:3");
    assert_eq!(slot.seq, 42);
    let mut back = [0u16; ICON_PIXELS];
    assert!(slot.pixels_ok(&buf[ICON_HEADER_LEN..], &mut back));
    assert_eq!(back, px);
    buf[ICON_HEADER_LEN + 5] ^= 0x10;
    assert!(!slot.pixels_ok(&buf[ICON_HEADER_LEN..], &mut back));
    assert!(IconSlot::decode(&[0xff; 128]).is_none());
    assert_eq!(ICON_SLOT_LEN % 256, 0, "ページ単位で書ける");

    let s = |k: &str, seq| Some(IconSlot { key: k.try_into().unwrap(), seq, crc: 0 });
    // 空きがあればそこ
    assert_eq!(pick_slot(&[s("a", 1), None, s("b", 0)], |_| false), 1);
    // 今いる人のものは避けて一番古いもの
    assert_eq!(pick_slot(&[s("a", 5), s("b", 1), s("c", 3)], |k| k == "b"), 2);
    // 全部使っていれば一番古いもの
    assert_eq!(pick_slot(&[s("a", 5), s("b", 1), s("c", 3)], |_| true), 1);
    // 今いる人の絵を追い出さずに書けるか
    assert!(has_spare_slot(&[s("a", 1), None], |_| true));
    assert!(has_spare_slot(&[s("a", 1), s("b", 2)], |k| k == "a"));
    assert!(!has_spare_slot(&[s("a", 1), s("b", 2)], |_| true));
    assert!(!has_spare_slot(&[], |_| false));
}

// ------------------------------------------------------------
// ws
// ------------------------------------------------------------

#[test]
fn ws_key_and_handshake() {
    // RFC 6455 の例の鍵 ("the sample nonce")
    let key = ws::key_base64(b"the sample nonce");
    assert_eq!(key.as_str(), "dGhlIHNhbXBsZSBub25jZQ==");
    let mut req = heapless::String::<256>::new();
    ws::handshake_request(&mut req, "pipeline.vrchat.cloud", "/?authToken=x", &key, "ua/1").unwrap();
    assert!(req.starts_with("GET /?authToken=x HTTP/1.1\r\nHost: pipeline.vrchat.cloud\r\n"));
    assert!(req.ends_with("\r\n\r\n"));

    let ok = b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n\x81\x02hi";
    let n = ws::handshake_response(ok).unwrap();
    assert_eq!(&ok[n..], b"\x81\x02hi");
    assert_eq!(ws::handshake_response(b"HTTP/1.1 101 Switching"), Err(HandshakeError::Incomplete));
    assert_eq!(ws::handshake_response(b"HTTP/1.1 401 Unauthorized\r\n\r\n"), Err(HandshakeError::Status(401)));
    assert_eq!(ws::retry_after(b"HTTP/1.1 429 Too Many Requests\r\nretry-after: 90\r\n\r\n"), Some(90));
    assert_eq!(ws::retry_after(b"HTTP/1.1 429 Too Many Requests\r\n\r\n"), None);
}

/// サーバーのフレーム (マスク無し) を作る
fn server_frame(fin: bool, op: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = vec![(if fin { 0x80 } else { 0 }) | op];
    let n = payload.len();
    if n < 126 {
        v.push(n as u8);
    } else if n <= 0xffff {
        v.push(126);
        v.extend((n as u16).to_be_bytes());
    } else {
        v.push(127);
        v.extend((n as u64).to_be_bytes());
    }
    v.extend(payload);
    v
}

fn decode_all<const N: usize>(dec: &mut Decoder<N>, bytes: &[u8], chunk: usize) -> Vec<String> {
    let mut out = Vec::new();
    for part in bytes.chunks(chunk) {
        dec.feed(part, |f| {
            out.push(match f {
                Frame::Message { text, payload } => format!("msg {text} {}", String::from_utf8_lossy(payload)),
                Frame::TooBig { len } => format!("big {len}"),
                Frame::Ping(p) => format!("ping {}", String::from_utf8_lossy(p)),
                Frame::Pong => "pong".into(),
                Frame::Close(c) => format!("close {c}"),
            })
        })
        .unwrap();
    }
    out
}

#[test]
fn ws_decoder_handles_fragments_control_frames_and_sizes() {
    let long = "x".repeat(300);
    let huge = "y".repeat(70_000);
    let mut stream = Vec::new();
    stream.extend(server_frame(true, ws::OP_TEXT, b"hello"));
    stream.extend(server_frame(false, ws::OP_TEXT, b"frag"));
    stream.extend(server_frame(true, ws::OP_PING, b"p1")); // 断片の間の制御フレーム
    stream.extend(server_frame(true, ws::OP_CONTINUATION, b"ment"));
    stream.extend(server_frame(true, ws::OP_TEXT, long.as_bytes()));
    stream.extend(server_frame(true, ws::OP_TEXT, huge.as_bytes()));
    stream.extend(server_frame(true, ws::OP_PONG, b""));
    stream.extend(server_frame(true, ws::OP_CLOSE, &[0x03, 0xe8]));
    let expect = vec![
        "msg true hello".to_string(),
        "ping p1".into(),
        "msg true fragment".into(),
        format!("msg true {long}"),
        "big 70000".into(),
        "pong".into(),
        "close 1000".into(),
    ];
    for chunk in [1, 3, 7, 1000, 100_000] {
        let mut dec = Decoder::<1024>::new();
        assert_eq!(decode_all(&mut dec, &stream, chunk), expect, "chunk {chunk}");
    }
}

#[test]
fn ws_decoder_rejects_protocol_errors() {
    let mut dec = Decoder::<64>::new();
    assert!(dec.feed(&server_frame(true, ws::OP_CONTINUATION, b"x"), |_| {}).is_err());
    let mut dec = Decoder::<64>::new();
    assert!(dec.feed(&server_frame(false, ws::OP_PING, b"x"), |_| {}).is_err());
    let mut dec = Decoder::<64>::new();
    assert!(dec.feed(&[0x83, 0x00], |_| {}).is_err());
}

#[test]
fn ws_client_frames_are_masked() {
    let mut out = [0u8; 64];
    let n = ws::encode_frame(ws::OP_PING, b"abc", [1, 2, 3, 4], &mut out);
    assert_eq!(&out[..n], &[0x89, 0x83, 1, 2, 3, 4, b'a' ^ 1, b'b' ^ 2, b'c' ^ 3]);
    let payload = vec![7u8; 300];
    let mut out = vec![0u8; 400];
    let n = ws::encode_frame(ws::OP_TEXT, &payload, [9, 9, 9, 9], &mut out);
    assert_eq!(&out[..4], &[0x81, 0x80 | 126, 0x01, 0x2c]);
    assert_eq!(n, 4 + 4 + 300);
}

// ------------------------------------------------------------
// pipeline
// ------------------------------------------------------------

fn event_of(raw: &str) -> (EventKind, FriendEvent) {
    let mut buf = raw.as_bytes().to_vec();
    let (kind, range) = pipeline::split(&mut buf).expect("envelope");
    let mut ev = FriendEvent::default();
    let mut sc = Scanner::new();
    sc.feed(&buf[range], |e| ev.on_event(&e));
    sc.finish(|e| ev.on_event(&e));
    (kind, ev)
}

#[test]
fn pipeline_friend_online_double_encoded() {
    let inner = r#"{"userId":"usr_a","platform":"standalonewindows","location":"wrld_x:1~friends(usr_b)","user":{"id":"usr_a","displayName":"Mi\"kan ☆","status":"ask me","statusDescription":"眠い 😴","userIcon":"https://api.vrchat.cloud/api/1/file/file_i/1/file"}}"#;
    let escaped: String = inner.chars().flat_map(|c| match c {
        '"' => vec!['\\', '"'],
        '\\' => vec!['\\', '\\'],
        c => vec![c],
    }).collect();
    let outer = format!(r#"{{"type":"friend-online","content":"{escaped}"}}"#);
    let (kind, ev) = event_of(&outer);
    assert_eq!(kind, EventKind::Online);
    assert_eq!(ev.user_id.as_str(), "usr_a");
    let f = ev.merged(kind, None);
    assert_eq!(f.name.as_str(), "Mi\"kan ☆");
    assert_eq!(f.status, UserStatus::AskMe);
    assert_eq!(f.note.as_str(), "眠い 😴");
    assert!(f.in_game);
    assert_eq!(f.place, Place::Friends);
    assert!(f.icon.contains("file_i"));
}

#[test]
fn pipeline_active_offline_update_and_location() {
    let (k, ev) = event_of(r#"{"type":"friend-active","content":"{\"userId\":\"usr_a\",\"platform\":\"web\",\"user\":{\"displayName\":\"A\",\"status\":\"active\"}}"}"#);
    assert_eq!(k, EventKind::Active);
    let f = ev.merged(k, None);
    assert!(!f.in_game);

    let (k, ev) = event_of(r#"{"content":"{\"userId\":\"usr_a\",\"platform\":\"android\"}","type":"friend-offline"}"#);
    assert_eq!(k, EventKind::Offline);
    assert_eq!(ev.user_id.as_str(), "usr_a");

    // friend-update は項目のあるものだけ書き換える (画像が無ければアイコンは残す)
    let base = OnlineFriend {
        id: "usr_a".try_into().unwrap(),
        name: "A".try_into().unwrap(),
        icon: "https://api.vrchat.cloud/api/1/file/file_old/1/file".try_into().unwrap(),
        in_game: true,
        ..Default::default()
    };
    let (k, ev) = event_of(r#"{"type":"friend-update","content":"{\"userId\":\"usr_a\",\"user\":{\"status\":\"busy\",\"statusDescription\":\"\"}}"}"#);
    let f = ev.merged(k, Some(&base));
    assert_eq!(f.status, UserStatus::Busy);
    assert!(f.icon.contains("file_old"));
    assert!(f.in_game);

    let (k, ev) = event_of(r#"{"type":"friend-location","content":"{\"userId\":\"usr_a\",\"location\":\"wrld_y:9\",\"world\":{\"id\":\"wrld_y\",\"name\":\"Udon Party\"},\"user\":{}}"}"#);
    assert_eq!(k, EventKind::Location);
    assert_eq!(ev.world_name.as_deref(), Some("Udon Party"));
    let f = ev.merged(k, Some(&base));
    assert_eq!(f.world.as_str(), "wrld_y");
    assert_eq!(f.place, Place::Public);

    // 関係ないもの、壊れたもの
    let (k, _) = event_of(r#"{"type":"notification","content":{"id":"not_x"}}"#);
    assert_eq!(k, EventKind::Other);
    assert!(pipeline::split(&mut b"not json".to_vec()).is_none());
    assert!(pipeline::split(&mut br#"{"type":"friend-online"}"#.to_vec()).is_none());
}

// ------------------------------------------------------------
// png
// ------------------------------------------------------------

/// テスト用の PNG を作る (filter を行ごとに 0〜4 で回す)
fn make_png(w: usize, h: usize, color: u8, depth: u8, px: impl Fn(usize, usize) -> Vec<u8>, palette: Option<(&[[u8; 3]], &[u8])>) -> Vec<u8> {
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut c = kind.to_vec();
        c.extend(data);
        out.extend(&c);
        out.extend(crc32(&c).to_be_bytes());
    }
    let mut raw = Vec::new();
    let row0 = px(0, 0);
    let bpp = row0.len();
    let mut prev = vec![0u8; w * bpp];
    for y in 0..h {
        let cur: Vec<u8> = (0..w).flat_map(|x| px(x, y)).collect();
        let filter = (y % 5) as u8;
        raw.push(filter);
        for i in 0..cur.len() {
            let a = if i >= bpp { cur[i - bpp] as i16 } else { 0 };
            let b = prev[i] as i16;
            let c = if i >= bpp { prev[i - bpp] as i16 } else { 0 };
            let pred = match filter {
                0 => 0,
                1 => a,
                2 => b,
                3 => (a + b) / 2,
                _ => {
                    let p = a + b - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                    if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
                }
            };
            raw.push(cur[i].wrapping_sub(pred as u8));
        }
        prev = cur;
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend((w as u32).to_be_bytes());
    ihdr.extend((h as u32).to_be_bytes());
    ihdr.extend([depth, color, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    if let Some((pal, trns)) = palette {
        chunk(&mut out, b"PLTE", &pal.iter().flatten().copied().collect::<Vec<_>>());
        chunk(&mut out, b"tRNS", trns);
    }
    let z = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6);
    // IDAT を 2 つに分ける (チャンクの境目をまたぐ inflate を試す)
    let (a, b) = z.split_at(z.len() / 3);
    chunk(&mut out, b"IDAT", a);
    chunk(&mut out, b"IDAT", b);
    chunk(&mut out, b"tEXt", b"Comment\0hello");
    chunk(&mut out, b"IEND", &[]);
    out
}

fn decode_png(png: &[u8], chunk: usize) -> Result<Vec<u16>, PngError> {
    let mut d = Box::new(PngIcon::new());
    d.popup_buffer().fill(0xa5); // 前の通知の画素が残っている状態
    d.reset();
    for part in png.chunks(chunk) {
        d.feed(part)?;
    }
    d.finish().map(|p| p.to_vec())
}

fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    ((r as u16 >> 3) << 11) | ((g as u16 >> 2) << 5) | (b as u16 >> 3)
}

#[test]
fn png_quadrants_any_chunking_and_filters() {
    let colors = [[255u8, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255]];
    let png = make_png(128, 128, 2, 8, |x, y| colors[(y / 64) * 2 + x / 64].to_vec(), None);
    for chunk in [1, 13, 500, 1 << 20] {
        let out = decode_png(&png, chunk).unwrap();
        assert_eq!(out[0], rgb565(255, 0, 0), "chunk {chunk}");
        assert_eq!(out[39], rgb565(0, 255, 0));
        assert_eq!(out[39 * 40], rgb565(0, 0, 255));
        assert_eq!(out[39 * 40 + 39], rgb565(255, 255, 255));
    }
}

#[test]
fn png_noise_same_result_for_rgb_and_rgba_and_16bit() {
    let noise = |x: usize, y: usize| -> [u8; 3] {
        let h = (x as u32).wrapping_mul(2654435761) ^ (y as u32).wrapping_mul(40503);
        [(h >> 3) as u8, (h >> 11) as u8, (h >> 19) as u8]
    };
    let rgb = decode_png(&make_png(120, 120, 2, 8, |x, y| noise(x, y).to_vec(), None), 77).unwrap();
    let rgba = decode_png(&make_png(120, 120, 6, 8, |x, y| [&noise(x, y)[..], &[255]].concat(), None), 77).unwrap();
    let rgb16 = decode_png(&make_png(120, 120, 2, 16, |x, y| noise(x, y).iter().flat_map(|&c| [c, 0x5a]).collect(), None), 77).unwrap();
    assert_eq!(rgb, rgba);
    assert_eq!(rgb, rgb16);
}

#[test]
fn png_crops_wide_images_and_handles_alpha_palette_and_grey() {
    // 4:3 のアバターの縮小版: 中央の正方形だけを使う (左右の帯は赤、中は青)
    let png = make_png(160, 120, 2, 8, |x, _| if (20..140).contains(&x) { vec![0, 0, 255] } else { vec![255, 0, 0] }, None);
    let out = decode_png(&png, 4096).unwrap();
    assert!(out.iter().all(|&p| p == rgb565(0, 0, 255)));

    // 透明 → 地の色
    let png = make_png(64, 64, 6, 8, |_, _| vec![255, 255, 255, 0], None);
    let out = decode_png(&png, 4096).unwrap();
    assert!(out.iter().all(|&p| p == rgb565(8, 12, 24)));

    // パレット + tRNS
    let pal = [[10u8, 200, 30], [0, 0, 0]];
    let png = make_png(80, 80, 3, 8, |x, _| vec![(x >= 40) as u8], Some((&pal, &[255, 0])));
    let out = decode_png(&png, 4096).unwrap();
    assert_eq!(out[0], rgb565(10, 200, 30));
    assert_eq!(out[39], rgb565(8, 12, 24));

    // グレー + α
    let png = make_png(40, 40, 4, 8, |_, _| vec![200, 255], None);
    assert!(decode_png(&png, 9).unwrap().iter().all(|&p| p == rgb565(200, 200, 200)));

    // 40 px より小さい画像は引き伸ばす
    let png = make_png(10, 10, 0, 8, |x, y| vec![if (x + y) % 2 == 0 { 0 } else { 255 }], None);
    let out = decode_png(&png, 4096).unwrap();
    assert_eq!(out.len(), ICON_PIXELS);
}

#[test]
fn png_rejects_other_formats_and_truncation() {
    assert_eq!(decode_png(&[0xff, 0xd8, 0xff, 0xe0, 0, 0x10, b'J', b'F', b'I', b'F'], 4), Err(PngError::NotPng(Format::Jpeg)));
    assert_eq!(decode_png(b"RIFF\0\0\0\0WEBPVP8 ", 4), Err(PngError::NotPng(Format::Webp)));
    let png = make_png(64, 64, 2, 8, |_, _| vec![1, 2, 3], None);
    assert_eq!(decode_png(&png[..png.len() / 2], 100), Err(PngError::Corrupt));
}

// ------------------------------------------------------------
// インスタンス、自分の居場所、移った時刻
// ------------------------------------------------------------

fn scan(json: &str, mut on: impl FnMut(&crate::vrc::json_scan::Event<'_>)) {
    let mut sc = Scanner::new();
    sc.feed(json.as_bytes(), |e| on(&e));
    sc.finish(|e| on(&e));
}

#[test]
fn instance_location_and_key() {
    let w = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b";
    let loc = format!("{w}:12345~friends(usr_x)~region(jp)~nonce(ab-cd)");
    assert_eq!(instance_location(&loc), Some(loc.as_str()));
    assert_eq!(instance_location("private"), None);
    assert_eq!(instance_location("offline"), None);
    assert_eq!(instance_location("traveling:traveling"), None);
    assert_eq!(instance_location(&format!("{w}:")), None);
    assert_eq!(instance_location(&format!("{w}:1 2")), None);
    assert_eq!(instance_location(&format!("{w}:1/../x")), None);
    // 192 バイト以上 (切り詰められたかもしれない) は使わない
    assert_eq!(instance_location(&format!("{w}:{}", "1".repeat(160))), None);

    let mut f = OnlineFriend::default();
    set_location(&mut f, &loc);
    assert!(f.in_game);
    assert_eq!(f.world.as_str(), w);
    assert_eq!(f.place, Place::Friends);
    assert_eq!(f.instance, instance_key(&loc));
    assert_ne!(f.instance, 0);
    let mut g = OnlineFriend::default();
    set_location(&mut g, &loc);
    assert_eq!(f.instance, g.instance);
    set_location(&mut g, &format!("{w}:99999"));
    assert_ne!(f.instance, g.instance);
    set_location(&mut g, "private");
    assert_eq!((g.instance, g.place), (0, Place::Private));
}

#[test]
fn instance_users_are_read() {
    let mut r = InstanceReader::default();
    scan(r#"{"id":"wrld_x:1","n_users":12,"userCount":11,"capacity":32,"users":[{"n_users":99}]}"#, |e| r.on_event(e));
    assert_eq!(r.result(), Some((12, 32)));
    let mut r = InstanceReader::default();
    scan(r#"{"userCount":5}"#, |e| r.on_event(e));
    assert_eq!(r.result(), Some((5, 0)));
    let mut r = InstanceReader::default();
    scan(r#"{"capacity":32}"#, |e| r.on_event(e));
    assert_eq!(r.result(), None);
}

#[test]
fn my_location_is_read_from_current_user() {
    let mut r = MyLocationReader::default();
    scan(r#"{"displayName":"me","location":"wrld_a:7~hidden(usr_m)","presence":{"world":"wrld_b","instance":"1"}}"#, |e| r.on_event(e));
    assert_eq!(r.result().as_str(), "wrld_a:7~hidden(usr_m)");
    // location が空なら presence から組み立てる
    let mut r = MyLocationReader::default();
    scan(r#"{"location":"","presence":{"world":"wrld_b","instance":"42~region(jp)","status":"active"}}"#, |e| r.on_event(e));
    assert_eq!(r.result().as_str(), "wrld_b:42~region(jp)");
    let mut r = MyLocationReader::default();
    scan(r#"{"location":"private"}"#, |e| r.on_event(e));
    assert_eq!(r.result().as_str(), "private");
    let mut r = MyLocationReader::default();
    scan(r#"{"location":"offline","presence":{"world":"offline","instance":"offline"}}"#, |e| r.on_event(e));
    assert_eq!(r.result().as_str(), "");
}

#[test]
fn pipeline_my_location_and_world_thumbnail() {
    let (k, ev) = event_of(
        r#"{"type":"user-location","content":"{\"userId\":\"usr_me\",\"location\":\"wrld_y:9~region(jp)\",\"world\":{\"id\":\"wrld_y\",\"name\":\"Udon Party\",\"thumbnailImageUrl\":\"https://api.vrchat.cloud/api/1/image/file_t/2/256\"}}"}"#,
    );
    assert_eq!(k, EventKind::MyLocation);
    assert_eq!(ev.location_raw.as_str(), "wrld_y:9~region(jp)");
    assert_eq!(ev.world_name.as_deref(), Some("Udon Party"));
    assert_eq!(ev.world_thumb.as_str(), "https://api.vrchat.cloud/api/1/image/file_t/2/256");
    assert_eq!(icon_request(&ev.world_thumb).unwrap().api_path.as_deref(), Some("/image/file_t/2/128"));
}

#[test]
fn pipeline_location_sets_instance_and_active_clears_it() {
    let (k, ev) = event_of(r#"{"type":"friend-location","content":"{\"userId\":\"usr_a\",\"location\":\"wrld_y:9~friends(usr_a)\",\"user\":{}}"}"#);
    let f = ev.merged(k, None);
    assert_eq!(f.instance, instance_key("wrld_y:9~friends(usr_a)"));
    assert_ne!(f.instance, 0);
    let (k, ev) = event_of(r#"{"type":"friend-active","content":"{\"userId\":\"usr_a\",\"platform\":\"web\",\"user\":{}}"}"#);
    let g = ev.merged(k, Some(&f));
    assert_eq!((g.instance, g.world.as_str(), g.in_game), (0, "", false));
}

/// 読み直しでも、端末が見たログインの時刻は残す。居場所が同じなら移った時刻も残す
#[test]
fn resync_keeps_times_seen_by_the_device() {
    let mut fav = Favorites::default();
    assert!(fav.insert("usr_b"));
    assert!(fav.insert("usr_c"));
    let mut out = heapless::Vec::<OnlineFriend, ONLINE_MAX>::new();
    let list = r#"[{"id":"usr_b","displayName":"B","location":"wrld_a:1"},{"id":"usr_c","displayName":"C","location":"wrld_a:2"}]"#;
    let mut r = FriendsReader::in_game(200);
    scan(list, |e| r.on_event(e, &fav, &mut out));
    for f in out.iter_mut() {
        f.online_at = 100;
        assert_eq!(f.moved_at, 200);
    }
    let again = r#"[{"id":"usr_b","displayName":"B","location":"wrld_a:1"},{"id":"usr_c","displayName":"C","location":"wrld_a:3"}]"#;
    let mut r = FriendsReader::in_game(500);
    scan(again, |e| r.on_event(e, &fav, &mut out));
    let b = out.iter().find(|f| f.id == "usr_b").unwrap();
    let c = out.iter().find(|f| f.id == "usr_c").unwrap();
    assert_eq!((b.online_at, b.moved_at), (100, 200));
    assert_eq!((c.online_at, c.moved_at), (100, 500));
}

#[test]
fn instance_requests_follow_complete_favorites_in_any_field_order() {
    let mut favorites = Favorites::default();
    favorites.insert("usr_a");
    favorites.insert("usr_b");
    let mut reader = FriendsReader::default();
    let mut online = heapless::Vec::new();
    let mut locations = vec![];
    let mut scanner = Scanner::new();
    let json = br#"[{"location":"wrld_x:1","id":"usr_a"},
                   {"id":"usr_other","location":"wrld_x:2"},
                   {"id":"usr_b","location":"wrld_y:3"},
                   {"id":"usr_a","location":"private"}]"#;
    for part in json.chunks(3) {
        scanner.feed(part, |e| {
            reader.on_event(&e, &favorites, &mut online);
            if let Some(location) = reader.take_location() {
                assert!(matches!(e, crate::vrc::json_scan::Event::End { depth: 2, .. }));
                locations.push(location.to_owned());
                assert!(reader.take_location().is_none());
            }
        });
    }
    assert_eq!(locations, ["wrld_x:1", "wrld_y:3"]);
}

#[test]
fn truncated_location_never_becomes_an_instance_request() {
    use crate::vrc::json_scan::{Event, Kind};
    let mut favorites = Favorites::default();
    favorites.insert("usr_a");
    let mut reader = FriendsReader::default();
    let mut online = heapless::Vec::new();
    for event in [
        Event::Start { kind: Kind::Object, depth: 2, key: "" },
        Event::Str { depth: 2, key: "id", value: "usr_a", truncated: false },
        Event::Str { depth: 2, key: "location", value: "wrld_x:1", truncated: true },
        Event::End { kind: Kind::Object, depth: 2 },
    ] {
        reader.on_event(&event, &favorites, &mut online);
        assert!(reader.take_location().is_none());
    }
}

#[test]
fn friend_list_uses_icon_url_then_current_avatar_image() {
    let mut favorites = Favorites::default();
    favorites.insert("usr_a");
    favorites.insert("usr_b");
    let mut reader = FriendsReader::default();
    let mut online = heapless::Vec::new();
    let mut scanner = Scanner::new();
    let json = br#"[{"id":"usr_a","iconUrl":"https://api.vrchat.cloud/api/1/file/file_a/3/file",
                     "userIcon":"","currentAvatarImageUrl":"https://api.vrchat.cloud/api/1/file/file_c/2/file"},
                    {"id":"usr_b","currentAvatarImageUrl":"https://api.vrchat.cloud/api/1/file/file_b/5/file",
                     "iconUrl":"","currentAvatarThumbnailImageUrl":""}]"#;
    for chunk in json.chunks(7) {
        scanner.feed(chunk, |e| reader.on_event(&e, &favorites, &mut online));
    }
    assert_eq!(icon_request(&online[0].icon).unwrap().api_path.as_deref(), Some("/image/file_a/3/128"));
    assert_eq!(icon_request(&online[1].icon).unwrap().api_path.as_deref(), Some("/image/file_b/5/128"));
}

#[test]
fn location_timer_tracks_first_observation_and_resets_on_travel() {
    let mut old = None;
    for (now, location, start) in [
        (10, "offline", 0),
        (20, "private", 20),
        (60, "private", 20),
        (70, "traveling", 0),
        (80, "private", 80),
        (90, "wrld_x:1", 90),
        (160, "wrld_x:1", 90),
        (180, "wrld_x:2", 180),
        (200, "wrld_y:2", 200),
        (250, "offline", 0),
    ] {
        let mut friend = OnlineFriend::default();
        set_location(&mut friend, location);
        friend.observe_location(old.as_ref(), now);
        assert_eq!(friend.moved_at, start);
        old = Some(friend);
    }
}

#[test]
fn game_only_reader_counts_every_entry_but_keeps_only_players() {
    let mut favorites = Favorites::default();
    for id in ["usr_a", "usr_b", "usr_c", "usr_d", "usr_e"] {
        favorites.insert(id);
    }
    let mut online = heapless::Vec::new();
    let mut reader = FriendsReader::in_game(10);
    scan(r#"[{"id":"usr_a","location":"offline","platform":"web"},
             {"id":"usr_b","location":"","platform":"android"},
             {"id":"usr_c","location":"private"},
             {"id":"usr_d","location":"traveling"},
             {"id":"usr_e","platform":"android","location":"wrld_x:1"}]"#,
         |e| reader.on_event(e, &favorites, &mut online));
    assert_eq!(reader.entries, 5);
    assert_eq!(online.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["usr_c", "usr_d", "usr_e"]);
    for f in &mut online { f.stale = true; }
    let mut reader = FriendsReader::in_game(20);
    scan(r#"[{"id":"usr_c","location":"offline"},{"id":"usr_e","location":"wrld_x:1"}]"#,
         |e| reader.on_event(e, &favorites, &mut online));
    online.retain(|f| !f.stale);
    assert_eq!(online.len(), 1);
    assert_eq!(online[0].id.as_str(), "usr_e");
}

#[test]
fn pipeline_only_keeps_people_still_in_game() {
    let mut base = OnlineFriend::default();
    set_location(&mut base, "wrld_y:1");
    let (k, ev) = event_of(r#"{"type":"friend-online","content":"{\"userId\":\"usr_a\",\"platform\":\"web\",\"location\":\"offline\"}"}"#);
    assert!(!ev.merged(k, None).in_game);
    for kind in [EventKind::Active, EventKind::Offline, EventKind::Location] {
        assert!(!ev.merged(kind, Some(&base)).in_game);
    }
    let (k, ev) = event_of(r#"{"type":"friend-online","content":"{\"userId\":\"usr_a\",\"platform\":\"android\",\"location\":\"private\"}"}"#);
    assert!(ev.merged(k, None).in_game);
}

#[test]
fn login_notice_waits_for_avatar_without_blocking_cached_friends() {
    let friend = |id: &str, icon: &str| OnlineFriend {
        id: id.try_into().unwrap(), icon: icon.try_into().unwrap(), online_at: 10, in_game: true, ..Default::default()
    };
    let mut friends = [
        friend("usr_a", ""),
        friend("usr_b", "https://api.vrchat.cloud/api/1/file/file_b/2/file"),
    ];
    let mut queue = heapless::Vec::new();
    for f in &friends { queue.push(f.id.clone()).unwrap(); }
    assert_eq!(take_ready_notice(&mut queue, &friends, 11, |_| None), None);
    assert_eq!(queue.len(), 2);
    assert_eq!(take_ready_notice(&mut queue, &friends, 12, |_| Some(3)), Some((friends[1].id.clone(), 3)));
    friends[0].icon = "https://api.vrchat.cloud/api/1/file/file_a/1/file".try_into().unwrap();
    assert_eq!(take_ready_notice(&mut queue, &friends, 13, |_| None), None);
    assert_eq!(take_ready_notice(&mut queue, &friends, 14, |_| Some(0)), Some((friends[0].id.clone(), 0)));
    assert!(queue.is_empty());
    for f in &friends { queue.push(f.id.clone()).unwrap(); }
    assert_eq!(take_ready_notice(&mut queue, &friends[..1], 15, |_| None), None);
    assert_eq!(queue.len(), 1);
    assert_eq!(take_ready_notice(&mut queue, &friends, 70, |_| Some(2)), None);
    assert!(queue.is_empty());
}
