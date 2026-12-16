//! VRChat の試作 (`vrc_probe`): QR ログインと、お気に入りフレンドのオンライン一覧を 1 回だけ取る
//!
//! 別ファームの最初の一歩として、Pico 2 W 単体で VRChat の API に届くかを確かめる。手順:
//!
//! 1. SD の `WIFI.TXT` で Wi-Fi に接続 (wifi_status と同じ)
//! 2. `GET /config` (ログイン不要) で api.vrchat.cloud への TLS 1.3 + HTTP が通るかを見る
//! 3. `POST /auth/device/code` → LCD に QR (コード入りの URL) と 8 文字のコードを出す。
//!    スマホで読んで vrchat.com で承認すると、`POST /auth/device/status` (数秒ごと) の応答で
//!    この端末に `auth` クッキーが発行される。パスワードも 2FA もこの端末は扱わない
//! 4. `GET /favorites?type=friend` でお気に入りのフレンドを、`GET /auth/user/friends?offline=false` で
//!    オンラインのフレンドを読み、お気に入りの人だけを画面に出す
//! 5. `PUT /logout` でこのログインを無効にする (試作なのでクッキーは RAM にだけ置き、保存しない)
//!
//! OTA の経路は持たない (wifi_status と同じく USB で書き込む試験用。Release の manifest には載せない)。
//! 書き換えは picotool の USB reset interface か BOOTSEL で。設計は docs/vrc-probe.md。

#![no_std]
#![no_main]

use core::fmt::Write as _;
use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use cyw43::PowerManagementMode;
use embassy_executor::Spawner;
use embassy_rp::bind_interrupts;
use embassy_rp::clocks::RoscRng;
use embassy_rp::peripherals::*;
use embassy_rp::pio::{InterruptHandler, Pio};
use embassy_rp::usb::{Driver as UsbDriver, InterruptHandler as UsbInterruptHandler};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use embassy_usb::UsbDevice;
use embedded_io_async::Read;
use heapless::{String, Vec};
use pico2w_300yen_lcd::lcd::display::{Display, DisplayPins, FrameIrqHandler};
use pico2w_300yen_lcd::ota::app::{Net, NetBuffers, TcpState};
use pico2w_300yen_lcd::sdcard::init_sd;
use pico2w_300yen_lcd::usb_reset::build_usb_device;
use pico2w_300yen_lcd::vrc::api::{
    self, DeviceCode, DeviceStatus, ErrorReader, Favorites, FavoritesReader, FriendsReader, ONLINE_MAX, OnlineFriend, StatusReader,
};
use pico2w_300yen_lcd::vrc::json_scan::{Event, Scanner};
use pico2w_300yen_lcd::vrc::screen::{CYAN, Frame, RED, draw_login, draw_message, draw_result};
use pico2w_300yen_lcd::wifi::{self, Cyw43Pins, ascii_label, read_credentials};
use reqwless::headers::ContentType;
use reqwless::request::{Method, RequestBuilder};
use static_cell::StaticCell;
use {defmt_rtt as _, panic_probe as _};

pico2w_300yen_lcd::firmware_image_def!();

bind_interrupts!(struct Irqs {
    PIO0_IRQ_0 => InterruptHandler<PIO0>;
    PIO1_IRQ_0 => InterruptHandler<PIO1>;
    DMA_IRQ_1 => FrameIrqHandler;
    USBCTRL_IRQ => UsbInterruptHandler<USB>;
});

#[embassy_executor::task]
async fn usb_task(mut device: UsbDevice<'static, UsbDriver<'static, USB>>) -> ! {
    device.run().await
}

// ============================================================
// 動作パラメータ
// ============================================================

/// 1 回の要求 (DNS + TCP + TLS + 応答全部) の上限
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// 要求と要求の間を最低これだけあける (VRChat は連続した要求を嫌う。毎分 60 要求未満に収まる)
const CALL_GAP: Duration = Duration::from_millis(1500);
/// 失敗したときに最初からやり直すまで
const RETRY_AFTER: Duration = Duration::from_secs(60);
/// フレンド一覧の 1 ページの件数 (VRCX と同じ 50、仕様の上限は 100)
const FRIENDS_PAGE: u16 = 50;
/// お気に入りの 1 ページの件数 (仕様の上限)
const FAVORITES_PAGE: u16 = 100;
/// フレンド一覧を読むページ数の上限 (50 × 20 = 1000 人)
const FRIENDS_PAGES_MAX: u16 = 20;
const DHCP_TIMEOUT: Duration = Duration::from_secs(20);

/// reqwless → embedded-tls の `rsa` feature が alloc を要求する (wifi_ota と同じ 8 kB、heap.rs)
const HEAP_SIZE: usize = 8 * 1024;
static mut HEAP_MEM: [MaybeUninit<u8>; HEAP_SIZE] = [MaybeUninit::uninit(); HEAP_SIZE];

static NET_BUFFERS: StaticCell<NetBuffers> = StaticCell::new();
static TCP_STATE: StaticCell<TcpState> = StaticCell::new();
static FAVORITES: StaticCell<Favorites> = StaticCell::new();
static ONLINE: StaticCell<Vec<OnlineFriend, ONLINE_MAX>> = StaticCell::new();

// ============================================================
// 描画 (`vrc::screen`、ホストで見本を作れるように本体は純粋なモジュール)
// ============================================================

fn frame(display: &mut Display) -> Frame<'_> {
    Frame(&mut display.back().data[..])
}

// ============================================================
// HTTP (1 回ごとに接続を閉じる)
// ============================================================

#[derive(Clone, Copy, Debug, defmt::Format)]
enum CallError {
    Dns,
    Network,
    Tls,
    Http,
    Timeout,
}

impl CallError {
    fn label(self) -> &'static str {
        match self {
            CallError::Dns => "DNS の失敗",
            CallError::Network => "通信の失敗",
            CallError::Tls => "TLS の失敗 (TLS 1.3 非対応かも)",
            CallError::Http => "HTTP の応答が読めない",
            CallError::Timeout => "時間切れ",
        }
    }
}

fn map_error(error: reqwless::Error) -> CallError {
    defmt::warn!("http error: {:?}", defmt::Debug2Format(&error));
    match error {
        reqwless::Error::Dns => CallError::Dns,
        reqwless::Error::Network(_) | reqwless::Error::ConnectionAborted => CallError::Network,
        reqwless::Error::Tls(_) => CallError::Tls,
        _ => CallError::Http,
    }
}

struct Reply {
    status: u16,
    /// 応答の `Set-Cookie: auth=…` (承認されたときだけ)
    auth: Option<String<128>>,
    bytes: usize,
}

/// `BASE + path` に要求を送り、本文を `scanner` に流して `on` でイベントを受け取る。
/// `body` があれば JSON として送る (POST / PUT)。
async fn call<F: FnMut(&Event<'_>)>(
    net: &Net<'_>,
    bufs: &mut NetBuffers,
    method: Method,
    path: &str,
    body: Option<&[u8]>,
    cookie: Option<&str>,
    mut on: F,
) -> Result<Reply, CallError> {
    let NetBuffers { tls_rx, tls_tx, http_rx, chunk, url, .. } = bufs;
    url.clear();
    url.push_str(api::BASE).map_err(|_| CallError::Http)?;
    url.push_str(path).map_err(|_| CallError::Http)?;
    let all_headers = [
        ("User-Agent", api::USER_AGENT),
        ("Accept", "application/json"),
        ("Connection", "close"),
        ("Cookie", cookie.unwrap_or("")),
    ];
    let headers = if cookie.is_some() { &all_headers[..] } else { &all_headers[..3] };
    let tls = reqwless::client::TlsConfig::new(RoscRng.next_u64(), tls_rx, tls_tx, pico2w_300yen_lcd::vrc::tls_verify());
    let mut client = reqwless::client::HttpClient::new_with_tls(&net.tcp, &net.dns, tls);
    let mut scanner = Scanner::new();
    defmt::info!("{} {}", defmt::Debug2Format(&method), url.as_str());

    // 本文あり / なしで要求の型が変わるので、応答の処理は macro で共有する
    macro_rules! read_response {
        ($response:expr) => {{
            let response = $response;
            let status = response.status.0;
            let mut auth: Option<String<128>> = None;
            for (name, value) in response.headers() {
                if name.eq_ignore_ascii_case("set-cookie")
                    && let Ok(text) = core::str::from_utf8(value)
                    && let Some(token) = api::auth_cookie(text)
                {
                    let mut s = String::new();
                    if s.push_str(token).is_ok() {
                        auth = Some(s);
                    }
                }
            }
            let mut reader = response.body().reader();
            let mut bytes = 0usize;
            loop {
                let n = reader.read(chunk).await.map_err(map_error)?;
                if n == 0 {
                    break;
                }
                bytes += n;
                scanner.feed(&chunk[..n], |e| on(&e));
            }
            scanner.finish(|e| on(&e));
            defmt::info!("HTTP {} body {} B", status, bytes);
            Ok(Reply { status, auth, bytes })
        }};
    }

    match body {
        None => {
            let mut handle = client.request(method, url.as_str()).await.map_err(map_error)?.headers(headers);
            read_response!(handle.send(http_rx).await.map_err(map_error)?)
        }
        Some(body) => {
            let mut handle = client
                .request(method, url.as_str())
                .await
                .map_err(map_error)?
                .headers(headers)
                .content_type(ContentType::ApplicationJson)
                .body(body);
            read_response!(handle.send(http_rx).await.map_err(map_error)?)
        }
    }
}

#[allow(clippy::too_many_arguments)]
/// 時間切れ付きの [`call`]。前の要求から [`CALL_GAP`] + ゆらぎ (0〜1 s) をあけてから送る
async fn call_paced<F: FnMut(&Event<'_>)>(
    last: &mut Instant,
    net: &Net<'_>,
    bufs: &mut NetBuffers,
    method: Method,
    path: &str,
    body: Option<&[u8]>,
    cookie: Option<&str>,
    on: F,
) -> Result<Reply, CallError> {
    let jitter = Duration::from_millis(u64::from(RoscRng.next_u32() % 1000));
    Timer::at(*last + CALL_GAP + jitter).await;
    let result = with_timeout(CALL_TIMEOUT, call(net, bufs, method, path, body, cookie, on))
        .await
        .unwrap_or(Err(CallError::Timeout));
    *last = Instant::now();
    result
}

// ============================================================
// main
// ============================================================

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());
    // Safety: HEAP_MEM は他から参照されない。init は 1 回だけ。
    unsafe { pico2w_300yen_lcd::heap::init(&mut *addr_of_mut!(HEAP_MEM)) };

    // SD の DAT0: S11 までの基板は GP0、S12 以降 (`--features board-s12`) は GP19
    #[cfg(not(feature = "board-s12"))]
    let sd_miso = p.PIN_0;
    #[cfg(feature = "board-s12")]
    let sd_miso = p.PIN_19;
    let credentials = match init_sd(sd_miso, p.PIN_26, p.PIN_27, p.PIN_28) {
        Ok(volume_mgr) => read_credentials(&volume_mgr),
        Err(message) => Err(message),
    };

    let mut display = Display::new(DisplayPins {
        pio0: p.PIO0,
        pin2: p.PIN_2,
        pin3: p.PIN_3,
        pin4: p.PIN_4,
        pin5: p.PIN_5,
        pin6: p.PIN_6,
        #[cfg(not(feature = "board-s12"))]
        pin7: p.PIN_7,
        pin8: p.PIN_8,
        pin9: p.PIN_9,
        pin10: p.PIN_10,
        pin11: p.PIN_11,
        pin12: p.PIN_12,
        pin13: p.PIN_13,
        pin14: p.PIN_14,
        pin15: p.PIN_15,
        pin16: p.PIN_16,
        pin17: p.PIN_17,
        pin18: p.PIN_18,
        #[cfg(not(feature = "board-s12"))]
        pin19: p.PIN_19,
        pin20: p.PIN_20,
        pin21: p.PIN_21,
        pin22: p.PIN_22,
        dma_ch0: p.DMA_CH0,
        dma_ch1: p.DMA_CH1,
        dma_ch2: p.DMA_CH2,
        dma_ch3: p.DMA_CH3,
    });
    draw_message(&mut frame(&mut display), "VRChat 試作 (vrc_probe)", &["起動中…"], CYAN);
    display.start(Irqs);

    let usb = build_usb_device(UsbDriver::new(p.USB, Irqs), "VRChat probe");
    spawner.spawn(usb_task(usb)).unwrap();

    let creds = match credentials {
        Ok(c) => c,
        Err(message) => {
            draw_message(&mut frame(&mut display), "Wi-Fi の設定が読めない", &[message, "SD に WIFI.TXT (1 行目 SSID、2 行目パスワード)"], RED);
            display.present().await;
            loop {
                Timer::after_secs(3600).await;
            }
        }
    };

    let pio1 = Pio::new(p.PIO1, Irqs);
    let wifi::Network { stack, mut control, .. } = wifi::start(
        &spawner,
        pio1,
        Cyw43Pins { pwr: p.PIN_23, cs: p.PIN_25, dio: p.PIN_24, clk: p.PIN_29, dma: p.DMA_CH4 },
        PowerManagementMode::PowerSave,
        || {},
    )
    .await;

    // --- Wi-Fi (つながるまで、間隔を倍々に延ばして再試行) ---
    let mut retry = Duration::from_secs(5);
    loop {
        let mut line: String<64> = String::new();
        let _ = write!(line, "{} に接続中…", ascii_label::<32>(creds.ssid.as_bytes()));
        draw_message(&mut frame(&mut display), "VRChat 試作 (vrc_probe)", &[&line], CYAN);
        display.present().await;
        if control.join(creds.ssid.as_str(), creds.join_options()).await.is_ok()
            && with_timeout(DHCP_TIMEOUT, stack.wait_config_up()).await.is_ok()
        {
            break;
        }
        draw_message(&mut frame(&mut display), "Wi-Fi につながらない", &["しばらくしてやり直すね"], RED);
        display.present().await;
        Timer::after(retry).await;
        retry = (retry * 2).min(Duration::from_secs(60));
    }

    let bufs = NET_BUFFERS.init(NetBuffers::new());
    let tcp_state = TCP_STATE.init(TcpState::new());
    let net = Net::new(stack, tcp_state);
    let favorites = FAVORITES.init(Favorites::default());
    let online = ONLINE.init(Vec::new());
    let mut last = Instant::now() - CALL_GAP;

    loop {
        match run_once(&mut display, &net, bufs, &mut last, favorites, online).await {
            Ok(()) => loop {
                // 結果を出したまま。もう一度試すときはリセット (電源を入れ直す)
                Timer::after_secs(3600).await;
            },
            Err(message) => {
                let mut line: String<64> = String::new();
                let _ = write!(line, "{} 秒後にやり直すね", RETRY_AFTER.as_secs());
                draw_message(&mut frame(&mut display), "うまくいかなかった", &[message.as_str(), &line], RED);
                display.present().await;
                Timer::after(RETRY_AFTER).await;
            }
        }
    }
}

/// 1 回分: TLS の確認 → QR ログイン → お気に入り → オンライン一覧 → ログアウト → 表示
async fn run_once(
    display: &mut Display,
    net: &Net<'_>,
    bufs: &mut NetBuffers,
    last: &mut Instant,
    favorites: &mut Favorites,
    online: &mut Vec<OnlineFriend, ONLINE_MAX>,
) -> Result<(), String<96>> {
    fn fail(prefix: &str, detail: &str) -> String<96> {
        let mut s = String::new();
        let _ = write!(s, "{}: {}", prefix, detail);
        s
    }
    fn http_fail(prefix: &str, status: u16, err: &ErrorReader) -> String<96> {
        let mut s = String::new();
        let _ = write!(s, "{}: HTTP {} {}", prefix, status, err.message.as_str());
        s
    }

    // --- 1. TLS の確認 (ログイン不要) ---
    draw_message(&mut frame(display), "VRChat 試作 (vrc_probe)", &["api.vrchat.cloud に接続中 (TLS 1.3)…"], CYAN);
    display.present().await;
    let reply = call_paced(last, net, bufs, Method::GET, "/config", None, None, |_| {})
        .await
        .map_err(|e| fail("接続", e.label()))?;
    if reply.status != 200 {
        return Err(fail("接続", "/config が 200 以外"));
    }
    defmt::info!("config OK ({} B)", reply.bytes);

    // --- 2. QR ログイン (期限切れなら作り直す) ---
    let (token, me): (String<128>, api::Name) = 'login: loop {
        let mut code = DeviceCode::default();
        let mut err = ErrorReader::default();
        let reply = call_paced(last, net, bufs, Method::POST, "/auth/device/code", Some(b""), None, |e| {
            code.on_event(e);
            err.on_event(e);
        })
        .await
        .map_err(|e| fail("コード発行", e.label()))?;
        if reply.status != 200 || !code.is_valid() {
            return Err(http_fail("コード発行", reply.status, &err));
        }
        let Some(body) = api::status_body(&code.device_code) else {
            return Err(fail("コード発行", "変なコード"));
        };
        let started = Instant::now();
        let lifetime = code.lifetime_secs();
        let mut poll = code.poll_secs();
        let mut note: &str = "承認を待ってる…";
        loop {
            let elapsed = started.elapsed().as_secs() as u32;
            if elapsed >= lifetime {
                continue 'login; // 期限切れ: 新しいコード
            }
            draw_login(&mut frame(display), &code, lifetime - elapsed, note);
            display.present().await;
            // poll 秒 (+ call_paced のゆらぎ) 待つ間、残り時間を 1 秒ごとに更新
            for _ in 0..poll {
                Timer::after_secs(1).await;
                let elapsed = (started.elapsed().as_secs() as u32).min(lifetime);
                draw_login(&mut frame(display), &code, lifetime - elapsed, note);
                display.present().await;
            }
            let mut status = StatusReader::default();
            let reply = match call_paced(last, net, bufs, Method::POST, "/auth/device/status", Some(body.as_bytes()), None, |e| {
                status.on_event(e)
            })
            .await
            {
                Ok(r) => r,
                Err(e) => {
                    // 一時的な通信の失敗はそのまま待ち続ける
                    note = e.label();
                    continue;
                }
            };
            if reply.status == 429 {
                poll = (poll + 5).min(60);
                note = "問い合わせを少しゆっくりにするね";
                continue;
            }
            match status.status {
                DeviceStatus::Approved => match reply.auth {
                    Some(token) => break 'login (token, status.display_name.clone()),
                    None => return Err(fail("ログイン", "承認されたのにクッキーが来ない")),
                },
                DeviceStatus::Pending => note = "承認を待ってる…",
                DeviceStatus::SlowDown => {
                    poll = (poll + 5).min(60);
                    note = "問い合わせを少しゆっくりにするね";
                }
                DeviceStatus::Expired => continue 'login,
                DeviceStatus::Unknown => {
                    let mut s: String<96> = String::new();
                    let _ = write!(s, "ログイン: HTTP {} の応答が読めない", reply.status);
                    return Err(s);
                }
            }
        }
    };
    let Some(cookie) = api::cookie_header(&token) else {
        return Err(fail("ログイン", "クッキーが長すぎる"));
    };
    defmt::info!("logged in ({} chars)", token.len());

    let result = fetch_lists(display, net, bufs, last, &cookie, &me, favorites, online).await;

    // --- 5. ログアウト (成否によらず。試作なのでこのログインは残さない) ---
    let logged_out = matches!(
        call_paced(last, net, bufs, Method::PUT, "/logout", Some(b""), Some(&cookie), |_| {}).await,
        Ok(Reply { status: 200, .. })
    );
    defmt::info!("logout: {}", logged_out);
    result?;

    api::sort_online(online);
    draw_result(&mut frame(display), &me, favorites, online, logged_out);
    display.present().await;
    Ok(())
}

/// 3〜4: お気に入りとオンラインのフレンドを読む
#[allow(clippy::too_many_arguments)]
async fn fetch_lists(
    display: &mut Display,
    net: &Net<'_>,
    bufs: &mut NetBuffers,
    last: &mut Instant,
    cookie: &str,
    me: &str,
    favorites: &mut Favorites,
    online: &mut Vec<OnlineFriend, ONLINE_MAX>,
) -> Result<(), String<96>> {
    let mut path: String<96> = String::new();

    // --- 3. お気に入り (100 件ずつ) ---
    *favorites = Favorites::default();
    let mut offset: u16 = 0;
    loop {
        let mut line: String<64> = String::new();
        let _ = write!(line, "{} でログインできた", me);
        let mut line2: String<64> = String::new();
        let _ = write!(line2, "お気に入りを読んでる… {}人", favorites.ids.len());
        draw_message(&mut frame(display), "VRChat 試作 (vrc_probe)", &[&line, &line2], CYAN);
        display.present().await;

        path.clear();
        let _ = write!(path, "/favorites?type=friend&n={}&offset={}", FAVORITES_PAGE, offset);
        let mut reader = FavoritesReader::default();
        let mut err = ErrorReader::default();
        let reply = call_paced(last, net, bufs, Method::GET, &path, None, Some(cookie), |e| {
            reader.on_event(e, favorites);
            err.on_event(e);
        })
        .await
        .map_err(|e| {
            let mut s = String::new();
            let _ = write!(s, "お気に入り: {}", e.label());
            s
        })?;
        if reply.status != 200 {
            let mut s = String::new();
            let _ = write!(s, "お気に入り: HTTP {} {}", reply.status, err.message.as_str());
            return Err(s);
        }
        if reader.entries < FAVORITES_PAGE || usize::from(offset) + usize::from(FAVORITES_PAGE) >= api::FAVORITES_MAX {
            break;
        }
        offset += FAVORITES_PAGE;
    }
    defmt::info!("favorites: {} (groups {:?})", favorites.ids.len(), favorites.per_group);

    // --- 4. オンラインのフレンド (50 件ずつ、お気に入りだけ残す) ---
    online.clear();
    if favorites.ids.is_empty() {
        return Ok(());
    }
    for page in 0..FRIENDS_PAGES_MAX {
        let mut line: String<64> = String::new();
        let _ = write!(line, "お気に入り {}人", favorites.ids.len());
        let mut line2: String<64> = String::new();
        let _ = write!(line2, "オンラインを探してる… {}人見つけた", online.len());
        draw_message(&mut frame(display), "VRChat 試作 (vrc_probe)", &[&line, &line2], CYAN);
        display.present().await;

        path.clear();
        let _ = write!(path, "/auth/user/friends?offline=false&n={}&offset={}", FRIENDS_PAGE, page * FRIENDS_PAGE);
        let mut reader = FriendsReader::default();
        let mut err = ErrorReader::default();
        let reply = call_paced(last, net, bufs, Method::GET, &path, None, Some(cookie), |e| {
            reader.on_event(e, favorites, online);
            err.on_event(e);
        })
        .await
        .map_err(|e| {
            let mut s = String::new();
            let _ = write!(s, "フレンド: {}", e.label());
            s
        })?;
        if reply.status != 200 {
            let mut s = String::new();
            let _ = write!(s, "フレンド: HTTP {} {}", reply.status, err.message.as_str());
            return Err(s);
        }
        if reader.entries < FRIENDS_PAGE {
            break;
        }
    }
    defmt::info!("online favorites: {}", online.len());
    Ok(())
}
