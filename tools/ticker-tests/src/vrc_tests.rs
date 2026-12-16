//! `src/vrc/` (VRChat のフレンド表示の試作) のテスト

use crate::vrc::api::*;
use crate::vrc::json_scan::{Event, Kind, Scanner};

/// 全部のイベントを文字列にして集める (断片の大きさを変えて同じになるかを見る)
fn events(text: &[u8], chunk: usize) -> Vec<String> {
    let mut sc = Scanner::new();
    let mut out = Vec::new();
    for part in text.chunks(chunk) {
        sc.feed(part, |e| out.push(format!("{e:?}")));
    }
    sc.finish(|e| out.push(format!("{e:?}")));
    out
}

fn feed_all(text: &[u8], chunk: usize, mut f: impl FnMut(&Event<'_>)) {
    let mut sc = Scanner::new();
    for part in text.chunks(chunk) {
        sc.feed(part, |e| f(&e));
    }
    sc.finish(|e| f(&e));
}

#[test]
fn scanner_reports_depth_keys_and_values() {
    let json = br#"{"a":"x","n":12,"o":{"b":true,"arr":["p",null,{"c":"d"}]},"z":-1.5e3}"#;
    let ev = events(json, 1000);
    let expect = [
        "Start { kind: Object, depth: 1, key: \"\" }",
        "Str { depth: 1, key: \"a\", value: \"x\", truncated: false }",
        "Lit { depth: 1, key: \"n\", value: \"12\" }",
        "Start { kind: Object, depth: 2, key: \"o\" }",
        "Lit { depth: 2, key: \"b\", value: \"true\" }",
        "Start { kind: Array, depth: 3, key: \"arr\" }",
        "Str { depth: 3, key: \"\", value: \"p\", truncated: false }",
        "Lit { depth: 3, key: \"\", value: \"null\" }",
        "Start { kind: Object, depth: 4, key: \"\" }",
        "Str { depth: 4, key: \"c\", value: \"d\", truncated: false }",
        "End { kind: Object, depth: 4 }",
        "End { kind: Array, depth: 3 }",
        "End { kind: Object, depth: 2 }",
        "Lit { depth: 1, key: \"z\", value: \"-1.5e3\" }",
        "End { kind: Object, depth: 1 }",
    ];
    assert_eq!(ev, expect);
}

#[test]
fn scanner_is_independent_of_chunk_boundaries() {
    let json = "{ \"name\" : \"ちょこ\\u3061\\ud83c\\udf6b\\n\\\"q\\\"\", \"list\" : [ 1 , 2 ] , \"x\":{} }".as_bytes();
    let whole = events(json, json.len());
    for chunk in 1..8 {
        assert_eq!(events(json, chunk), whole, "chunk {chunk}");
    }
    assert!(whole.iter().any(|e| e.contains("value: \"ちょこち🍫\\n\\\"q\\\"\"")), "{whole:?}");
}

#[test]
fn scanner_truncates_long_strings_on_char_boundary() {
    let long = format!("a{}", "あ".repeat(100)); // 301 バイト
    let json = format!("{{\"k\":\"{long}\",\"after\":\"ok\"}}");
    let mut got = Vec::new();
    feed_all(json.as_bytes(), 7, |e| {
        if let Event::Str { key, value, truncated, .. } = e {
            got.push((key.to_string(), value.to_string(), *truncated));
        }
    });
    assert_eq!(got[0].0, "k");
    assert!(got[0].2);
    assert_eq!(got[0].1.len(), 190); // 192 を超えず、文字の途中で切らない (1 + 3 × 63)
    assert!(got[0].1.chars().skip(1).all(|c| c == 'あ'));
    assert_eq!(got[1], ("after".into(), "ok".into(), false));
}

#[test]
fn scanner_survives_garbage() {
    let mut sc = Scanner::new();
    let junk: Vec<u8> = (0..=255u8).cycle().take(5000).collect();
    sc.feed(&junk, |_| {});
    sc.feed(b"]]]]}}}}\\u", |_| {});
    sc.reset();
    let mut n = 0;
    sc.feed(br#"{"a":1}"#, |_| n += 1);
    assert_eq!(n, 3);
}

/// 仕様の例 (responses/authentication/DeviceCodeResponse.yaml)
const DEVICE_CODE: &str = r#"{"deviceCode":"dc_gTCSGMaSlmuq5Yr7smfMVJrn3Ugp2seK","expiresIn":300,"interval":5,"userCode":"U4RQANX4","verificationUrl":"https://vrchat.com/home/device","verificationUrlComplete":"https://vrchat.com/home/device?code=U4RQANX4&source=app"}"#;

#[test]
fn device_code_is_parsed() {
    let mut dc = DeviceCode::default();
    feed_all(DEVICE_CODE.as_bytes(), 9, |e| dc.on_event(e));
    assert!(dc.is_valid());
    assert_eq!(dc.device_code, "dc_gTCSGMaSlmuq5Yr7smfMVJrn3Ugp2seK");
    assert_eq!(dc.user_code, "U4RQANX4");
    assert_eq!(dc.url, "https://vrchat.com/home/device");
    assert_eq!(dc.url_complete, "https://vrchat.com/home/device?code=U4RQANX4&source=app");
    assert_eq!((dc.expires_in, dc.interval, dc.poll_secs(), dc.lifetime_secs()), (300, 5, 5, 300));
    assert_eq!(status_body(&dc.device_code).unwrap(), r#"{"deviceCode":"dc_gTCSGMaSlmuq5Yr7smfMVJrn3Ugp2seK"}"#);
}

#[test]
fn device_code_rejects_odd_values() {
    let mut dc = DeviceCode::default();
    feed_all(br#"{"deviceCode":"dc_x\"}","userCode":"A","verificationUrlComplete":"https://evil.example/"}"#, 64, |e| dc.on_event(e));
    assert!(!dc.is_valid());
    assert!(status_body("a\"b").is_none());
    assert!(status_body("").is_none());
    assert_eq!(DeviceCode::default().poll_secs(), 5);
}

fn status_of(json: &str) -> StatusReader {
    let mut r = StatusReader::default();
    feed_all(json.as_bytes(), 5, |e| r.on_event(e));
    r
}

#[test]
fn device_status_is_classified() {
    assert_eq!(status_of(r#"{"status":"pending"}"#).status, DeviceStatus::Pending);
    assert_eq!(
        status_of(r#"{"error":{"message":"authorization_pending","status_code":400}}"#).status,
        DeviceStatus::Pending
    );
    assert_eq!(status_of(r#"{"error":{"message":"slow_down","status_code":400}}"#).status, DeviceStatus::SlowDown);
    assert_eq!(status_of(r#"{"error":{"message":"expired_token","status_code":400}}"#).status, DeviceStatus::Expired);
    assert_eq!(status_of(r#"{"weird":1}"#).status, DeviceStatus::Unknown);
    let approved = status_of(
        r#"{"user":{"id":"usr_1","pastDisplayNames":[{"displayName":"old"}],"displayName":"ちょこ☆","status":"active"}}"#,
    );
    assert_eq!(approved.status, DeviceStatus::Approved);
    assert_eq!(approved.display_name, "ちょこ☆");
}

#[test]
fn auth_cookie_is_extracted() {
    let set = "auth=authcookie_00000000-0000-0000-0000-000000000000; Max-Age=31556952; Path=/; Expires=Tue, 26 Oct 2027 03:41:38 GMT; HttpOnly; SameSite=Lax";
    assert_eq!(auth_cookie(set), Some("authcookie_00000000-0000-0000-0000-000000000000"));
    assert_eq!(auth_cookie("auth=; Max-Age=0"), None);
    assert_eq!(auth_cookie("twoFactorAuth=abc; Path=/"), None);
    assert_eq!(auth_cookie("authx=abc"), None);
    assert_eq!(auth_cookie("auth=a b"), None);
    assert_eq!(cookie_header("authcookie_1").unwrap(), "auth=authcookie_1");
}

#[test]
fn favorites_collect_friend_ids_and_groups() {
    let page = r#"[
      {"favoriteId":"usr_aaaaaaaa-0000-0000-0000-000000000001","id":"fvrt_1","tags":["group_0"],"type":"friend"},
      {"favoriteId":"usr_aaaaaaaa-0000-0000-0000-000000000002","id":"fvrt_2","tags":["group_1","group_2"],"type":"friend"},
      {"favoriteId":"wrld_x","id":"fvrt_3","tags":["worlds1"],"type":"world"},
      {"favoriteId":"usr_aaaaaaaa-0000-0000-0000-000000000001","id":"fvrt_4","tags":["group_2"],"type":"friend"}
    ]"#;
    let mut fav = Favorites::default();
    let mut r = FavoritesReader::default();
    feed_all(page.as_bytes(), 13, |e| r.on_event(e, &mut fav));
    assert_eq!(r.entries, 4);
    assert_eq!(fav.ids.len(), 2);
    assert!(fav.contains("usr_aaaaaaaa-0000-0000-0000-000000000002"));
    assert_eq!(fav.per_group, [1, 1, 1]);
}

#[test]
fn friends_keep_only_favorites_and_sort() {
    let mut fav = Favorites::default();
    assert!(fav.insert("usr_b"));
    assert!(fav.insert("usr_c"));
    assert!(fav.insert("usr_d"));
    let page = r#"[
      {"id":"usr_a","displayName":"A","status":"join me","location":"wrld_1:1","tags":["x"],"bio":"long \"text\""},
      {"id":"usr_b","displayName":"Bさん","status":"busy","location":"private","tags":[]},
      {"id":"usr_c","displayName":"C","status":"active","location":"offline"},
      {"id":"usr_d","displayName":"D","status":"join me","location":"wrld_2:5~private"}
    ]"#;
    let mut out = heapless::Vec::<OnlineFriend, ONLINE_MAX>::new();
    let mut r = FriendsReader::default();
    feed_all(page.as_bytes(), 3, |e| r.on_event(e, &fav, &mut out));
    assert_eq!((r.entries, r.matched), (4, 3));
    sort_online(&mut out);
    let names: Vec<&str> = out.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["D", "Bさん", "C"]);
    assert!(out[0].in_game && out[1].in_game && !out[2].in_game);
    assert_eq!(out[1].status, UserStatus::Busy);
}

/// 読み直しは今の一覧を書き換える (同じ人を二重に入れない、まだ確かめていない人の印を消す)
#[test]
fn friends_resync_updates_in_place() {
    let mut fav = Favorites::default();
    assert!(fav.insert("usr_b"));
    assert!(fav.insert("usr_c"));
    let mut out = heapless::Vec::<OnlineFriend, ONLINE_MAX>::new();
    let first = r#"[{"id":"usr_b","displayName":"B","status":"busy","location":"private"},{"id":"usr_c","displayName":"C","status":"active","location":"offline"}]"#;
    let mut r = FriendsReader::default();
    feed_all(first.as_bytes(), 3, |e| r.on_event(e, &fav, &mut out));
    assert_eq!(out.len(), 2);
    for f in out.iter_mut() {
        f.stale = true;
    }
    let again = r#"[{"id":"usr_b","displayName":"B2","status":"join me","location":"private"}]"#;
    let mut r = FriendsReader::default();
    feed_all(again.as_bytes(), 3, |e| r.on_event(e, &fav, &mut out));
    assert_eq!(out.len(), 2);
    let b = out.iter().find(|f| f.id == "usr_b").unwrap();
    assert_eq!((b.name.as_str(), b.stale), ("B2", false));
    assert!(out.iter().find(|f| f.id == "usr_c").unwrap().stale);
}

#[test]
fn error_message_is_read() {
    let mut r = ErrorReader::default();
    feed_all(br#"{"error":{"message":"\"Missing Credentials\"","status_code":401}}"#, 4, |e| r.on_event(e));
    assert_eq!(r.message, "\"Missing Credentials\"");
}

#[test]
fn user_agent_names_app_and_contact() {
    assert!(USER_AGENT.starts_with("aki300yenLCD-vrc-probe/"));
    assert!(USER_AGENT.contains(" https://github.com/"));
    let _ = Kind::Object;
}

// ------------------------------------------------------------
// 画面 (`vrc::screen`)。VRC_PREVIEW_DIR があればそこに PPM で書き出す (見本の画像)
// ------------------------------------------------------------

use crate::vrc::screen::{self, Frame, HEIGHT, WIDTH};

fn new_frame() -> Vec<u16> {
    vec![0u16; (WIDTH * HEIGHT) as usize]
}

fn save_ppm(name: &str, data: &[u16]) {
    let Ok(dir) = std::env::var("VRC_PREVIEW_DIR") else { return };
    save_ppm_in(&dir, name, data);
}

fn save_ppm_in(dir: &str, name: &str, data: &[u16]) {
    let mut out = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
    for &p in data {
        let r = ((p >> 11) & 0x1f) as u32 * 255 / 31;
        let g = ((p >> 5) & 0x3f) as u32 * 255 / 63;
        let b = (p & 0x1f) as u32 * 255 / 31;
        out.extend([r as u8, g as u8, b as u8]);
    }
    std::fs::write(format!("{dir}/{name}.ppm"), out).unwrap();
}

fn sample_code() -> DeviceCode {
    let mut code = DeviceCode::default();
    feed_all(DEVICE_CODE.as_bytes(), 7, |e| code.on_event(e));
    assert!(code.is_valid());
    code
}

fn friend(id: &str, name: &str, status: UserStatus, in_game: bool) -> OnlineFriend {
    OnlineFriend { id: id.try_into().unwrap(), name: name.try_into().unwrap(), status, in_game, ..Default::default() }
}

#[test]
fn login_screen_draws_a_qr_on_the_left() {
    let code = sample_code();
    let mut data = new_frame();
    screen::draw_login(&mut Frame(&mut data), &code, 287, "承認を待っています…");
    save_ppm("login", &data);
    // QR の白い余白が左上 (2..) にあり、真ん中あたりに黒いマスもある
    let at = |x: i32, y: i32| data[(y * WIDTH + x) as usize];
    let white_cells = (0..96).filter(|&y| at(4, y) == screen::WHITE).count();
    assert!(white_cells > 60, "QR の白い余白が無い: {white_cells}");
    let black_in_qr = (10..80).flat_map(|y| (10..80).map(move |x| (x, y))).filter(|&(x, y)| at(x, y) == screen::BLACK).count();
    assert!(black_in_qr > 500, "QR のマスが無い: {black_in_qr}");
    // 右側に文字がある
    assert!(data.iter().skip(100).any(|&p| p == screen::YELLOW));
}

#[test]
fn qr_fits_the_screen_for_long_urls() {
    // verificationUrlComplete が長くなっても Version 8 / 96 px に収まるか
    let url = format!("https://vrchat.com/home/device?code={}", "A".repeat(60));
    let mut data = new_frame();
    let w = screen::draw_qr(&mut Frame(&mut data), &url, 0);
    assert!(w > 0 && w <= HEIGHT, "{w}");
}

#[test]
fn result_screen_lists_friends_and_overflow() {
    let mut favorites = Favorites::default();
    let mut online = Vec::new();
    let names = [
        ("ちょこ☆", UserStatus::JoinMe, true),
        ("Alice", UserStatus::Active, true),
        ("ぼぶ", UserStatus::AskMe, true),
        ("Carol_VR", UserStatus::Busy, true),
        ("でいぶ", UserStatus::Active, false),
        ("Eve", UserStatus::JoinMe, false),
        ("ふらんく", UserStatus::Active, true),
        ("Grace", UserStatus::AskMe, false),
        ("はなこ", UserStatus::Active, true),
        ("Ivan", UserStatus::Busy, false),
        ("じゅん", UserStatus::Active, true),
        ("Kate", UserStatus::JoinMe, true),
        ("Leo", UserStatus::Active, false),
        ("みく", UserStatus::Active, true),
    ];
    for (i, (name, status, in_game)) in names.iter().enumerate() {
        let id = format!("usr_{i:08}-0000-0000-0000-000000000000");
        assert!(favorites.insert(&id));
        online.push(friend(&id, name, *status, *in_game));
    }
    sort_online(&mut online);
    let mut data = new_frame();
    screen::draw_result(&mut Frame(&mut data), "fnc", &favorites, &online, true);
    save_ppm("result_many", &data);
    // 3 列目の最後のマスに「ほか N人」(灰色) がある
    assert!(data.iter().any(|&p| p == screen::GREY));

    let mut data = new_frame();
    screen::draw_result(&mut Frame(&mut data), "fnc", &favorites, &online[..5], true);
    save_ppm("result_few", &data);
    let mut data = new_frame();
    screen::draw_result(&mut Frame(&mut data), "fnc", &favorites, &[], true);
    save_ppm("result_none", &data);
    let mut data = new_frame();
    screen::draw_message(&mut Frame(&mut data), "うまくいかなかった", &["HTTP 429 (混んでいるみたい)", "60 秒後にやり直すね"], screen::RED);
    save_ppm("error", &data);
}

// ------------------------------------------------------------
// 常時表示版の画面 (`vrc::design`)。見本のアイコンは作り物 (色の地 + 簡単な顔)、名前も架空
// ------------------------------------------------------------

use crate::vrc::design::{self, Card, Design, Header, IconRef, Link};

/// 作り物のアイコン (size×size)。`hue` で地の色を変え、`kind` で顔の形を変える
fn fake_icon(size: u16, hue: u32, kind: u32) -> Vec<u16> {
    let s = size as i32;
    let mut px = vec![0u16; (s * s) as usize];
    let hsv = |h: u32, v: f32| -> (f32, f32, f32) {
        let h = (h % 360) as f32 / 60.0;
        let c = v * 0.75;
        let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = v - c;
        (r + m, g + m, b + m)
    };
    for y in 0..s {
        for x in 0..s {
            let t = (x + y) as f32 / (2 * s) as f32;
            let (mut r, mut g, mut b) = hsv(hue + (t * 40.0) as u32, 0.55 + 0.35 * (1.0 - t));
            // 顔 (明るい丸) と目
            let cx = s as f32 * 0.5;
            let cy = s as f32 * (0.55 + 0.04 * (kind % 3) as f32);
            let fr = s as f32 * (0.30 + 0.03 * (kind % 2) as f32);
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            if dx * dx + dy * dy < fr * fr {
                (r, g, b) = (0.98, 0.88, 0.80);
                let ey = cy - fr * 0.15;
                for ex in [cx - fr * 0.38, cx + fr * 0.38] {
                    let ddx = x as f32 + 0.5 - ex;
                    let ddy = y as f32 + 0.5 - ey;
                    if ddx * ddx + ddy * ddy * 0.5 < (fr * 0.13).powi(2) {
                        let (er, eg, eb) = hsv(hue + 180, 0.6);
                        (r, g, b) = (er * 0.6, eg * 0.6, eb * 0.6);
                    }
                }
                // 口
                if (dy - fr * 0.35).abs() < fr * 0.06 && dx.abs() < fr * 0.25 {
                    (r, g, b) = (0.75, 0.35, 0.40);
                }
            } else if kind % 4 == 1 && dy < -fr * 0.6 && dx.abs() < fr * 1.1 {
                // 帽子 / 髪
                let (hr, hg, hb) = hsv(hue + 200, 0.35);
                (r, g, b) = (hr, hg, hb);
            } else if kind % 4 == 2 && (dx.abs() - fr * 0.8).abs() < fr * 0.25 && dy < -fr * 0.5 && dy > -fr * 1.4 {
                // 耳
                (r, g, b) = (0.98, 0.88, 0.80);
            }
            let p = ((r.clamp(0.0, 1.0) * 31.0) as u16) << 11
                | ((g.clamp(0.0, 1.0) * 63.0) as u16) << 5
                | (b.clamp(0.0, 1.0) * 31.0) as u16;
            px[(y * s + x) as usize] = p;
        }
    }
    px
}

struct Sample {
    name: &'static str,
    status: UserStatus,
    in_game: bool,
    place: &'static str,
    note: &'static str,
    icon: Option<Vec<u16>>,
}

fn samples(n: usize) -> Vec<Sample> {
    let base: [(&str, UserStatus, bool, &str, &str); 14] = [
        ("Mikan", UserStatus::JoinMe, true, "The Black Cat", "みんなおいで〜"),
        ("Sora_7", UserStatus::JoinMe, true, "Japan Street", ""),
        ("ねこまた", UserStatus::Active, true, "プライベート", "作業中"),
        ("Kurogane", UserStatus::Active, true, "Midnight Rooftop", ""),
        ("Hinata", UserStatus::Active, true, "フレンド+", "眠い"),
        ("Tsukimi Dango", UserStatus::AskMe, true, "プライベート", "声かけてね"),
        ("Yuzu", UserStatus::AskMe, true, "Movie & Chill", ""),
        ("Aoi.", UserStatus::Busy, true, "プライベート", "撮影中"),
        ("Pikopiko", UserStatus::Active, false, "", ""),
        ("Shiro", UserStatus::Active, false, "", "スマホから"),
        ("Rin", UserStatus::JoinMe, true, "Udon Party", ""),
        ("Haru_bot", UserStatus::Active, true, "ホーム", ""),
        ("Kotone", UserStatus::AskMe, true, "フレンド+", ""),
        ("Natsume", UserStatus::Busy, false, "", "会議"),
    ];
    base.iter()
        .cycle()
        .take(n)
        .enumerate()
        .map(|(i, &(name, status, in_game, place, note))| Sample {
            name,
            status,
            in_game,
            place,
            note,
            // 2 人に 1 人くらいアイコンが取れなかった体にはしない (1 人だけ無し)
            icon: if i == 4 { None } else { Some(fake_icon(64, (i as u32 * 47 + 10) % 360, i as u32)) },
        })
        .collect()
}

fn cards(s: &[Sample]) -> Vec<Card<'_>> {
    s.iter()
        .map(|s| Card {
            name: s.name,
            status: s.status,
            in_game: s.in_game,
            place: s.place,
            note: s.note,
            icon: s.icon.as_ref().map(|px| IconRef { size: 64, px }),
            ..Card::default()
        })
        .collect()
}

#[test]
fn designs_render_every_page_without_panicking() {
    for n in [0usize, 1, 5, 6, 9, 14, 30] {
        let s = samples(n);
        let c = cards(&s);
        let h = Header { online: n, favorites: 18, me: "chocolat", link: Link::Live };
        for d in Design::ALL {
            for page in 0..d.pages(n) + 1 {
                let mut data = new_frame();
                design::draw(&mut Frame(&mut data), d, &h, &c, page);
            }
        }
    }
}

#[test]
fn tiles_paginate_by_six_and_list_by_eight() {
    assert_eq!(Design::Tiles.pages(0), 1);
    assert_eq!(Design::Tiles.pages(6), 1);
    assert_eq!(Design::Tiles.pages(7), 2);
    assert_eq!(Design::List.pages(16), 2);
    assert_eq!(Design::List.pages(17), 3);
    assert_eq!(Design::Spotlight.pages(5), 5);
}

#[test]
fn design_previews() {
    let s = samples(12);
    let c = cards(&s);
    let live = Header { online: 12, favorites: 18, me: "chocolat", link: Link::Live };
    for (d, name) in [(Design::Tiles, "a_tiles"), (Design::List, "b_list"), (Design::Spotlight, "c_spotlight")] {
        for page in 0..2 {
            let mut data = new_frame();
            design::draw(&mut Frame(&mut data), d, &live, &c, page);
            save_ppm(&format!("design_{name}_{page}"), &data);
        }
    }
    let syncing = Header { online: 0, favorites: 18, me: "chocolat", link: Link::Syncing };
    let mut data = new_frame();
    design::draw(&mut Frame(&mut data), Design::Tiles, &syncing, &[], 0);
    save_ppm("design_empty_syncing", &data);
}

// ------------------------------------------------------------
// 次の画面の案 (`vrc::layouts`)。居場所・人数・時間・NEW は作り物
// ------------------------------------------------------------

use crate::vrc::layouts::{self, Clock, Head, Layout, MePlace, NoticeKind};

struct Next {
    name: &'static str,
    status: UserStatus,
    in_game: bool,
    place: &'static str,
    note: &'static str,
    instance: u32,
    users: Option<(u16, u16)>,
    since: Option<u16>,
    fresh: bool,
}

fn next_samples() -> Vec<(Next, Vec<u16>)> {
    use UserStatus::*;
    let bc = Some((12, 32));
    let rows = [
        Next { name: "Mikan", status: JoinMe, in_game: true, place: "The Black Cat", note: "みんなおいで〜", instance: 1, users: bc, since: Some(42), fresh: false },
        Next { name: "Sora_7", status: JoinMe, in_game: true, place: "The Black Cat", note: "", instance: 1, users: bc, since: Some(8), fresh: false },
        Next { name: "Rin", status: Active, in_game: true, place: "The Black Cat", note: "", instance: 1, users: bc, since: Some(2), fresh: true },
        Next { name: "Kurogane", status: Active, in_game: true, place: "Midnight Rooftop", note: "", instance: 2, users: Some((6, 16)), since: Some(75), fresh: false },
        Next { name: "Yuzu", status: AskMe, in_game: true, place: "Movie & Chill", note: "映画見てる", instance: 3, users: Some((3, 12)), since: Some(130), fresh: false },
        Next { name: "Tsukimi Dango", status: AskMe, in_game: true, place: "Movie & Chill", note: "声かけてね", instance: 3, users: Some((3, 12)), since: None, fresh: false },
        Next { name: "ねこまた", status: Active, in_game: true, place: "プライベート", note: "作業中", instance: 0, users: None, since: Some(25), fresh: false },
        Next { name: "Aoi.", status: Busy, in_game: true, place: "プライベート", note: "撮影中", instance: 0, users: None, since: None, fresh: false },
        Next { name: "Shiro", status: Active, in_game: false, place: "", note: "スマホから", instance: 0, users: None, since: None, fresh: true },
    ];
    rows.into_iter()
        .enumerate()
        .map(|(i, r)| (r, fake_icon(64, (i as u32 * 47 + 10) % 360, i as u32)))
        .collect()
}

fn next_cards(s: &[(Next, Vec<u16>)]) -> Vec<Card<'_>> {
    s.iter()
        .map(|(n, px)| Card {
            name: n.name,
            status: n.status,
            in_game: n.in_game,
            place: n.place,
            note: n.note,
            icon: Some(IconRef { size: 64, px }),
            instance: n.instance,
            users: n.users,
            since_min: n.since,
            with_me: false,
            fresh: n.fresh,
            world_icon: None,
        })
        .collect()
}

fn next_head() -> Head<'static> {
    Head {
        clock: Some(Clock { month: 12, day: 16, weekday: 3, hour: 16, minute: 15 }),
        synced: Some(Clock { month: 12, day: 16, weekday: 3, hour: 16, minute: 14 }),
        last_login_min: Some(2 * 1440 + 300),
        online: 9,
        favorites: 18,
        link: Link::Live,
        me: MePlace { world: "The Black Cat", users: Some((12, 32)), since_min: Some(25), instance: 1 },
    }
}

#[test]
fn layouts_render_every_page_without_panicking() {
    let s = next_samples();
    let c = next_cards(&s);
    for take in [0usize, 1, 3, 9] {
        for l in Layout::ALL {
            for page in 0..layouts::pages(l, &c[..take], 1) + 1 {
                for phase in 0..2 {
                    let mut data = new_frame();
                    layouts::draw(&mut Frame(&mut data), l, &next_head(), &c[..take], page, phase);
                }
            }
        }
    }
    let mut data = new_frame();
    for k in [NoticeKind::Online, NoticeKind::Active, NoticeKind::Offline] {
        layouts::draw_banner(&mut Frame(&mut data), &c[0], k);
        layouts::draw_spotlight_notice(&mut Frame(&mut data), &c[0], k);
    }
}

#[test]
fn since_and_users_labels() {
    assert_eq!(layouts::since_long(8).as_str(), "8分");
    assert_eq!(layouts::since_long(60).as_str(), "1時間");
    assert_eq!(layouts::since_long(75).as_str(), "1時間15分");
    assert_eq!(layouts::since_short(75).as_str(), "1h15");
    assert_eq!(layouts::users_label((12, 32)).as_str(), "12/32人");
    assert_eq!(layouts::users_label((3, 0)).as_str(), "3人");
}

#[test]
fn layout_previews() {
    let s = next_samples();
    let c = next_cards(&s);
    let h = next_head();
    for (l, name) in [(Layout::TilesPlus, "a_tiles"), (Layout::Worlds, "b_worlds"), (Layout::Trio, "c_trio")] {
        for page in 0..2 {
            let mut data = new_frame();
            layouts::draw(&mut Frame(&mut data), l, &h, &c, page, 0);
            save_ppm(&format!("next_{name}_{page}"), &data);
        }
    }
    let mut data = new_frame();
    layouts::draw(&mut Frame(&mut data), Layout::TilesPlus, &h, &c, 0, 1);
    save_ppm("next_a_tiles_0_phase1", &data);
    // 通知: 帯 (A の上に) と全体
    let mut data = new_frame();
    layouts::draw(&mut Frame(&mut data), Layout::TilesPlus, &h, &c, 0, 0);
    layouts::draw_banner(&mut Frame(&mut data), &c[2], NoticeKind::Online);
    save_ppm("next_notice_banner", &data);
    let mut data = new_frame();
    layouts::draw_spotlight_notice(&mut Frame(&mut data), &c[2], NoticeKind::Online);
    save_ppm("next_notice_full", &data);
}

// ------------------------------------------------------------
// 作り物のワールドの絵 (見本用)
// ------------------------------------------------------------

/// 作り物のワールドの絵 (空、地面、建物の影)
fn fake_world(size: u16, kind: u32) -> Vec<u16> {
    let s = size as i32;
    let skies = [(8u16, 10u16, 24u16), (30, 20, 12), (4, 24, 28), (20, 8, 22)];
    let (sr, sg, sb) = skies[kind as usize % skies.len()];
    let mut px = vec![0u16; (s * s) as usize];
    for y in 0..s {
        for x in 0..s {
            let t = y as u16 * 16 / size;
            let (mut r, mut g, mut b) = (sr + t, sg + t * 2, sb + t);
            // 月 / 太陽
            let (dx, dy) = (x - s * 3 / 4, y - s / 4);
            if dx * dx + dy * dy < (s / 8) * (s / 8) {
                (r, g, b) = (31, 58, 20);
            }
            // 建物の影
            let hgt = s / 2 + ((x * 7 + kind as i32 * 13) % 5) * s / 20 - if (x / (s / 6)) % 2 == 0 { s / 8 } else { 0 };
            if y > hgt {
                (r, g, b) = (3, 4, 8);
                if (x % 5 == 2) && (y % 6 == 3) && y < s - 4 {
                    (r, g, b) = (30, 52, 10);
                }
            }
            px[(y * s + x) as usize] = (r.min(31) << 11) | (g.min(63) << 5) | b.min(31);
        }
    }
    px
}

// ------------------------------------------------------------
// 飾りなしの案 (`vrc::clean`)
// ------------------------------------------------------------

use crate::vrc::clean::{self, CleanLayout};

#[test]
fn clean_renders_every_page_without_panicking() {
    let s = next_samples();
    let c = next_cards(&s);
    for take in [0usize, 1, 3, 9] {
        for l in CleanLayout::ALL {
            for page in 0..clean::pages(l, &c[..take]) + 1 {
                let mut data = new_frame();
                clean::draw(&mut Frame(&mut data), l, &next_head(), &c[..take], page);
            }
        }
    }
}

/// `vrc_friends` の画面 (案C) の見本。14 人いる体にする (ページの数が分かるように)。
/// ワールドの絵はファームと同じく 40 px の正方形に切り抜いたもの
#[test]
fn clean_previews() {
    let mut s = next_samples();
    let extra = next_samples();
    for (mut n, px) in extra.into_iter().take(5) {
        n.name = match n.name {
            "Mikan" => "Hinata",
            "Sora_7" => "Kotone",
            "Rin" => "Natsume",
            "Kurogane" => "Pikopiko",
            _ => "Haru_bot",
        };
        n.fresh = false;
        n.instance += 10;
        n.place = ["Japan Street", "Udon Party", "Japan Street", "Night Pool", "Japan Street"][s.len() % 5];
        n.users = Some((7, 40));
        s.push((n, px));
    }
    let worlds: Vec<(&'static str, Vec<u16>)> =
        ["The Black Cat", "Midnight Rooftop", "Movie & Chill", "Japan Street", "Udon Party", "Night Pool"]
            .into_iter()
            .enumerate()
            .map(|(i, n)| (n, fake_world(40, i as u32)))
            .collect();
    let mut c = next_cards(&s);
    c.retain(|card| card.in_game);
    for card in &mut c {
        card.world_icon = worlds.iter().find(|(n, _)| *n == card.place).map(|(_, px)| IconRef { size: 40, px });
    }
    let h = Head { online: c.len(), ..next_head() };
    for (l, name) in [(CleanLayout::Grid6, "grid6"), (CleanLayout::Grid6Thumb, "grid6_thumb")] {
        for page in 0..clean::pages(l, &c) {
            let mut data = new_frame();
            clean::draw(&mut Frame(&mut data), l, &h, &c, page);
            save_ppm(&format!("clean_{name}_{page}"), &data);
        }
    }
    // ログインの知らせ (真ん中の札)。止まった姿
    let mut who = c[3];
    who.fresh = true;
    let mut data = new_frame();
    clean::draw(&mut Frame(&mut data), CleanLayout::Grid6Thumb, &h, &c, 0);
    clean::draw_login_popup(&mut Frame(&mut data), &who, NoticeKind::Online, 2000);
    save_ppm("clean_login_popup", &data);
    // 漢字の名前 (大きな字の表に無い字は本文の字を拡大して描く)
    let mut kanji = who;
    kanji.name = "黒鉄の魔法使い";
    let mut data = new_frame();
    clean::draw(&mut Frame(&mut data), CleanLayout::Grid6Thumb, &h, &c, 0);
    clean::draw_login_popup(&mut Frame(&mut data), &kanji, NoticeKind::Online, 2000);
    save_ppm("clean_login_popup_kanji", &data);
    // 動き: VRC_ANIM_DIR があれば 30 fps のコマを書く (ffmpeg で GIF にする)
    if let Ok(dir) = std::env::var("VRC_ANIM_DIR") {
        let mut n = 0;
        // 札が出る前の 0.5 秒 → 知らせ → 引っ込んだ後の 0.5 秒
        for ms in (0..clean::POPUP_MS + 1000).step_by(33) {
            let mut data = new_frame();
            let active = (500..500 + clean::POPUP_MS).contains(&ms);
            let moving = active && !clean::popup_stationary(ms - 500);
            clean::begin_grid(&mut Frame(&mut data), CleanLayout::Grid6Thumb, &h, &c, 0, false);
            for (i, card) in c.iter().take(clean::GRID6_PER_PAGE).enumerate() {
                clean::draw_grid6_cell(&mut Frame(&mut data), i, card, true, moving);
            }
            if active {
                clean::draw_login_popup(&mut Frame(&mut data), &who, NoticeKind::Online, ms - 500);
            }
            save_ppm_in(&dir, &format!("f{n:04}"), &data);
            n += 1;
        }
    }
    // だれもいない、自分がゲームの外
    let mut data = new_frame();
    let out = Head { online: 0, me: MePlace { world: "", users: None, since_min: None, instance: 0 }, ..next_head() };
    clean::draw(&mut Frame(&mut data), CleanLayout::Grid6Thumb, &out, &[], 0);
    save_ppm("clean_empty", &data);
    // だれもいない。最近オフラインになった人を灰色で並べる (新しい順、時間はオフラインになってから)
    let mut off: Vec<Card<'_>> = c.iter().take(5).copied().collect();
    for (card, m) in off.iter_mut().zip([3u16, 18, 52, 140, 400]) {
        card.status = UserStatus::Offline;
        card.in_game = false;
        card.since_min = Some(m);
        card.world_icon = None;
        card.users = None;
        card.fresh = false;
    }
    let mut data = new_frame();
    clean::draw_with_offline(&mut Frame(&mut data), CleanLayout::Grid6Thumb, &out, &[], &off, 0);
    save_ppm("clean_offline", &data);
}

#[test]
fn http_date_becomes_jst_clock() {
    use crate::vrc::api::http_date_unix;
    let u = http_date_unix("Wed, 16 Dec 2026 07:15:18 GMT").unwrap();
    assert_eq!(u, 1_797_405_318);
    assert_eq!(Clock::from_unix_jst(u), Clock { month: 12, day: 16, weekday: 3, hour: 16, minute: 15 });
    // 日本時間で日付と月と年をまたぐ
    let u = http_date_unix("Thu, 31 Dec 2026 20:00:00 GMT").unwrap();
    assert_eq!(Clock::from_unix_jst(u), Clock { month: 1, day: 1, weekday: 5, hour: 5, minute: 0 });
    // うるう日
    let u = http_date_unix("Tue, 29 Feb 2028 23:59:59 GMT").unwrap();
    assert_eq!(Clock::from_unix_jst(u), Clock { month: 3, day: 1, weekday: 3, hour: 8, minute: 59 });
    assert_eq!(Clock::from_unix_jst(0), Clock { month: 1, day: 1, weekday: 4, hour: 9, minute: 0 });
    assert_eq!(crate::vrc::api::iso_unix("2026-12-16T07:15:18.123Z"), Some(1_797_405_318));
    assert_eq!(crate::vrc::api::iso_unix("2026-12-16T07:15:18Z"), Some(1_797_405_318));
    assert_eq!(crate::vrc::api::iso_unix("2026-12-16 07:15:18"), None);
    assert_eq!(crate::vrc::api::iso_unix(""), None);
    for bad in ["", "Wed, 16 Dec 2026", "Wed, 16 Foo 2026 07:15:18 GMT", "Wed, 16 Dec 2026 25:15:18 GMT", "Wed, 32 Dec 2026 07:15:18 GMT"] {
        assert_eq!(http_date_unix(bad), None, "{bad}");
    }
}

#[test]
fn noto_font_tables_are_read() {
    use crate::noto::{BIG, BODY, SMALL};
    assert_eq!((BODY.line(), BODY.baseline()), (14, 12));
    // 漢字・かな・ASCII・記号は本文の表にある
    for ch in ['漢', 'あ', 'ア', 'A', 'g', '…', '♡', '★', 'é'] {
        let g = BODY.glyph(ch).unwrap_or_else(|| panic!("{ch} がない"));
        assert!(g.width > 0 && g.height > 0 && g.advance > 0, "{ch}");
    }
    // 全角は 14 px 幅、上端は行の中に収まる
    let kan = BODY.glyph('漢').unwrap();
    assert_eq!(kan.advance, 14);
    assert!(kan.top >= 0 && i32::from(kan.top) + i32::from(kan.height) <= 15);
    // 収録外 (絵文字) は □ の幅で送る
    assert_eq!(BODY.advance('😀'), BODY.advance('□'));
    assert!(BODY.text_width("Kurogane") < 14 * 8);
    // 大きな表は漢字を持たない (本文を拡大する)、小さな表は数字を持つ
    assert!(BIG.glyph('漢').is_none() && BIG.glyph('K').is_some() && BIG.glyph('ぁ').is_some());
    assert!(SMALL.glyph('7').is_some() && SMALL.glyph('あ').is_none());
    // 描くとアルファが出る
    let mut n = 0;
    BODY.draw_text("漢", 0, 0, 100, |_, _, a| {
        assert!(a > 0);
        n += 1;
    });
    assert!(n > 20);
}

#[test]
fn qr_expires_even_during_rate_limit() {
    let code = DeviceCode { expires_in: 30, ..Default::default() };
    assert_eq!(code.remaining_secs(29), 1);
    assert_eq!(code.remaining_secs(30), 0);
    assert_eq!(code.remaining_secs(900), 0);
    assert_eq!(DeviceCode::default().remaining_secs(300), 0);
}

#[test]
fn expired_qr_is_replaced_by_a_message() {
    let mut data = new_frame();
    screen::draw_login(&mut Frame(&mut data), &sample_code(), 1, "承認を待ってる…");
    screen::draw_message(&mut Frame(&mut data), "VRChat フレンド", &["QR コードを取得中…"], screen::CYAN);
    let mut clean = new_frame();
    screen::draw_message(&mut Frame(&mut clean), "VRChat フレンド", &["QR コードを取得中…"], screen::CYAN);
    assert_eq!(data, clean);
    save_ppm("renew", &data);
}

#[test]
fn long_retry_hides_qr_and_countdown_ticks() {
    assert!(!qr_usable(294, 2838));
    assert!(!qr_usable(60, 60));
    assert!(qr_usable(61, 60));
    assert!(!qr_usable(0, 0));
    let mut data = new_frame();
    screen::draw_login(&mut Frame(&mut data), &sample_code(), 294, "承認を待ってる…");
    screen::draw_rate_limit(&mut Frame(&mut data), 2838);
    let mut expected = new_frame();
    screen::draw_message(&mut Frame(&mut expected), "VRChat の通信制限 (429)",
        &["あと 47:18 で再開します", "そのままお待ちください"], screen::YELLOW);
    assert_eq!(data, expected);
    save_ppm("wait_4718", &data);
    screen::draw_rate_limit(&mut Frame(&mut data), 2837);
    assert_ne!(data, expected);
    save_ppm("wait_4717", &data);
    screen::draw_rate_limit(&mut Frame(&mut data), 59);
    save_ppm("wait_0059", &data);
}

#[test]
fn status_polling_does_not_burst_on_qr_renewal() {
    let mut interval = 10;
    let mut counts = vec![];
    for _ in 0..12 {
        let mut elapsed = 0;
        let mut count = 0;
        while let Some(delay) = poll_delay(interval, 5, 300 - elapsed) {
            elapsed += delay;
            count += 1;
            interval = next_poll_secs(interval, 5);
        }
        counts.push(count);
    }
    assert_eq!(counts, [7, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5]);
    assert_eq!(poll_delay(60, 5, 44), Some(39));
    assert_eq!(poll_delay(60, 5, 9), None);
    assert_eq!(poll_delay(60, 90, 80), None);
    assert_eq!(next_poll_secs(60, 90), 90);
    assert_eq!(next_poll_secs(u32::MAX, 5), 60);
}

#[test]
fn rate_log_discards_untrusted_response() {
    assert_eq!(limit_kind(br#"{"message":"slow_down"}"#), "slow_down");
    assert_eq!(limit_kind(b"<html>private</html>"), "html-or-cloudflare");
    assert_eq!(limit_kind(b"Too many requests"), "rate-limit");
    assert_eq!(limit_kind(b"secret"), "unknown");
}

#[test]
fn certificate_messages_fit_display() {
    for (name, lines, color) in [
        ("tls_check", &["TLS certificate check"][..], screen::CYAN),
        ("tls_update", &["TLS certificate update"][..], screen::CYAN),
        ("tls_error", &["TLS check failed", "expired certificate", "Retry in 60s"][..], screen::RED),
    ] {
        let mut data = new_frame();
        screen::draw_message(&mut Frame(&mut data), "VRChat フレンド", lines, color);
        for i in 0..lines.len() {
            let start = (22 + 18 * i) * WIDTH as usize;
            let line = &data[start..start + 16 * WIDTH as usize];
            assert!(line.contains(&screen::WHITE));
            assert!(line.chunks_exact(WIDTH as usize).all(|row| row[396..].iter().all(|&p| p == screen::BLACK)));
        }
        save_ppm(name, &data);
    }
}

#[test]
fn streamed_tiles_show_both_images_and_reuse_the_same_buffers() {
    use crate::vrc::store::{ICON_HEADER_LEN, ICON_PIXELS, ICON_SLOT_LEN, IconSlot};
    let samples = next_samples();
    let mut cards = next_cards(&samples);
    let h = next_head();
    let layout = CleanLayout::Grid6Thumb;
    for card in &mut cards {
        card.icon = None;
        card.world_icon = None;
    }
    let mut actual = new_frame();
    clean::begin_grid(&mut Frame(&mut actual), layout, &h, &cards, 0, false);
    let mut record = [0; ICON_SLOT_LEN];
    let mut icon = [0; ICON_PIXELS];
    let mut world = [0; ICON_PIXELS];
    for (i, card) in cards.iter().take(6).enumerate() {
        for (buf, color) in [(&mut icon, 0xf800), (&mut world, 0x07e0)] {
            IconSlot::encode("sample", i as u32, &[color; ICON_PIXELS], &mut record);
            let slot = IconSlot::decode(&record).unwrap();
            assert!(slot.pixels_ok(&record[ICON_HEADER_LEN..], buf));
        }
        let mut tile = *card;
        tile.icon = Some(IconRef { size: 40, px: &icon });
        tile.world_icon = Some(IconRef { size: 40, px: &world });
        clean::draw_grid6_cell(&mut Frame(&mut actual), i, &tile, true, false);
    }
    let mut expected = new_frame();
    for c in &mut cards {
        c.icon = Some(IconRef { size: 40, px: &icon });
        c.world_icon = Some(IconRef { size: 40, px: &world });
    }
    clean::draw(&mut Frame(&mut expected), layout, &h, &cards, 0);
    assert_eq!(actual, expected);
    for i in 0..6 {
        let start = (17 + 40 * (i / 3)) * WIDTH as usize + 134 * (i % 3);
        assert_eq!(actual[start + 19 * WIDTH as usize + 17], 0xf800);
        assert_ne!(actual[start + 2 * WIDTH as usize + 29] & 0x07e0, 0);
    }
}

#[test]
fn animated_notice_reuses_pixels_without_sd_and_matches_uncropped_images() {
    let mut work = [0; 32768];
    let pixels = fake_world(40, 3);
    let mut full = [0; 1600];
    full.copy_from_slice(&pixels);
    let mut cached = [0; 1600];
    for tile in 0..=6 {
        for world in [false, true] {
            let idx = tile * 2 + usize::from(world);
            clean::popup_image(&mut work, tile, world, idx, &mut cached, |dst| {
                dst.copy_from_slice(&full);
                true
            }).unwrap();
        }
    }
    for tile in 0..=6 {
        for world in [false, true] {
            let idx = tile * 2 + usize::from(world);
            cached.fill(0);
            clean::popup_image(&mut work, tile, world, idx, &mut cached, |_| panic!("repeat SD read")).unwrap();
            if !world { assert_eq!(cached, full); }
            let render = |px: &[u16], ms| {
                let mut frame = new_frame();
                let card = Card { name: "TEST", world_icon: Some(IconRef { size: 40, px }), ..Default::default() };
                if tile == 6 {
                    clean::draw_login_popup(&mut Frame(&mut frame), &card, NoticeKind::Online, ms);
                } else {
                    clean::draw_grid6_cell(&mut Frame(&mut frame), tile, &card, true, !clean::popup_stationary(ms));
                }
                frame
            };
            for ms in [130, 400, 5800] {
                assert!(render(&cached, ms) == render(&full, ms));
            }
        }
    }
    assert!(clean::popup_stationary(380));
    assert!(clean::popup_stationary(5700));
    assert!(!clean::popup_stationary(5701));
}

#[test]
fn world_labels_leave_room_for_counts_and_timers() {
    let mut data = new_frame();
    let mut cards = [Card { name: "名前", in_game: true, ..Default::default() }; 6];
    for (i, title) in ["幻想的な夜の街並み", "日本語とEnglish", "The Black Cat", "プライベート", "星空の温泉", "雨の降る静かな部屋"].iter().enumerate() {
        cards[i].place = title;
        cards[i].since_min = Some([0, 1, 59, 60, 599, 600][i]);
        cards[i].users = (i != 3).then_some((12, 32));
    }
    clean::draw(&mut Frame(&mut data), CleanLayout::Grid6Thumb, &next_head(), &cards, 0);
    save_ppm("world_timer", &data);
    let mut plain = new_frame();
    for c in &mut cards { c.place = ""; }
    clean::draw(&mut Frame(&mut plain), CleanLayout::Grid6Thumb, &next_head(), &cards, 0);
    for i in 0..6 {
        let start = (17 + 40 * (i / 3)) * WIDTH as usize + 134 * (i % 3);
        let mut changed = false;
        for row in 0..39 {
            let x = start + row * WIDTH as usize;
            if i != 3 {
                assert_eq!(data[x + 98..x + 132], plain[x + 98..x + 132]);
            }
            changed |= data[x + 34..x + 98] != plain[x + 34..x + 98];
        }
        assert!(changed);
    }
}

#[test]
fn recent_and_solo_badges_are_independent() {
    let samples = next_samples();
    let mut cards = next_cards(&samples);
    let pictures = fake_world(40, 2);
    let cases = [
        (Some(0), Some((1, 32)), true, true),
        (Some(5), Some((2, 32)), true, false),
        (Some(6), Some((1, 0)), false, true),
        (Some(65), Some((1, 16)), false, true),
        (Some(3), None, true, false),
        (None, None, false, false),
    ];
    for (i, &(minutes, users, _, _)) in cases.iter().enumerate() {
        cards[i].since_min = minutes;
        cards[i].users = users;
        if i < 3 { cards[i].world_icon = Some(IconRef { size: 40, px: &pictures }); }
    }
    let mut data = new_frame();
    clean::draw(&mut Frame(&mut data), CleanLayout::Grid6Thumb, &next_head(), &cards[..6], 0);
    for (i, &(_, _, recent, solo)) in cases.iter().enumerate() {
        let x = (i % 3) * 134 + 129;
        let y = (i / 3) * 40 + 17;
        assert_eq!(data[(y + 4) * WIDTH as usize + x] == screen::rgb(63, 49, 12), recent);
        assert_eq!(data[(y + 22) * WIDTH as usize + x] == screen::rgb(18, 60, 46), solo);
    }
    save_ppm("recent_solo", &data);
    clean::draw_login_popup(&mut Frame(&mut data), &cards[0], NoticeKind::Online, 800);
    save_ppm("solo_popup", &data);
}

#[test]
fn heartbeat_changes_only_the_right_edge_and_preserves_the_grid() {
    let samples = next_samples();
    let cards = next_cards(&samples);
    for (link, label) in [(Link::Live, "live"), (Link::Syncing, "wait"), (Link::Offline, "off")] {
        let mut data = new_frame();
        let head = Head { link, ..next_head() };
        clean::draw(&mut Frame(&mut data), CleanLayout::Grid6Thumb, &head, &cards[..6], 0);
        let start = data.clone();
        for second in 1..=3 {
            clean::heartbeat(&mut Frame(&mut data), second);
            assert_eq!(data == start, second == 3);
            for (i, (&p, &q)) in data.iter().zip(&start).enumerate() {
                if p != q { assert!(i / (WIDTH as usize) < 16 && i % WIDTH as usize >= WIDTH as usize - 14); }
            }
            save_ppm(&format!("pulse_{label}_{second}"), &data);
        }
    }
}
