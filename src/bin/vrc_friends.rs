//! VRChat のお気に入りフレンドのオンライン表示 (常時表示版、`vrc_friends`)
//!
//! `vrc_probe` (1 回だけ取る試作) を常時表示にしたもの:
//!
//! 1. SD の `WIFI.TXT` で Wi-Fi に接続 (wifi_status / vrc_probe と同じ)
//! 2. フラッシュ (data 区画が無ければ SD) にログインがあれば使う。無ければ QR ログイン
//!    (`POST /auth/device/code` → スマホで承認) をして保存する。`GET /auth/user` が 401 なら消して QR に戻る
//! 3. REST でお気に入り (`/favorites?type=friend`) とオンラインのフレンド (`/auth/user/friends`) を読む。
//!    30 分ごと (と、pipeline が 1 分以上切れたあと) に読み直す
//! 4. pipeline (`wss://pipeline.vrchat.cloud/?authToken=…`) で出入り・居場所・状態の変化をすぐ受ける
//! 5. アイコンは `/image/file_…/<版>/128` を取り、PNG を 40 px に縮めて data 区画または SD にキャッシュする。
//!    ワールド名は `/worlds/{id}` を少しずつ読む
//! 6. 画面は 3×2 の 6 人ずつ (8 秒ごとにページを送る)。各枠の背景はその人がいるワールドの絵を暗くしたもの。
//!    見出しに時計・前回ログイン・人数、各枠に名前・ワールド・移ってからの時間・インスタンスの人数。
//!    ログインした人は真ん中に大きな札を 6 秒出し (上から降りてくる)、しばらく名前を NEW の色にする
//! 7. インスタンスの人数は `/instances/{location}` を数分ごとに読む。自分の居場所は `GET /auth/user` と
//!    pipeline の `user-location` から
//!
//! S12 以降の基板 (`--features board-s12`) では GP7 のボタン: 短く押すと次のページ、3 秒押すとログアウト
//! (このログインを無効にしてフラッシュから消し、QR に戻る)。
//!
//! OTA の経路は持たない (vrc_probe と同じく USB で書き込む)。設計は docs/vrc-friends.md。

#![no_std]
#![no_main]

use core::cell::RefCell;
use core::fmt::Write as _;
use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;
use core::sync::atomic::{AtomicU32, Ordering};

use cyw43::PowerManagementMode;
use embassy_executor::Spawner;
use embassy_futures::select::{Either4, select4};
use embassy_net::Stack;
use embassy_net::dns::DnsSocket;
use embassy_net::tcp::client::{TcpClient, TcpClientState};
use embassy_rp::bind_interrupts;
use embassy_rp::clocks::RoscRng;
use embassy_rp::flash::Flash;
use embassy_rp::peripherals::*;
use embassy_rp::pio::{InterruptHandler, Pio};
use embassy_rp::usb::{Driver as UsbDriver, InterruptHandler as UsbInterruptHandler};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use embassy_usb::UsbDevice;
use embedded_io_async::{Read, Write};
use heapless::{String, Vec};
use pico2w_300yen_lcd::lcd::display::{Display, DisplayPins, FrameIrqHandler};
use pico2w_300yen_lcd::noinline::noinline;
use pico2w_300yen_lcd::ota::slot::OtaFlash;
use pico2w_300yen_lcd::sdcard::{self, SdVolumeManager, init_sd};
use pico2w_300yen_lcd::usb_reset::{PROGRESS, LogClass, build_logged_usb_device};

static LOGGER: embassy_usb_logger::UsbLogger<1024, embassy_usb_logger::DummyHandler> = embassy_usb_logger::UsbLogger::new();
#[cfg(feature = "vrc-uart")]
static UART: embassy_sync::blocking_mutex::ThreadModeMutex<RefCell<Option<embassy_rp::uart::UartTx<'static, embassy_rp::uart::Blocking>>>> =
    embassy_sync::blocking_mutex::ThreadModeMutex::new(RefCell::new(None));

// Only explicitly selected events. Never forward URLs, response bodies, cookies or third-party logs.
#[inline(never)]
fn telemetry(args: core::fmt::Arguments<'_>) {
    use log::Log;
    let mut line = String::<144>::new();
    let _ = write!(line, "[{}s] {}", Instant::now().as_secs(), args);
    LOGGER.log(&log::Record::builder().args(format_args!("{}", line)).build());
    #[cfg(feature = "vrc-uart")]
    if let Some(tx) = UART.borrow().borrow_mut().as_mut() {
        let _ = tx.blocking_write(line.as_bytes());
        let _ = tx.blocking_write(b"\r\n");
    }
}

macro_rules! trace {
    ($($args:tt)*) => { telemetry(format_args!($($args)*)) };
}
#[path = "vrc_friends/renew.rs"]
mod renew;
static REQUESTS: AtomicU32 = AtomicU32::new(0);


fn progress(stage: u8, detail: u16) {
    PROGRESS.store(u32::from(stage) | (u32::from(detail) << 8), Ordering::Relaxed);
}
use pico2w_300yen_lcd::vrc::api::{
    self, DeviceCode, DeviceStatus, ErrorReader, Favorites, FavoritesReader, FriendsReader, InstanceReader, Location,
    MyLocationReader, ONLINE_MAX, OnlineFriend, StatusReader, TopString, UserId, WorldId, WorldName,
};
use pico2w_300yen_lcd::vrc::clean::{self, CleanLayout};
use pico2w_300yen_lcd::vrc::design::{Card, IconRef, Link};
use pico2w_300yen_lcd::vrc::layouts::{Clock, Head, MePlace, NoticeKind};
use pico2w_300yen_lcd::vrc::flash_store::{self, DataArea, IconCache};
use pico2w_300yen_lcd::vrc::json_scan::{Event, Scanner};
use pico2w_300yen_lcd::vrc::pipeline::{self, EventKind, FriendEvent};
use pico2w_300yen_lcd::vrc::png::PngIcon;
use pico2w_300yen_lcd::vrc::screen::{CYAN, Frame, RED, YELLOW, draw_login, draw_message};
use pico2w_300yen_lcd::vrc::store::{ICON_SIZE, ICON_SLOT_LEN, TOKEN_RECORD_LEN, TokenRecord};
use pico2w_300yen_lcd::vrc::ws::{self, Decoder, HandshakeError};
use pico2w_300yen_lcd::wifi::{self, Cyw43Pins, ascii_label, read_credentials};
use reqwless::client::{HttpClient, TlsConfig, TlsVerify};
use reqwless::headers::ContentType;
use reqwless::request::{Method, RequestBuilder};
use static_cell::StaticCell;
use pico2w_300yen_lcd::boot_trace::{self, Stage, Trace};
use pico2w_300yen_lcd::image_def::{IMAGE_DEF_MAJOR, IMAGE_DEF_MINOR};
use pico2w_300yen_lcd::supervisor;
use defmt_rtt as _;

pico2w_300yen_lcd::firmware_image_def!();

bind_interrupts!(struct Irqs {
    PIO0_IRQ_0 => InterruptHandler<PIO0>;
    PIO1_IRQ_0 => InterruptHandler<PIO1>;
    DMA_IRQ_1 => FrameIrqHandler;
    USBCTRL_IRQ => UsbInterruptHandler<USB>;
});

// ============================================================
// 止まったとき: 記録してリセット (ticker と同じ。次の起動が画面に理由を出す)
// ============================================================

/// panic: 行番号と `&Location` のアドレスを WATCHDOG の SCRATCH に残してリセット
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    cortex_m::interrupt::disable();
    let (line, location) = info
        .location()
        .map_or((0, 0), |l| (l.line(), l as *const core::panic::Location<'_> as u32));
    boot_trace::fault_with(Stage::Panic, line, location);
    defmt::error!("{}", defmt::Display2Format(info));
    supervisor::reset_now()
}

/// HardFault: PC / LR と、スタック溢れ (MSPLIM を越えた) かどうかを残してリセット
#[cortex_m_rt::exception]
unsafe fn HardFault(frame: &cortex_m_rt::ExceptionFrame) -> ! {
    // Safety: SCB の CFSR (0xE000_ED28) を読むだけ
    let cfsr = unsafe { core::ptr::read_volatile(0xE000_ED28 as *const u32) };
    let stage = if cfsr & (1 << 20) != 0 { Stage::StackOverflow } else { Stage::HardFault };
    boot_trace::fault_with(stage, frame.pc(), frame.lr());
    supervisor::reset_now()
}

/// 登録していない割り込み
#[cortex_m_rt::exception]
unsafe fn DefaultHandler(irqn: i16) -> ! {
    boot_trace::fault_with(Stage::UnhandledIrq, irqn as i32 as u32, 0);
    supervisor::reset_now()
}

unsafe extern "C" {
    static __srodata: u8;
    static __erodata: u8;
}

/// 前回この版が異常終了していれば、その説明 (1 行)
fn last_crash(trace: &Trace) -> Option<String<96>> {
    if !trace.stage.is_some_and(Stage::is_fault) || u16::from(trace.major) != IMAGE_DEF_MAJOR || trace.minor != IMAGE_DEF_MINOR {
        return None;
    }
    let mut line: String<96> = String::new();
    match trace.stage {
        Some(Stage::Panic) => {
            let _ = write!(line, "panic {}:{}", panic_file(trace).unwrap_or("?"), trace.info);
        }
        _ => {
            let _ = write!(line, "{} pc={:08x} lr={:08x}", trace.stage_label(), trace.info, trace.extra);
        }
    }
    Some(line)
}

/// panic の記録 (SCRATCH0 = `&Location` のアドレス) からファイル名を取り出す (ticker と同じ確かめ方)
fn panic_file(trace: &Trace) -> Option<&'static str> {
    let lo = &raw const __srodata as usize;
    let hi = &raw const __erodata as usize;
    let p = trace.extra as usize;
    let size = core::mem::size_of::<core::panic::Location<'static>>();
    if p < lo || p + size > hi || !p.is_multiple_of(core::mem::align_of::<core::panic::Location<'static>>()) {
        return None;
    }
    // Safety: 同じイメージの .rodata 内の、panic ハンドラが記録した `Location` のアドレス (上で範囲と整列を確認)
    let location = unsafe { &*(p as *const core::panic::Location<'static>) };
    if location.line() != trace.info {
        return None;
    }
    let file = location.file();
    let fp = file.as_ptr() as usize;
    (fp >= lo && fp + file.len() <= hi && file.len() <= 256).then_some(file)
}

#[embassy_executor::task]
async fn usb_task(mut device: UsbDevice<'static, UsbDriver<'static, USB>>, class: LogClass) -> ! {
    embassy_futures::join::join(device.run(), LOGGER.create_future_from_class(class)).await;
    core::future::pending().await
}

// ============================================================
// 動作パラメータ
// ============================================================

const TITLE: &str = "VRChat フレンド";
/// 1 回の要求 (DNS + TCP + TLS + 応答全部) の上限
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// 要求と要求の間を最低これだけあける (毎分 60 要求未満に収まる)
const CALL_GAP: Duration = Duration::from_millis(1500);
/// 一覧を読み直す間隔 (お気に入りの増減は pipeline に流れてこない)
const RESYNC_EVERY: Duration = Duration::from_secs(30 * 60);
/// 読み直しに失敗したら
const RESYNC_RETRY: Duration = Duration::from_secs(60);
/// 429 (要求が多すぎる) のとき休む時間
const RATE_LIMIT_PAUSE: Duration = Duration::from_secs(120);
/// pipeline がこれより長く切れていたら、つなぎ直した後に一覧を読み直す
const RESYNC_AFTER_GAP: Duration = Duration::from_secs(60);
/// pipeline が何も送ってこなければ ping を送る。ping の後も黙っていればつなぎ直す
const PIPELINE_IDLE: Duration = Duration::from_secs(60);
const PIPELINE_BACKOFF_MIN: Duration = Duration::from_secs(5);
const PIPELINE_BACKOFF_MAX: Duration = Duration::from_secs(120);
/// ページを送る間隔
const PAGE_EVERY: Duration = Duration::from_secs(8);
/// ボタンの長押し (ログアウト)
#[cfg(feature = "board-s12")]
const LONG_PRESS: Duration = Duration::from_secs(3);
const FRIENDS_PAGE: u16 = 50;
const FAVORITES_PAGE: u16 = 100;
const FRIENDS_PAGES_MAX: u16 = 20;
const DHCP_TIMEOUT: Duration = Duration::from_secs(20);
/// ワールド名のキャッシュ
const WORLDS_MAX: usize = 22;
/// 人数を覚えるインスタンスの数
const INSTANCES_MAX: usize = 12;
/// インスタンスの人数を読み直す間隔
const INSTANCE_EVERY: Duration = Duration::from_secs(3 * 60);
/// ログインの札を動かす間の描き直しの間隔 (約 30 fps)
const ANIM_FRAME: Duration = Duration::from_millis(33);
/// ログインしてからこれだけの間、名前を NEW の色にする (秒)
const FRESH_SECS: u32 = 10 * 60;
/// 画面の時間 (分) を進めるため、変化がなくてもこの間隔で描き直す
const REDRAW_EVERY: Duration = Duration::from_secs(30);
/// 画面の形 (3×2、背景にワールドの絵)
const LAYOUT: CleanLayout = CleanLayout::Grid6Thumb;

// TLS は P-256/P-384 の固定バッファを使い、RSA 検証を呼ばない。
const HEAP_SIZE: usize = 1024;
static mut HEAP_MEM: [MaybeUninit<u8>; HEAP_SIZE] = [MaybeUninit::uninit(); HEAP_SIZE];

// ============================================================
// ネットワーク (TCP 2 本: pipeline と REST を同時に)
// ============================================================

const TLS_RX: usize = 16384 + 256;
const TLS_TX: usize = 2048;
const TCP_RX: usize = 4096;
const TCP_TX: usize = 2048;
const SOCKET_TIMEOUT: Duration = Duration::from_secs(20);
const URL_MAX: usize = 2048;
/// pipeline のメッセージの入れ物 (friend-online の user は 2〜4 kB)
const WS_MESSAGE_MAX: usize = 10 * 1024;

type TcpState = TcpClientState<2, TCP_TX, TCP_RX>;
type Tcp<'a> = TcpClient<'a, 2, TCP_TX, TCP_RX>;

/// IPv4 だけを引く DNS (ota::app::HttpDns と同じ理由。AAAA を優先して失敗するのを避ける)
struct Dns4<'a>(DnsSocket<'a>);

impl embedded_nal_async::Dns for Dns4<'_> {
    type Error = embassy_net::dns::Error;

    async fn get_host_by_name(&self, host: &str, addr_type: embedded_nal_async::AddrType) -> Result<core::net::IpAddr, Self::Error> {
        use embedded_nal_async::AddrType;
        let addr_type = match addr_type {
            AddrType::Either => AddrType::IPv4,
            other => other,
        };
        self.0.get_host_by_name(host, addr_type).await
    }

    async fn get_host_by_address(&self, _addr: core::net::IpAddr, _result: &mut [u8]) -> Result<usize, Self::Error> {
        Err(embassy_net::dns::Error::Failed)
    }
}

struct Net<'a> {
    pins: Option<vrc_trust::Cache>,
    tcp: Tcp<'a>,
    dns: Dns4<'a>,
}

impl<'a> Net<'a> {
    fn new(stack: Stack<'a>, state: &'a TcpState) -> Self {
        let mut tcp: Tcp<'a> = TcpClient::new(stack, state);
        tcp.set_timeout(Some(SOCKET_TIMEOUT));
        Self { pins: None, tcp, dns: Dns4(DnsSocket::new(stack)) }
    }

    fn verify(&self, index: usize) -> TlsVerify<'_> {
        TlsVerify::Certificate { ca: &self.pins.as_ref().unwrap().0[index].key, cert: None, key: None }
    }

    fn client<'c>(&'c self, rx: &'c mut [u8], tx: &'c mut [u8], verify: TlsVerify<'c>) -> HttpClient<'c, Tcp<'a>, Dns4<'a>> {
        let tls = TlsConfig::new(RoscRng.next_u64(), rx, tx, verify);
        HttpClient::new_with_tls(&self.tcp, &self.dns, tls)
    }
}

/// REST 用
struct RestBufs {
    tls_rx: [u8; TLS_RX],
    tls_tx: [u8; TLS_TX],
    // HTTP 応答を読み終えたら画像の書き込み作業にも使う。
    http_rx: [u8; 8192],
    chunk: [u8; 2048],
    url: String<URL_MAX>,
    location: String<URL_MAX>,
}

/// pipeline 用
struct WsBufs {
    tls_rx: [u8; TLS_RX],
    tls_tx: [u8; TLS_TX],
    chunk: [u8; 2048],
    head: [u8; 1024],
    out: [u8; 160],
    request: String<512>,
    decoder: Decoder<WS_MESSAGE_MAX>,
}

// ============================================================
// 共有の状態 (1 つのタスクの中の select で、await をまたいで借りない)
// ============================================================

/// 覚えているワールド
struct World {
    id: WorldId,
    name: WorldName,
    /// サムネイルの URL (無ければ空。`…/image/file_<uuid>/<版>/256` で 90 文字ほど。収まらなければ持たない)
    thumb: ThumbUrl,
    /// `/worlds/{id}` を読んだ (pipeline で名前だけ分かったときは false)
    checked: bool,
}

type ThumbUrl = String<104>;

/// 人数を覚えているインスタンス
struct Instance {
    key: u32,
    location: Location,
    users: Option<(u16, u16)>,
    /// 最後に読んだ時刻 (None はまだ)
    checked: Option<Instant>,
}

/// 最近オフラインになったお気に入りの人 (誰もオンラインでないときに灰色で並べる)
/// (RAM を食わないよう、ID とアイコンの鍵は hash で持つ)
struct OfflineFriend {
    /// [`api::user_key`] (お気に入りの表と同じ)
    id: u64,
    /// 名前 (画面のマスに入る分だけ。32 バイトを超える分は落とす)
    name: String<32>,
    /// アイコンのキャッシュの鍵の hash (`fnv1a(IconRequest::key)`。無ければ 0)
    icon: u32,
    /// オフラインになった時刻 ([`now_s`])
    at: u32,
}

/// 覚えておくオフラインの人の数 (1 画面ぶん)
const OFFLINE_KEEP: usize = 6;

/// オンラインの一覧から外れた人を「最近オフライン」の先頭に入れる (溢れたら古い人を捨てる)。
/// 一覧の読み直しや pipeline の処理のスタックを増やさないよう、別の関数にしておく
#[inline(never)]
fn went_offline(offline: &mut Vec<OfflineFriend, OFFLINE_KEEP>, f: &OnlineFriend, now: u32) {
    let id = api::user_key(&f.id);
    offline.retain(|o| o.id != id);
    if offline.is_full() {
        offline.pop();
    }
    let icon = api::icon_request(&f.icon).map_or(0, |r| api::fnv1a(r.key.as_bytes()));
    let mut entry = OfflineFriend { id, name: String::new(), icon, at: now };
    for ch in f.name.chars() {
        if entry.name.push(ch).is_err() {
            break;
        }
    }
    let _ = offline.insert(0, entry);
}

struct Shared {
    me: api::Name,
    /// 最近オフラインになったお気に入りの人 (新しい順)。起動してから見た人だけ
    offline: Vec<OfflineFriend, OFFLINE_KEEP>,
    favorites: Favorites,
    friends: Vec<OnlineFriend, ONLINE_MAX>,
    worlds: Vec<World, WORLDS_MAX>,
    instances: Vec<Instance, INSTANCES_MAX>,
    /// 自分の居場所 (`location` の文字列。分からなければ空)
    my_location: Location,
    /// 自分が今の居場所に移った時刻 ([`now_s`]。0 = 見ていない)
    my_moved_at: u32,
    /// 見出しに出す知らせ (先頭から順に)
    notices: Vec<UserId, 4>,
    /// 表示中の人と画像スロット。表示中は画像の入れ替えを止める。
    popup: Option<(UserId, usize)>,
    /// 名前を取れなかった / 覚えきれなかったワールド (次の読み直しまで取りに行かない)
    worlds_failed: Vec<u32, { ONLINE_MAX + 1 }>,
    link: Link,
    /// 自分が前回 VRChat にログインした UNIX 時刻 (`last_login`。0 = 分からない)
    my_last_login: u32,
    /// 最初の一覧を読み終えた
    loaded: bool,
    /// 一覧を読み直している (画面はそのまま)
    syncing: bool,
    need_resync: bool,
    dirty: bool,
    next_page: bool,
}

impl Shared {
    const fn new() -> Self {
        Self {
            me: String::new(),
            offline: Vec::new(),
            favorites: Favorites { ids: Vec::new(), per_group: [0; api::FAVORITE_GROUPS], dropped: 0 },
            friends: Vec::new(),
            worlds: Vec::new(),
            instances: Vec::new(),
            my_location: String::new(),
            my_moved_at: 0,
            notices: Vec::new(),
            popup: None,
            worlds_failed: Vec::new(),
            link: Link::Syncing,
            my_last_login: 0,
            loaded: false,
            syncing: false,
            need_resync: false,
            dirty: true,
            next_page: false,
        }
    }

    fn reset(&mut self, me: &str) {
        self.me.clear();
        let _ = self.me.push_str(me);
        self.friends.clear();
        self.offline.clear();
        self.favorites = Favorites::default();
        self.instances.clear();
        self.worlds_failed.clear();
        self.next_page = false;
        self.notices.clear();
        self.popup = None;
        self.link = Link::Syncing;
        self.loaded = false;
        self.syncing = false;
        self.need_resync = false;
        self.dirty = true;
    }

    fn world(&self, id: &str) -> Option<&World> {
        self.worlds.iter().find(|w| w.id.as_str() == id)
    }

    fn world_name(&self, id: &str) -> Option<&str> {
        self.world(id).map(|w| w.name.as_str())
    }

    /// 自分のいるワールド (分からなければ空)
    fn my_world(&self) -> &str {
        api::parse_location(&self.my_location).1.unwrap_or("")
    }

    /// 自分のインスタンスの鍵 (0 = 分からない / プライベート)
    fn my_instance(&self) -> u32 {
        api::instance_key(&self.my_location)
    }

    fn users_of(&self, key: u32) -> Option<(u16, u16)> {
        if key == 0 {
            return None;
        }
        self.instances.iter().find(|i| i.key == key).and_then(|i| i.users)
    }

    /// ワールドの名前とサムネイルを覚える (`checked` は `/worlds/{id}` を読んだとき)。
    /// 埋まっていれば誰もいないワールドを忘れる。全部に誰かいて覚えられなければ false
    /// (取り直しを繰り返さないよう、呼んだ側で控える)
    fn add_world(&mut self, id: &str, name: &str, thumb: &str, checked: bool) -> bool {
        if id.is_empty() {
            return true;
        }
        if let Some(i) = self.worlds.iter().position(|w| w.id.as_str() == id) {
            let w = &mut self.worlds[i];
            if !thumb.is_empty() && w.thumb.is_empty() {
                let _ = w.thumb.push_str(thumb);
            }
            w.checked |= checked;
            return true;
        }
        if self.worlds.is_full() {
            let friends = &self.friends;
            let mine = api::parse_location(&self.my_location).1.unwrap_or("");
            match self.worlds.iter().position(|w| w.id.as_str() != mine && !friends.iter().any(|f| f.world == w.id)) {
                Some(i) => {
                    self.worlds.remove(i);
                }
                None => return false,
            }
        }
        let mut w = World { id: WorldId::new(), name: WorldName::new(), thumb: ThumbUrl::new(), checked };
        let _ = w.id.push_str(id);
        copy_trim(&mut w.name, name);
        // 長すぎる URL は切ると壊れるので持たない (背景は無地になる)
        let _ = w.thumb.push_str(thumb);
        let _ = self.worlds.push(w);
        true
    }

    /// オンラインになった人を「最近オフライン」から外す
    fn back_online(&mut self, id: &UserId) {
        let id = api::user_key(id);
        self.offline.retain(|o| o.id != id);
    }

    /// ログインなどを見出しに出す (溜まっていれば古いものを捨てる)
    fn push_notice(&mut self, id: &UserId) {
        self.notices.retain(|u| u != id);
        if self.notices.is_full() {
            self.notices.remove(0);
        }
        let _ = self.notices.push(id.clone());
    }

    /// インスタンスの表から、だれもいなくなったものを外す
    fn prune_instances(&mut self) {
        let mine = api::instance_key(&self.my_location);
        let friends = &self.friends;
        self.instances.retain(|i| i.key == mine || friends.iter().any(|f| f.instance == i.key));
    }

    /// 居場所の文字列をインスタンスの表に入れる (人数を読みに行く先)。埋まっていれば入れない
    fn note_instance(&mut self, location: &str) {
        let Some(loc) = api::instance_location(location) else { return };
        let key = api::instance_key(loc);
        if self.instances.iter().any(|i| i.key == key) {
            return;
        }
        if self.instances.is_full() {
            self.prune_instances();
        }
        let mut l = Location::new();
        if l.push_str(loc).is_ok() {
            let _ = self.instances.push(Instance { key, location: l, users: None, checked: None });
        }
    }
}

/// 起動からの秒 + 1 (0 は「見ていない」に使う)
fn now_s() -> u32 {
    Instant::now().as_secs() as u32 + 1
}

fn copy_trim<const N: usize>(dst: &mut String<N>, src: &str) {
    dst.clear();
    let mut end = src.len().min(N);
    while !src.is_char_boundary(end) {
        end -= 1;
    }
    let _ = dst.push_str(&src[..end]);
}

static SHARED: StaticCell<RefCell<Shared>> = StaticCell::new();
static ICONS: StaticCell<RefCell<IconCache>> = StaticCell::new();
static REST_BUFS: StaticCell<RestBufs> = StaticCell::new();
static WS_BUFS: StaticCell<WsBufs> = StaticCell::new();
static TCP_STATE: StaticCell<TcpState> = StaticCell::new();
static PNG: StaticCell<PngIcon> = StaticCell::new();

fn frame(display: &mut Display) -> Frame<'_> {
    Frame(&mut display.back().data[..])
}

// ============================================================
// HTTP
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
            CallError::Tls => "TLS の失敗",
            CallError::Http => "HTTP の応答が読めない",
            CallError::Timeout => "時間切れ",
        }
    }
}

fn pinned_error(error: reqwless::Error) -> CallError {
    use embedded_tls::TlsError;
    if matches!(error, reqwless::Error::Tls(TlsError::InvalidSignature | TlsError::InvalidSignatureScheme | TlsError::InvalidCertificate)) {
        trace!("TLS key mismatch, restarting for CA validation");
        renew::reboot(true);
    }
    map_error(error)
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
    auth: Option<String<128>>,
}

/// `bufs.url` に要求を送り、本文を `on_body` に流す。`Location` は `bufs.location` に写す
async fn call(
    net: &Net<'_>,
    bufs: &mut RestBufs,
    method: Method,
    body: Option<&[u8]>,
    cookie: Option<&str>,
    mut on_body: impl FnMut(&[u8]),
) -> Result<Reply, CallError> {
    let RestBufs { tls_rx, tls_tx, http_rx, chunk, url, location, .. } = bufs;
    location.clear();
    let mut cookie_value: String<136> = String::new();
    if let Some(c) = cookie {
        let _ = cookie_value.push_str(c);
    }
    let all_headers = [
        ("User-Agent", api::USER_AGENT),
        ("Accept", "*/*"),
        ("Connection", "close"),
        ("Cookie", cookie_value.as_str()),
    ];
    let headers = if cookie.is_some() { &all_headers[..] } else { &all_headers[..3] };
    // Only anonymous image requests can leave the pinned API endpoint.
    let pinned = url.starts_with("https://api.vrchat.cloud/");
    let on_connect = |e| if pinned { pinned_error(e) } else { map_error(e) };
    let verify = if pinned {
        net.verify(0)
    } else if cookie.is_none() && body.is_none() && url.starts_with("https://") {
        TlsVerify::None
    } else {
        return Err(CallError::Tls);
    };
    let mut client = net.client(tls_rx, tls_tx, verify);
    let id = REQUESTS.fetch_add(1, Ordering::Relaxed) + 1;
    let endpoint = match url.strip_prefix(api::BASE) {
        Some("/auth/device/code") => "device/code",
        Some("/auth/device/status") => "device/status",
        Some("/auth/user") => "auth/user",
        Some("/auth") => "auth",
        Some("/logout") => "logout",
        Some(p) if p.starts_with("/favorites?") => "favorites",
        Some(p) if p.starts_with("/auth/user/friends?") => "friends",
        Some(p) if p.starts_with("/instances/") => "instance",
        Some(p) if p.starts_with("/worlds/") => "world",
        _ => "image",
    };
    trace!("#{} start {}", id, endpoint);

    macro_rules! read_response {
        ($response:expr) => {{
            let response = $response;
            let status = response.status.0;
            let mut auth: Option<String<128>> = None;
            let mut retry_after = 0u32;
            for (name, value) in response.headers() {
                let Ok(text) = core::str::from_utf8(value) else { continue };
                // Numeric rate-limit hints only. Do not dump arbitrary response headers.
                if ["x-ratelimit-limit", "x-ratelimit-remaining", "x-ratelimit-reset",
                    "ratelimit-limit", "ratelimit-remaining", "ratelimit-reset"].iter().any(|h| name.eq_ignore_ascii_case(h))
                    && let Ok(n) = text.trim().parse::<u64>()
                {
                    trace!("#{} {}={}", id, name, n);
                }
                if pinned && name.eq_ignore_ascii_case("date") {
                    if let Some(unix) = api::http_date_unix(text) {
                        set_clock(unix);
                    }
                } else if name.eq_ignore_ascii_case("retry-after") {
                    retry_after = text.trim().parse::<u32>().unwrap_or(0);
                } else if name.eq_ignore_ascii_case("set-cookie")
                    && let Some(token) = api::auth_cookie(text)
                {
                    let mut s = String::new();
                    if s.push_str(token).is_ok() {
                        auth = Some(s);
                    }
                } else if name.eq_ignore_ascii_case("location") && text.starts_with("https://") {
                    location.clear();
                    let _ = location.push_str(text);
                }
            }
            trace!("#{} HTTP {} retry_after={}s", id, status, retry_after);
            // A truncated body must not cancel the server's rate limit.
            if status == 429 {
                on_rate_limited(retry_after);
                // Classify only. The response can contain sensitive server-provided text.
                let mut reader = response.body().reader();
                if let Ok(n) = reader.read(chunk).await {
                    trace!("#{} 429 response={}", id, api::limit_kind(&chunk[..n]));
                }
                return Ok(Reply { status, auth: None });
            }
            let mut reader = response.body().reader();
            loop {
                let n = reader.read(chunk).await.map_err(map_error)?;
                if n == 0 {
                    break;
                }
                on_body(&chunk[..n]);
            }
            defmt::info!("HTTP {}", status);
            if status == 200 && blocked_secs() == 0 {
                on_not_rate_limited();
            }
            Ok(Reply { status, auth })
        }};
    }

    match body {
        None => {
            let mut handle = client.request(method, url.as_str()).await.map_err(on_connect)?.headers(headers);
            trace!("#{} send {}", id, endpoint);
            read_response!(handle.send(http_rx).await.map_err(map_error)?)
        }
        Some(body) => {
            let mut handle = client
                .request(method, url.as_str())
                .await
                .map_err(on_connect)?
                .headers(headers)
                .content_type(ContentType::ApplicationJson)
                .body(body);
            trace!("#{} send {}", id, endpoint);
            read_response!(handle.send(http_rx).await.map_err(map_error)?)
        }
    }
}

// ------------------------------------------------------------
// 429 (要求が多すぎる) のときは、全部の要求を止めて待つ
// ------------------------------------------------------------

/// この時刻 (起動からの秒) までは VRChat に何も送らない
static BLOCKED_UNTIL_S: AtomicU32 = AtomicU32::new(0);
/// 画面の時計: UNIX 時刻 − 起動からの秒数。0 はまだ分からない。
/// VRChat の応答の `Date` で毎回合わせ直す (ずれは数秒以内)
static UNIX_MINUS_UPTIME: AtomicU32 = AtomicU32::new(0);

fn set_clock(unix: u64) {
    let up = Instant::now().as_secs();
    if let Ok(v) = u32::try_from(unix.saturating_sub(up)) {
        UNIX_MINUS_UPTIME.store(v, Ordering::Relaxed);
    }
}

/// `GET /auth/user` で自分の前回ログインと居場所を読み直す。
/// 読み手を一覧の読み直しの future に置かないよう、別の future にしておく
async fn read_me(net: &Net<'_>, bufs: &mut RestBufs, last: &mut Instant, cookie: &str, shared: &RefCell<Shared>) -> Result<Reply, CallError> {
    let mut last_login = TopString::<32>::new("last_login");
    let mut my_location = MyLocationReader::default();
    let reply = call_api(last, net, bufs, Method::GET, "/auth/user", None, Some(cookie), |e| {
        last_login.on_event(e);
        my_location.on_event(e);
    })
    .await;
    if matches!(reply, Ok(Reply { status: 200, .. })) {
        apply_me(&mut shared.borrow_mut(), last_login.value.as_deref(), &my_location);
    }
    reply
}

/// 読み直しで読んだ自分の前回ログインと居場所を入れる。居場所が変わっていたら、移った時刻は分からないので 0 にする。
/// (一覧の読み直しのスタックを増やさないよう、別の関数にしておく)
#[inline(never)]
fn apply_me(s: &mut Shared, last_login: Option<&str>, reader: &MyLocationReader) {
    let t = login_unix(last_login);
    if t != 0 {
        s.my_last_login = t;
    }
    let location = reader.result();
    if s.my_location != location {
        defmt::info!("resync: my location changed while away");
        s.my_location = location;
        s.my_moved_at = 0;
        let mine = s.my_location.clone();
        s.note_instance(&mine);
        s.dirty = true;
    }
}

/// `last_login` を UNIX 時刻に (読めなければ 0)
fn login_unix(v: Option<&str>) -> u32 {
    v.and_then(api::iso_unix).and_then(|t| u32::try_from(t).ok()).unwrap_or(0)
}

/// 今の UNIX 時刻。まだ分からなければ None
fn unix_now() -> Option<u32> {
    let base = UNIX_MINUS_UPTIME.load(Ordering::Relaxed);
    (base != 0).then(|| base.saturating_add(Instant::now().as_secs() as u32))
}

/// 今の日本時間。まだ分からなければ None
fn clock_now() -> Option<Clock> {
    let base = UNIX_MINUS_UPTIME.load(Ordering::Relaxed);
    (base != 0).then(|| Clock::from_unix_jst(u64::from(base) + Instant::now().as_secs()))
}

/// 続けて 429 を受けた回数 (待ち時間を倍々に伸ばす)
static RATE_LIMIT_STREAK: AtomicU32 = AtomicU32::new(0);

/// 429 を受けた: Retry-After があればそれ、無ければ 1, 2, 4, 8, 15 分 (最大) 止める。
/// 失敗のたびにすぐやり直すと、VRChat の制限がいつまでも解けない
fn on_rate_limited(retry_after: u32) {
    let streak = RATE_LIMIT_STREAK.fetch_add(1, Ordering::Relaxed).min(4);
    let backoff = (60u64 << streak).min(15 * 60);
    let secs = u64::from(retry_after).max(backoff);
    let until = (Instant::now().as_secs() + secs + 1).min(u32::MAX.into()) as u32;
    BLOCKED_UNTIL_S.fetch_max(until, Ordering::Relaxed);
    trace!("429 backoff={}s remaining={}s", backoff, blocked_secs());
}

fn on_not_rate_limited() {
    RATE_LIMIT_STREAK.store(0, Ordering::Relaxed);
}

/// 止めている残り秒数 (0 は止めていない)
fn blocked_secs() -> u32 {
    let until = BLOCKED_UNTIL_S.load(Ordering::Relaxed);
    let now = Instant::now().as_secs() as u32;
    until.saturating_sub(now)
}

/// 前の要求から [`CALL_GAP`] + ゆらぎ (0〜1 s) をあける。429 で止めている間はその終わりまで待つ
async fn pace(last: &mut Instant) {
    let jitter = Duration::from_millis(u64::from(RoscRng.next_u32() % 1000));
    let blocked = Instant::from_secs(u64::from(BLOCKED_UNTIL_S.load(Ordering::Relaxed)));
    Timer::at((*last + CALL_GAP + jitter).max(blocked)).await;
    while blocked_secs() > 0 {
        Timer::after_secs(blocked_secs().into()).await;
    }
}

/// 429 で止めている間、画面に残り時間を出して待つ (QR ログインの前など、画面を持っているところで使う)
async fn wait_unblocked(display: &mut Display) {
    loop {
        let secs = blocked_secs();
        if secs == 0 {
            return;
        }
        progress(3, secs.min(65535) as u16);
        if secs % 60 == 0 {
            trace!("cooldown remaining={}s", secs);
        }
        pico2w_300yen_lcd::vrc::screen::draw_rate_limit(&mut frame(display), secs);
        display.present().await;
        Timer::after_secs(1).await;
    }
}

/// API (`BASE + path`) を呼び、JSON をイベントにして `on` に渡す。
/// poll は別の関数で (`noinline`)。呼び出し元のフレームに TLS の経路を重ねない (docs/ticker.md §7.1)
#[allow(clippy::too_many_arguments)]
fn call_api<'a>(
    last: &'a mut Instant,
    net: &'a Net<'a>,
    bufs: &'a mut RestBufs,
    method: Method,
    path: &'a str,
    body: Option<&'a [u8]>,
    cookie: Option<&'a str>,
    on: impl FnMut(&Event<'_>) + 'a,
) -> impl Future<Output = Result<Reply, CallError>> + 'a {
    noinline(call_api_inner(last, net, bufs, method, path, body, cookie, on))
}

#[allow(clippy::too_many_arguments)]
async fn call_api_inner(
    last: &mut Instant,
    net: &Net<'_>,
    bufs: &mut RestBufs,
    method: Method,
    path: &str,
    body: Option<&[u8]>,
    cookie: Option<&str>,
    mut on: impl FnMut(&Event<'_>),
) -> Result<Reply, CallError> {
    bufs.url.clear();
    bufs.url.push_str(api::BASE).map_err(|_| CallError::Http)?;
    bufs.url.push_str(path).map_err(|_| CallError::Http)?;
    pace(last).await;
    let mut scanner = Scanner::new();
    let result = with_timeout(CALL_TIMEOUT, noinline(call(net, bufs, method, body, cookie, |chunk| scanner.feed(chunk, |e| on(&e)))))
        .await
        .unwrap_or(Err(CallError::Timeout));
    if let Err(e) = &result { trace!("API failed {:?}", e); }
    scanner.finish(|e| on(&e));
    *last = Instant::now();
    result
}

// ============================================================
// main
// ============================================================

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());
    // 前回の異常終了の記録を読んでから、この起動の記録を始める。スタックを越えたら HardFault にする
    let crash = boot_trace::read().as_ref().and_then(last_crash);
    let force = renew::requested();
    boot_trace::arm();
    supervisor::set_stack_limit();
    // Safety: HEAP_MEM は他から参照されない。init は 1 回だけ。
    unsafe { pico2w_300yen_lcd::heap::init(&mut *addr_of_mut!(HEAP_MEM)) };

    #[cfg(not(feature = "board-s12"))]
    let sd_miso = p.PIN_0;
    #[cfg(feature = "board-s12")]
    let sd_miso = p.PIN_19;
    let credentials = match init_sd(sd_miso, p.PIN_26, p.PIN_27, p.PIN_28) {
        Ok(volume_mgr) => read_credentials(&volume_mgr).map(|c| (c, volume_mgr)),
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
    match &crash {
        Some(c) => {
            defmt::warn!("last reset: {}", c.as_str());
            draw_message(&mut frame(&mut display), "前回止まって再起動した", &[c, "起動中…"], YELLOW);
        }
        None => draw_message(&mut frame(&mut display), TITLE, &["起動中…"], CYAN),
    }
    display.start(Irqs);
    if crash.is_some() {
        // 止まって再起動を繰り返すと VRChat への要求が積み重なって制限 (429) にかかる。
        // 続けて止まった回数に応じて 10 秒〜10 分待ってから始める (SCRATCH1 に回数)
        let streak = boot_trace::read_streak().min(8);
        boot_trace::write_streak(streak + 1);
        let wait = (10u32 << streak).min(600);
        let mut line: String<64> = String::new();
        let _ = write!(line, "{} 回続けて止まった。{} 秒待ってから始める", streak + 1, wait);
        draw_message(&mut frame(&mut display), "前回止まって再起動した", &[crash.as_deref().unwrap_or(""), &line], YELLOW);
        display.present().await;
        Timer::after_secs(wait.into()).await;
    } else {
        boot_trace::write_streak(0);
    }

    // GP7 のボタン (S12 以降の基板。古い基板では GP7 は LCD の線)
    #[cfg(feature = "board-s12")]
    let mut button = embassy_rp::gpio::Input::new(p.PIN_7, embassy_rp::gpio::Pull::Up);

    #[cfg(feature = "vrc-uart")]
    {
        let mut config = embassy_rp::uart::Config::default();
        config.baudrate = 115200;
        let tx = embassy_rp::uart::UartTx::new_blocking(p.UART0, p.PIN_0, config);
        UART.lock(|uart| uart.replace(Some(tx)));
    }
    let (usb, class) = build_logged_usb_device(UsbDriver::new(p.USB, Irqs), "VRChat friends");
    spawner.spawn(usb_task(usb, class)).unwrap();
    trace!("boot vrc_friends {} crash={}", env!("CARGO_PKG_VERSION"), crash.is_some());
    if let Some(reason) = &crash {
        trace!("previous fault {}", reason.as_str());
    }

    let mut flash: OtaFlash = Flash::new_blocking(p.FLASH);
    let area = DataArea::find();
    let icons = ICONS.init(RefCell::new(IconCache::new()));
    progress(1, 0);
    let (creds, sd) = match credentials {
        Ok(c) => c,
        Err(message) => {
            draw_message(&mut frame(&mut display), "Wi-Fi の設定が読めない", &[message, "SD に WIFI.TXT (1 行目 SSID、2 行目パスワード)"], RED);
            display.present().await;
            loop {
                Timer::after_secs(3600).await;
            }
        }
    };

    if let Some(area) = &area {
        icons.borrow_mut().scan(area);
    } else if let Err(e) = icons.borrow_mut().scan_sd(&sd) {
        trace!("image cache failed: {}", e);
    }
    trace!("image cache slots={} cached={}", icons.borrow().slots(), icons.borrow().cached());
    let pio1 = Pio::new(p.PIO1, Irqs);
    let wifi::Network { stack, mut control, .. } = wifi::start(
        &spawner,
        pio1,
        Cyw43Pins { pwr: p.PIN_23, cs: p.PIN_25, dio: p.PIN_24, clk: p.PIN_29, dma: p.DMA_CH4 },
        PowerManagementMode::PowerSave,
        || {},
    )
    .await;

    let rest = REST_BUFS.init_with(|| RestBufs {
        tls_rx: [0; TLS_RX],
        tls_tx: [0; TLS_TX],
        http_rx: [0; 8192],
        chunk: [0; 2048],
        url: String::new(),
        location: String::new(),
    });
    let wsb = WS_BUFS.init_with(|| WsBufs {
        tls_rx: [0; TLS_RX],
        tls_tx: [0; TLS_TX],
        chunk: [0; 2048],
        head: [0; 1024],
        out: [0; 160],
        request: String::new(),
        decoder: Decoder::new(),
    });
    let png = PNG.init_with(PngIcon::new);
    let shared = SHARED.init(RefCell::new(Shared::new()));
    let tcp_state = TCP_STATE.init(TcpState::new());
    let mut net = Net::new(stack, tcp_state);
    let mut last = Instant::now() - CALL_GAP;
    // 一度だけ読み込む。再接続や一時的な通信エラーでは保存し直さない。
    let mut login = match &area {
        Some(a) => flash_store::load_token(a),
        None => load_sd_login(&sd),
    };

    loop {
        progress(2, 0);
        // --- Wi-Fi (つながるまで、間隔を倍々に延ばして再試行) ---
        if !stack.is_config_up() {
            let mut retry = Duration::from_secs(5);
            loop {
                let mut line: String<64> = String::new();
                let _ = write!(line, "{} に接続中…", ascii_label::<32>(creds.ssid.as_bytes()));
                draw_message(&mut frame(&mut display), TITLE, &[&line], CYAN);
                display.present().await;
                match control.join(creds.ssid.as_str(), creds.join_options()).await {
                    Ok(()) => {
                        if with_timeout(DHCP_TIMEOUT, wifi::wait_ipv4(stack)).await.is_ok() {
                            break;
                        }
                        // Same recovery as ticker: release the association before another join.
                        trace!("DHCP timeout, leaving AP");
                        if with_timeout(Duration::from_secs(2), control.leave()).await.is_err() {
                            trace!("wifi leave timed out");
                        }
                    }
                    Err(e) => trace!("wifi join failed status={}", e.status),
                }
                draw_message(&mut frame(&mut display), "Wi-Fi につながらない", &["しばらくしてやり直すね"], RED);
                display.present().await;
                Timer::after(retry).await;
                retry = (retry * 2).min(Duration::from_secs(60));
            }
        }

        if net.pins.is_none() {
            draw_message(&mut frame(&mut display), TITLE, &["TLS certificate check"], CYAN);
            display.present().await;
            let buf = (&mut wsb.tls_rx[..vrc_trust::LEN]).try_into().unwrap();
            match noinline(renew::prepare(stack, &net, rest, &sd, buf, force, &mut display)).await {
                Ok((cache, deadline)) => {
                    net.pins = Some(cache);
                    spawner.spawn(renew::expiry(deadline)).unwrap();
                }
                Err(e) => {
                    trace!("certificate check failed: {}", e);
                    draw_message(&mut frame(&mut display), TITLE, &["TLS check failed", e, "Retry in 60s"], RED);
                    display.present().await;
                    Timer::after_secs(60).await;
                    continue;
                }
            }
        }
        progress(3, 0);
        // --- ログイン (保存したもの、無ければ QR) ---
        trace!("wifi ready");
        trace!("saved login={}", login.is_some());
        let record = match &login {
            Some(r) => r,
            None => match noinline(qr_login(&mut display, &net, rest, &mut last)).await {
                Ok(r) => {
                    let result = match &area {
                        Some(a) => flash_store::save_token(&mut flash, a, &r),
                        None => save_sd_login(&sd, &r),
                    };
                    match result {
                        Ok(()) => trace!("login saved to {}", if area.is_some() { "flash" } else { "SD" }),
                        Err(e) => trace!("login save failed: {}", e),
                    }
                    login.insert(r)
                }
                Err(message) => {
                    show_error(&mut display, &message).await;
                    continue;
                }
            },
        };
        let Some(cookie) = api::cookie_header(&record.token) else {
            forget(&mut flash, &area, &sd, &mut login);
            continue;
        };

        // --- ログインが生きているか (`GET /auth/user`)、pipeline のトークン (`GET /auth`) ---
        wait_unblocked(&mut display).await;
        draw_message(&mut frame(&mut display), TITLE, &["ログインを確かめてる…"], CYAN);
        display.present().await;
        let mut me = TopString::<64>::new("displayName");
        progress(5, 0);
        let mut my_location = MyLocationReader::default();
        let mut last_login = TopString::<32>::new("last_login");
        let reply = call_api(&mut last, &net, rest, Method::GET, "/auth/user", None, Some(&cookie), |e| {
            me.on_event(e);
            my_location.on_event(e);
            last_login.on_event(e);
        })
        .await;
        match reply {
            Ok(Reply { status: 200, .. }) => {}
            Ok(Reply { status: 429, .. }) => continue,
            Ok(Reply { status: 401, .. }) => {
                defmt::info!("saved login is no longer valid");
                forget(&mut flash, &area, &sd, &mut login);
                draw_message(&mut frame(&mut display), "ログインが切れてた", &["もう一度 QR でログインしてね"], YELLOW);
                display.present().await;
                Timer::after_secs(3).await;
                continue;
            }
            Ok(Reply { status, .. }) => {
                let mut s: String<96> = String::new();
                let _ = write!(s, "ログインの確認: HTTP {}", status);
                show_error(&mut display, &s).await;
                continue;
            }
            Err(e) => {
                let mut s: String<96> = String::new();
                let _ = write!(s, "ログインの確認: {}", e.label());
                show_error(&mut display, &s).await;
                continue;
            }
        }
        let me_name: api::Name = me.value.unwrap_or_else(|| record.name.clone());
        let mut pipe = TopString::<128>::new("token");
        progress(6, 0);
        let pipe_token = match call_api(&mut last, &net, rest, Method::GET, "/auth", None, Some(&cookie), |e| pipe.on_event(e)).await {
            Ok(Reply { status: 200, .. }) => pipe.value.unwrap_or_else(|| record.token.clone().as_str().try_into().unwrap_or_default()),
            _ => record.token.as_str().try_into().unwrap_or_default(),
        };

        {
            let mut s = shared.borrow_mut();
            s.reset(&me_name);
            s.my_location = my_location.result();
            s.my_moved_at = 0;
            s.my_last_login = login_unix(last_login.value.as_deref());
            let mine = s.my_location.clone();
            s.note_instance(&mine);
        }
        icons.borrow_mut().clear_failed();

        // --- 常時表示 ---
        let end = noinline(session(
            &net,
            wsb,
            &pipe_token,
            stack,
            rest,
            &mut last,
            &cookie,
            shared,
            icons,
            &sd,
            &mut flash,
            png,
            &mut display,
            #[cfg(feature = "board-s12")]
            &mut button,
        ))
        .await;
        defmt::info!("session end: {:?}", end);
        match end {
            End::AuthCheck | End::WifiLost => {}
            End::Logout => {
                draw_message(&mut frame(&mut display), "ログアウトしてる…", &["このログインを無効にして、保存を消すね"], YELLOW);
                display.present().await;
                let _ = call_api(&mut last, &net, rest, Method::PUT, "/logout", Some(b""), Some(&cookie), |_| {}).await;
                forget(&mut flash, &area, &sd, &mut login);
            }
        }
    }
}

/// 常時表示の間 (pipeline / REST / 画面 / ボタンを並べて動かす)。どれかが終われば終わる。
/// 各ループの poll は `noinline` で別の関数にし、最深経路をいちばん深いループ 1 本分にする
#[allow(clippy::too_many_arguments)]
async fn session(
    net: &Net<'_>,
    wsb: &mut WsBufs,
    pipe_token: &str,
    stack: Stack<'_>,
    rest: &mut RestBufs,
    last: &mut Instant,
    cookie: &str,
    shared: &RefCell<Shared>,
    icons: &RefCell<IconCache>,
    sd: &SdVolumeManager,
    flash: &mut OtaFlash,
    png: &mut PngIcon,
    display: &mut Display,
    #[cfg(feature = "board-s12")] button: &mut embassy_rp::gpio::Input<'_>,
) -> End {
    let png = RefCell::new(png);
    let result = select4(
        noinline(pipeline_loop(net, wsb, pipe_token, shared, stack)),
        noinline(rest_loop(net, rest, last, cookie, shared, icons, sd, flash, &png)),
        noinline(display_loop(display, shared, icons, sd, &png)),
        #[cfg(feature = "board-s12")]
        noinline(button_loop(button, shared)),
        #[cfg(not(feature = "board-s12"))]
        core::future::pending::<End>(),
    )
    .await;
    match result {
        Either4::First(e) | Either4::Second(e) | Either4::Fourth(e) => e,
        Either4::Third(never) => match never {},
    }
}

#[derive(Clone, Copy, Debug, defmt::Format, PartialEq, Eq)]
enum End {
    /// ログインが切れたかも (確かめ直す)
    AuthCheck,
    /// Wi-Fi が切れた
    WifiLost,
    /// ボタンの長押し
    #[cfg_attr(not(feature = "board-s12"), allow(dead_code))]
    Logout,
}

const LOGIN_FILE: &str = "VRCAUTH.BIN";

fn save_file(sd: &SdVolumeManager, name: &str, buf: &[u8]) -> Result<(), &'static str> {
    use embedded_sdmmc::{Mode, VolumeIdx};
    sdcard::with_deadline(12000, || {
        let volume = sd.open_volume(VolumeIdx(0)).map_err(|_| "SD volume")?;
        let root = volume.open_root_dir().map_err(|_| "SD root")?;
        let file = root
            .open_file_in_dir(name, Mode::ReadWriteCreateOrTruncate)
            .map_err(|_| "SD create")?;
        file.write(buf).map_err(|_| "SD write")?;
        file.flush().map_err(|_| "SD flush")?;
        file.close().map_err(|_| "SD close")
    })
}

fn load_sd_login(sd: &SdVolumeManager) -> Option<TokenRecord> {
    let mut page = [0; TOKEN_RECORD_LEN];
    let n = sdcard::with_deadline(8000, || sdcard::read_root_file(sd, LOGIN_FILE, &mut page)).ok()?;
    TokenRecord::decode(&page[..n])
}

fn save_sd_login(sd: &SdVolumeManager, record: &TokenRecord) -> Result<(), &'static str> {
    save_file(sd, LOGIN_FILE, &record.encode())?;
    if load_sd_login(sd).as_ref() != Some(record) {
        return Err("SD login readback");
    }
    Ok(())
}

fn forget(flash: &mut OtaFlash, area: &Option<DataArea>, sd: &SdVolumeManager, login: &mut Option<TokenRecord>) {
    *login = None;
    let result = match area {
        Some(a) => flash_store::erase_token(flash, a),
        None => sdcard::with_deadline(8000, || {
            let volume = sd.open_volume(embedded_sdmmc::VolumeIdx(0)).map_err(|_| "SD volume")?;
            let root = volume.open_root_dir().map_err(|_| "SD root")?;
            root.delete_entry_in_dir(LOGIN_FILE).map_err(|_| "SD login delete")
        }),
    };
    if let Err(e) = result {
        trace!("login erase failed: {}", e);
    }
}

async fn show_error(display: &mut Display, message: &str) {
    progress(9, if message.contains("TLS") { 1 } else if message.contains("DNS") { 2 } else { 3 });
    draw_message(&mut frame(display), "うまくいかなかった", &[message, "1 分後にやり直すね"], RED);
    display.present().await;
    Timer::after_secs(60).await;
}

// ============================================================
// QR ログイン
// ============================================================

async fn qr_login(display: &mut Display, net: &Net<'_>, bufs: &mut RestBufs, last: &mut Instant) -> Result<TokenRecord, String<96>> {
    fn fail(prefix: &str, detail: &str) -> String<96> {
        let mut s = String::new();
        let _ = write!(s, "{}: {}", prefix, detail);
        s
    }
    let mut interval = 10;
    let mut attempts = 0u32;
    loop {
        draw_message(&mut frame(display), TITLE, &["QR コードを取得中…"], CYAN);
        display.present().await;
        progress(3, blocked_secs() as u16);
        wait_unblocked(display).await;
        let mut code = DeviceCode::default();
        let mut err = ErrorReader::default();
        let reply = call_api(last, net, bufs, Method::POST, "/auth/device/code", Some(b""), None, |e| {
            code.on_event(e);
            err.on_event(e);
        })
        .await
        .map_err(|e| fail("コード発行", e.label()))?;
        if reply.status == 429 {
            continue;
        }
        if reply.status != 200 || !code.is_valid() {
            let mut s = String::new();
            let _ = write!(s, "コード発行: HTTP {} {}", reply.status, err.message.as_str());
            return Err(s);
        }
        let Some(body) = api::status_body(&code.device_code) else {
            return Err(fail("コード発行", "変なコード"));
        };
        trace!("QR issued ttl={}s interval={}s", code.lifetime_secs(), code.poll_secs());
        let started = Instant::now();
        let expires = started + Duration::from_secs(code.lifetime_secs().into());
        let mut minimum = code.poll_secs();
        interval = interval.max(minimum);
        if api::poll_delay(interval, minimum, code.lifetime_secs()).is_none() {
            return Err(fail("コード発行", "確認間隔が有効期限を超えてる"));
        }
        let mut note: String<64> = String::new();
        let _ = note.push_str("承認を待ってる…");
        let set = |note: &mut String<64>, text: &str| {
            note.clear();
            let _ = note.push_str(text);
        };
        'poll: loop {
            let remaining = code.remaining_secs(started.elapsed().as_secs() as u32);
            let Some(delay) = api::poll_delay(interval, minimum, remaining) else {
                break;
            };
            let wake = Instant::now() + Duration::from_secs(delay.into());
            trace!("next status in {}s", delay);
            while Instant::now() < wake || blocked_secs() > 0 {
                let remaining = code.remaining_secs(started.elapsed().as_secs() as u32);
                let blocked = blocked_secs();
                if !api::qr_usable(remaining.saturating_sub(5), blocked) {
                    trace!("QR expired or blocked beyond lifetime, remaining={}s blocked={}s", remaining, blocked);
                    break 'poll;
                }
                if blocked != 0 {
                    note.clear();
                    let _ = write!(note, "429 あと {}:{:02}", blocked / 60, blocked % 60);
                }
                progress(4, remaining as u16);
                draw_login(&mut frame(display), &code, remaining.saturating_sub(5), &note);
                display.present().await;
                Timer::after_secs(1).await;
            }
            let mut status = StatusReader::default();
            if Instant::now() >= expires {
                break;
            }
            if code.remaining_secs(started.elapsed().as_secs() as u32) <= 5 {
                draw_message(&mut frame(display), TITLE, &["ログインを確かめてる…"], CYAN);
                display.present().await;
            }
            attempts += 1;
            trace!("status attempt={} age={}s", attempts, started.elapsed().as_secs());
            interval = api::next_poll_secs(interval, minimum);
            let request = call_api(last, net, bufs, Method::POST, "/auth/device/status", Some(body.as_bytes()), None, |e| status.on_event(e));
            let reply = match embassy_time::with_deadline(expires, request).await {
                Err(_) => break,
                Ok(Ok(r)) => r,
                Ok(Err(e)) => {
                    set(&mut note, e.label());
                    continue;
                }
            };
            if reply.status == 429 {
                continue;
            }
            trace!("device/status {:?}", status.status);
            match status.status {
                DeviceStatus::Approved => {
                    let Some(token) = reply.auth else {
                        return Err(fail("ログイン", "承認されたのにクッキーが来ない"));
                    };
                    let mut record = TokenRecord::default();
                    record.token.push_str(&token).map_err(|_| fail("ログイン", "クッキーが長すぎる"))?;
                    copy_trim(&mut record.name, &status.display_name);
                    defmt::info!("logged in ({} chars)", token.len());
                    return Ok(record);
                }
                DeviceStatus::Pending => set(&mut note, "承認を待ってる…"),
                DeviceStatus::SlowDown => {
                    minimum = minimum.saturating_add(5);
                    interval = interval.max(minimum);
                    note.clear();
                    let _ = write!(note, "間隔を{}秒にするね (slow_down)", interval);
                }
                DeviceStatus::Expired => break,
                DeviceStatus::Unknown => {
                    let mut s: String<96> = String::new();
                    let _ = write!(s, "ログイン: HTTP {} の応答が読めない", reply.status);
                    return Err(s);
                }
            }
        }
    }
}

// ============================================================
// pipeline (WebSocket)
// ============================================================

enum Session {
    /// 101 で始まり、その後に切れた
    WasLive,
    /// 始まらなかった
    Failed,
    /// 401 (ログインが切れたかも)
    Unauthorized,
}

async fn pipeline_loop(net: &Net<'_>, wb: &mut WsBufs, token: &str, shared: &RefCell<Shared>, stack: Stack<'_>) -> End {
    let mut backoff = PIPELINE_BACKOFF_MIN;
    let mut failures = 0u32;
    // 最初の接続は一覧の読み込みと同時なので、読み直しは要らない
    let mut down_since: Option<Instant> = None;
    loop {
        set_link(shared, if failures >= 3 { Link::Offline } else { Link::Syncing });
        // 429 で全体を止めている間はつなぎに行かない
        while blocked_secs() > 0 {
            Timer::after_secs(u64::from(blocked_secs())).await;
        }
        match noinline(pipeline_session(net, wb, token, shared, &mut down_since)).await {
            Session::WasLive => {
                failures = 0;
                backoff = PIPELINE_BACKOFF_MIN;
                down_since = Some(Instant::now());
            }
            Session::Failed => {
                failures += 1;
                down_since.get_or_insert(Instant::now());
            }
            Session::Unauthorized => return End::AuthCheck,
        }
        set_link(shared, if failures >= 3 { Link::Offline } else { Link::Syncing });
        if !stack.is_link_up() || !stack.is_config_up() {
            // Wi-Fi が切れていれば、少し待って戻らなければつなぎ直してもらう
            if with_timeout(Duration::from_secs(30), stack.wait_config_up()).await.is_err() {
                return End::WifiLost;
            }
        }
        let jitter = Duration::from_millis(u64::from(RoscRng.next_u32() % 2000));
        Timer::after(backoff + jitter).await;
        backoff = (backoff * 2).min(PIPELINE_BACKOFF_MAX);
    }
}

fn set_link(shared: &RefCell<Shared>, link: Link) {
    let mut s = shared.borrow_mut();
    if s.link != link {
        s.link = link;
        s.dirty = true;
    }
}

fn random_mask() -> [u8; 4] {
    RoscRng.next_u32().to_le_bytes()
}

async fn pipeline_session(
    net: &Net<'_>,
    wb: &mut WsBufs,
    token: &str,
    shared: &RefCell<Shared>,
    down_since: &mut Option<Instant>,
) -> Session {
    let Some(path) = api::pipeline_path(token) else {
        return Session::Unauthorized;
    };
    let WsBufs { tls_rx, tls_tx, chunk, head, out, request, decoder } = wb;
    let mut key_bytes = [0u8; 16];
    for c in key_bytes.chunks_mut(4) {
        c.copy_from_slice(&RoscRng.next_u32().to_le_bytes());
    }
    let key = ws::key_base64(&key_bytes);
    if ws::handshake_request(request, api::PIPELINE_HOST, &path, &key, api::USER_AGENT).is_err() {
        return Session::Failed;
    }

    trace!("pipeline connecting");
    let mut client = net.client(tls_rx, tls_tx, net.verify(1));
    let connect = with_timeout(CALL_TIMEOUT, client.resource("https://pipeline.vrchat.cloud")).await;
    let mut resource = match connect {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            pinned_error(e);
            return Session::Failed;
        }
        Err(_) => return Session::Failed,
    };
    let conn = &mut resource.conn;
    if with_timeout(CALL_TIMEOUT, async {
        conn.write_all(request.as_bytes()).await?;
        conn.flush().await
    })
    .await
    .map_or(true, |r| r.is_err())
    {
        return Session::Failed;
    }

    // --- 101 を待つ ---
    let mut got = 0usize;
    let body_start = loop {
        if got == head.len() {
            return Session::Failed;
        }
        let n = match with_timeout(CALL_TIMEOUT, conn.read(&mut head[got..])).await {
            Ok(Ok(n)) if n > 0 => n,
            _ => return Session::Failed,
        };
        got += n;
        match ws::handshake_response(&head[..got]) {
            Ok(len) => break len,
            Err(HandshakeError::Incomplete) => continue,
            Err(HandshakeError::Status(401 | 403)) => return Session::Unauthorized,
            Err(HandshakeError::Status(429)) => {
                let retry = ws::retry_after(&head[..got]).unwrap_or(0);
                trace!("pipeline HTTP 429 retry_after={}s", retry);
                on_rate_limited(retry);
                return Session::Failed;
            }
            Err(e) => {
                defmt::warn!("pipeline handshake: {:?}", defmt::Debug2Format(&e));
                return Session::Failed;
            }
        }
    };
    trace!("pipeline HTTP 101 connected");
    decoder.reset();
    {
        let mut s = shared.borrow_mut();
        s.link = Link::Live;
        s.dirty = true;
        if let Some(since) = down_since.take()
            && since.elapsed() >= RESYNC_AFTER_GAP
        {
            s.need_resync = true;
        }
    }

    let mut pong: Option<Vec<u8, 125>> = None;
    let mut closed = false;
    let handle = |frame: ws::Frame<'_>, pong: &mut Option<Vec<u8, 125>>, closed: &mut bool| match frame {
        ws::Frame::Message { text: true, payload } => {
            apply_pipeline(payload, shared);
        }
        ws::Frame::Message { .. } => {}
        ws::Frame::TooBig { len } => {
            defmt::warn!("pipeline message too big ({} B), resync later", len);
            shared.borrow_mut().need_resync = true;
        }
        ws::Frame::Ping(p) => *pong = Vec::from_slice(p).ok(),
        ws::Frame::Pong => {}
        ws::Frame::Close(code) => {
            defmt::info!("pipeline closed by server: {}", code);
            *closed = true;
        }
    };
    if decoder.feed(&head[body_start..got], |f| handle(f, &mut pong, &mut closed)).is_err() {
        return Session::WasLive;
    }

    let mut ping_sent = false;
    loop {
        if let Some(p) = pong.take() {
            let n = ws::encode_frame(ws::OP_PONG, &p, random_mask(), out);
            if conn.write_all(&out[..n]).await.is_err() || conn.flush().await.is_err() {
                return Session::WasLive;
            }
        }
        if closed {
            return Session::WasLive;
        }
        match with_timeout(PIPELINE_IDLE, conn.read(chunk)).await {
            Err(_) => {
                if ping_sent {
                    defmt::warn!("pipeline silent, reconnecting");
                    return Session::WasLive;
                }
                let n = ws::encode_frame(ws::OP_PING, b"", random_mask(), out);
                if conn.write_all(&out[..n]).await.is_err() || conn.flush().await.is_err() {
                    return Session::WasLive;
                }
                ping_sent = true;
            }
            Ok(Ok(0)) | Ok(Err(_)) => return Session::WasLive,
            Ok(Ok(n)) => {
                ping_sent = false;
                if decoder.feed(&chunk[..n], |f| handle(f, &mut pong, &mut closed)).is_err() {
                    defmt::warn!("pipeline protocol error");
                    return Session::WasLive;
                }
            }
        }
    }
}

/// pipeline のメッセージ 1 つを一覧に反映する
fn apply_pipeline(payload: &mut [u8], shared: &RefCell<Shared>) {
    let Some((kind, range)) = pipeline::split(payload) else { return };
    if kind == EventKind::Other {
        return;
    }
    let mut ev = FriendEvent::default();
    let mut sc = Scanner::new();
    sc.feed(&payload[range], |e| ev.on_event(&e));
    sc.finish(|e| ev.on_event(&e));
    if ev.user_id.is_empty() {
        return;
    }
    let mut s = shared.borrow_mut();
    let s = &mut *s;
    if let (Some(name), Some((_, world, _))) = (&ev.world_name, &ev.location) {
        let _ = s.add_world(world, name, &ev.world_thumb, false);
    }
    let now = now_s();
    if kind == EventKind::MyLocation {
        if ev.location.is_some() && s.my_location != ev.location_raw {
            defmt::info!("pipeline my-location");
            s.my_location = ev.location_raw.clone();
            s.my_moved_at = now;
            s.note_instance(&ev.location_raw);
            s.dirty = true;
        }
        return;
    }
    let pos = s.friends.iter().position(|f| f.id == ev.user_id);
    defmt::info!("pipeline {} {} (listed {})", pipeline::kind_label(kind), ev.user_id.as_str(), pos.is_some());
    if (kind == EventKind::Update && pos.is_none()) || !s.favorites.contains(&ev.user_id) {
        return;
    }
    let mut merged = ev.merged(kind, pos.map(|i| &s.friends[i]));
    if !merged.in_game {
        if let Some(i) = pos {
            went_offline(&mut s.offline, &s.friends[i], now);
            s.friends.remove(i);
            s.dirty = true;
        }
        return;
    }
    s.back_online(&ev.user_id);
    // pipeline が知らせてきた人はオンラインと確かめられた
    merged.stale = false;
    // 居場所が変わった時刻、ログインした時刻、見出しの知らせ
    merged.observe_location(pos.map(|i| &s.friends[i]), now);
    if kind == EventKind::Online {
        merged.online_at = now;
        s.push_notice(&merged.id);
    }
    match pos {
        Some(i) => s.friends[i] = merged,
        None => {
            let _ = s.friends.push(merged);
        }
    }
    // 表が埋まっていたら使われていない行を消してから入れるので、この人の居場所を先に新しくしておく
    // (前の居場所の行が消せるように)
    if ev.location.is_some() {
        s.note_instance(&ev.location_raw);
    }
    api::sort_online(&mut s.friends);
    s.dirty = true;
}

// ============================================================
// REST (一覧の読み直し、アイコン、ワールド名)
// ============================================================

enum Fail {
    Unauthorized,
    RateLimited,
    Other,
}

#[allow(clippy::too_many_arguments)]
async fn rest_loop(
    net: &Net<'_>,
    bufs: &mut RestBufs,
    last: &mut Instant,
    cookie: &str,
    shared: &RefCell<Shared>,
    icons: &RefCell<IconCache>,
    sd: &SdVolumeManager,
    flash: &mut OtaFlash,
    png: &RefCell<&mut PngIcon>,
) -> End {
    let mut next_resync = Instant::now();
    loop {
        {
            let s = &mut *shared.borrow_mut();
            if s.loaded && s.popup.is_none() && !s.notices.is_empty() {
                let cache = icons.borrow();
                s.popup = api::take_ready_notice(&mut s.notices, &s.friends, now_s(), |key| cache.index(key));
            }
        }
        if shared.borrow().popup.is_some() {
            Timer::after_millis(100).await;
            continue;
        }
        let due = {
            let s = shared.borrow();
            s.need_resync || Instant::now() >= next_resync
        };
        if due {
            let result = noinline(resync(net, bufs, last, cookie, shared)).await;
            {
                let mut s = shared.borrow_mut();
                s.syncing = false;
                s.dirty = true;
            }
            match result {
                Ok(()) => {
                    next_resync = Instant::now() + RESYNC_EVERY;
                    icons.borrow_mut().clear_failed();
                    shared.borrow_mut().worlds_failed.clear();
                }
                Err(Fail::Unauthorized) => return End::AuthCheck,
                Err(Fail::RateLimited) => {
                    next_resync = Instant::now() + RATE_LIMIT_PAUSE;
                    Timer::after(RATE_LIMIT_PAUSE).await;
                }
                Err(Fail::Other) => next_resync = Instant::now() + RESYNC_RETRY,
            }
            shared.borrow_mut().need_resync = false;
            continue;
        }

        // アイコン (通知待ちを先に、残りは画面に出る順)
        let icon_job = {
            let s = shared.borrow();
            let c = icons.borrow();
            let pending = s.notices.iter().filter_map(|id| s.friends.iter().find(|f| &f.id == id));
            pending.chain(s.friends.iter()).find_map(|f| {
                let r = api::icon_request(&f.icon)?;
                (c.index(&r.key).is_none() && !c.is_failed(&r.key)).then_some((r, f.icon.clone()))
            }).filter(|_| c.has_spare(|key| avatar_in_use(&s, key)))
        };
        if let Some((request, url)) = icon_job {
            let mut decoder = png.borrow_mut();
            match noinline(fetch_icon(net, bufs, last, cookie, &request, &url, &mut decoder)).await {
                Ok(pixels) => {
                    let s = shared.borrow();
                    let in_use = |key: &str| avatar_in_use(&s, key);
                    let mut c = icons.borrow_mut();
                    match c.store(sd, flash, &request.key, pixels, in_use, &mut bufs.http_rx[..ICON_SLOT_LEN]) {
                        Ok(()) => trace!("avatar cached"),
                        Err(e) => {
                            trace!("avatar store failed: {}", e);
                            c.mark_failed(&request.key);
                        }
                    }
                    drop(s);
                    shared.borrow_mut().dirty = true;
                }
                Err(Fail::RateLimited) => {
                    drop(decoder);
                    Timer::after(RATE_LIMIT_PAUSE).await;
                }
                Err(_) => icons.borrow_mut().mark_failed(&request.key),
            }
            continue;
        }

        // ワールドの名前とサムネイル (名前かサムネイルの分からないワールドにいる人、自分)
        let world_job = {
            let s = shared.borrow();
            let mine = s.my_world();
            core::iter::once(mine).chain(s.friends.iter().map(|f| f.world.as_str())).find_map(|w| {
                let need = match s.world(w) {
                    None => true,
                    Some(known) => known.thumb.is_empty() && !known.checked,
                };
                (!w.is_empty() && need && !s.worlds_failed.is_full() && !s.worlds_failed.contains(&api::fnv1a(w.as_bytes()))).then(|| {
                    let mut id = WorldId::new();
                    copy_trim(&mut id, w);
                    id
                })
            })
        };
        if let Some(world) = world_job {
            noinline(fetch_world(net, bufs, last, cookie, shared, &world)).await;
            continue;
        }

        // ワールドのサムネイル (画面に出る順。各枠の背景にする)。
        // 今いる人のアイコンやサムネイルを追い出さないと入らないときは取らない (追い出し合いで取り直し続けないように)
        let thumb_job = {
            let s = shared.borrow();
            let c = icons.borrow();
            s.friends
                .iter()
                .find_map(|f| {
                    let w = s.world(&f.world)?;
                    let r = api::icon_request(&w.thumb)?;
                    (c.index(&r.key).is_none() && !c.is_failed(&r.key)).then_some((r, w.thumb.clone()))
                })
                .filter(|_| c.has_spare(|key| image_in_use(&s, key)))
        };
        if let Some((request, url)) = thumb_job {
            let mut decoder = png.borrow_mut();
            match noinline(fetch_icon(net, bufs, last, cookie, &request, &url, &mut decoder)).await {
                Ok(pixels) => {
                    let s = shared.borrow();
                    let in_use = |key: &str| image_in_use(&s, key);
                    let mut c = icons.borrow_mut();
                    if let Err(e) = c.store(sd, flash, &request.key, pixels, in_use, &mut bufs.http_rx[..ICON_SLOT_LEN]) {
                        trace!("thumbnail store failed: {}", e);
                        c.mark_failed(&request.key);
                    } else {
                        trace!("thumbnail cached");
                    }
                    drop(s);
                    shared.borrow_mut().dirty = true;
                }
                Err(Fail::RateLimited) => {
                    drop(decoder);
                    Timer::after(RATE_LIMIT_PAUSE).await;
                }
                Err(_) => icons.borrow_mut().mark_failed(&request.key),
            }
            continue;
        }

        // インスタンスの人数 (まだ読んでいないか、読んでから時間がたったもの)
        let instance_job = {
            let mut s = shared.borrow_mut();
            s.prune_instances();
            s.instances
                .iter()
                .find(|i| i.checked.is_none_or(|t| t.elapsed() >= INSTANCE_EVERY))
                .map(|i| (i.key, i.location.clone()))
        };
        if let Some((key, location)) = instance_job {
            let mut path: String<224> = String::new();
            let _ = write!(path, "/instances/{}", location);
            let mut reader = InstanceReader::default();
            let reply = call_api(last, net, bufs, Method::GET, &path, None, Some(cookie), |e| reader.on_event(e)).await;
            let users = match reply {
                Ok(Reply { status: 200, .. }) => reader.result(),
                Ok(Reply { status: 429, .. }) => {
                    Timer::after(RATE_LIMIT_PAUSE).await;
                    continue;
                }
                Ok(Reply { status, .. }) => {
                    defmt::warn!("instance: HTTP {}", status);
                    None
                }
                Err(e) => {
                    defmt::warn!("instance: {}", e);
                    None
                }
            };
            trace!("instance count available={}", users.is_some());
            let mut s = shared.borrow_mut();
            let s = &mut *s;
            if let Some(i) = s.instances.iter_mut().find(|i| i.key == key) {
                i.checked = Some(Instant::now());
                if i.users != users {
                    i.users = users;
                    s.dirty = true;
                }
            }
            continue;
        }

        Timer::after_secs(2).await;
    }
}

// アイコンは背景より優先。全枠が現役のアイコンなら追い出し合いを防ぐ。
fn avatar_in_use(s: &Shared, key: &str) -> bool {
    s.friends.iter().any(|f| api::icon_request(&f.icon).is_some_and(|r| r.key == key))
}

/// アイコンかワールドのサムネイルとして、今だれかに使われている画像か (キャッシュから消さない)
fn image_in_use(s: &Shared, key: &str) -> bool {
    let is = |url: &str| api::icon_request(url).is_some_and(|r| r.key == key);
    s.friends.iter().any(|f| is(&f.icon) || s.world(&f.world).is_some_and(|w| is(&w.thumb)))
}

/// `/worlds/{id}` を読んで名前とサムネイルを覚える
async fn fetch_world(net: &Net<'_>, bufs: &mut RestBufs, last: &mut Instant, cookie: &str, shared: &RefCell<Shared>, world: &str) {
    let mut path: String<96> = String::new();
    let _ = write!(path, "/worlds/{}", world);
    let mut name = TopString::<64>::new("name");
    let mut thumb = TopString::<192>::new("thumbnailImageUrl");
    let reply = call_api(last, net, bufs, Method::GET, &path, None, Some(cookie), |e| {
        name.on_event(e);
        thumb.on_event(e);
    })
    .await;
    let mut s = shared.borrow_mut();
    let failed = |s: &mut Shared| {
        let _ = s.worlds_failed.push(api::fnv1a(world.as_bytes()));
    };
    match (reply, name.value) {
        (Ok(Reply { status: 200, .. }), Some(n)) => {
            let t = thumb.value.as_deref().unwrap_or("");
            if s.add_world(world, &n, t, true) {
                s.dirty = true;
            } else {
                failed(&mut s);
            }
        }
        (Ok(Reply { status: 429, .. }), _) => {
            drop(s);
            Timer::after(RATE_LIMIT_PAUSE).await;
        }
        _ => failed(&mut s),
    }
}

/// お気に入りとオンラインのフレンドを読み直す
async fn resync(net: &Net<'_>, bufs: &mut RestBufs, last: &mut Instant, cookie: &str, shared: &RefCell<Shared>) -> Result<(), Fail> {
    fn check(reply: Result<Reply, CallError>) -> Result<(), Fail> {
        match reply {
            Ok(Reply { status: 200, .. }) => Ok(()),
            Ok(Reply { status: 401, .. }) => Err(Fail::Unauthorized),
            Ok(Reply { status: 429, .. }) => Err(Fail::RateLimited),
            Ok(Reply { status, .. }) => {
                defmt::warn!("resync: HTTP {}", status);
                Err(Fail::Other)
            }
            Err(e) => {
                defmt::warn!("resync: {}", e);
                Err(Fail::Other)
            }
        }
    }
    shared.borrow_mut().syncing = true;
    let mut path: String<96> = String::new();

    // --- 自分の前回ログインと居場所 (`GET /auth/user`)。pipeline が切れている間に動いていても合わせ直す ---
    // 初回はログイン確認の /auth/user で取得済み。
    if shared.borrow().loaded {
        check(noinline(read_me(net, bufs, last, cookie, shared)).await)?;
    }

    // --- お気に入り (100 件ずつ)。全部読めてから入れ替える ---
    let mut fresh = Favorites { ids: Vec::new(), per_group: [0; api::FAVORITE_GROUPS], dropped: 0 };
    let mut offset: u16 = 0;
    loop {
        path.clear();
        let _ = write!(path, "/favorites?type=friend&n={}&offset={}", FAVORITES_PAGE, offset);
        let mut reader = FavoritesReader::default();
        let reply = call_api(last, net, bufs, Method::GET, &path, None, Some(cookie), |e| reader.on_event(e, &mut fresh)).await;
        check(reply)?;
        if reader.entries < FAVORITES_PAGE || usize::from(offset) + usize::from(FAVORITES_PAGE) >= api::FAVORITES_MAX {
            break;
        }
        offset += FAVORITES_PAGE;
    }

    // --- オンラインのフレンド (50 件ずつ、お気に入りだけ残す) ---
    // 今の一覧を「未確認」にして、読めた人を書き換えていく。途中で失敗したら前の一覧のまま
    for f in shared.borrow_mut().friends.iter_mut() {
        f.stale = true;
    }
    let mut result = Ok(());
    if !fresh.ids.is_empty() {
        for page in 0..FRIENDS_PAGES_MAX {
            path.clear();
            let _ = write!(path, "/auth/user/friends?offline=false&n={}&offset={}", FRIENDS_PAGE, page * FRIENDS_PAGE);
            let mut reader = FriendsReader::in_game(now_s());
            let reply = call_api(last, net, bufs, Method::GET, &path, None, Some(cookie), |e| {
                let mut s = shared.borrow_mut();
                reader.on_event(e, &fresh, &mut s.friends);
                if let Some(location) = reader.take_location() {
                    s.note_instance(location);
                }
            })
            .await;
            if let Err(e) = check(reply) {
                result = Err(e);
                break;
            }
            if reader.entries < FRIENDS_PAGE {
                break;
            }
        }
    }
    let mut s = shared.borrow_mut();
    if let Err(e) = result {
        for f in s.friends.iter_mut() {
            f.stale = false;
        }
        return Err(e);
    }
    let now = now_s();
    let s = &mut *s;
    for f in s.friends.iter().filter(|f| f.stale) {
        went_offline(&mut s.offline, f, now);
    }
    s.friends.retain(|f| !f.stale);
    let online = &s.friends;
    s.offline.retain(|o| !online.iter().any(|f| api::user_key(&f.id) == o.id));
    s.favorites = fresh;
    api::sort_online(&mut s.friends);
    s.loaded = true;
    trace!("avatar sources={}", s.friends.iter().filter(|f| !f.icon.is_empty()).count());
    trace!("sync favorites={} online={} clock={} last_login={} heap={}", s.favorites.ids.len(), s.friends.len(), clock_now().is_some(), s.my_last_login != 0, pico2w_300yen_lcd::heap::used());
    Ok(())
}

/// アイコンを取って縮める (`/image/…/128` → リダイレクト → PNG)
async fn fetch_icon<'p>(
    net: &Net<'_>,
    bufs: &mut RestBufs,
    last: &mut Instant,
    cookie: &str,
    request: &api::IconRequest,
    url: &str,
    png: &'p mut PngIcon,
) -> Result<&'p [u16; ICON_SIZE * ICON_SIZE], Fail> {
    bufs.url.clear();
    let ok = match &request.api_path {
        Some(path) => bufs.url.push_str(api::BASE).is_ok() && bufs.url.push_str(path).is_ok(),
        None => bufs.url.push_str(url).is_ok(),
    };
    if !ok {
        return Err(Fail::Other);
    }
    for _hop in 0..4 {
        pace(last).await;
        png.reset();
        let mut error = None;
        // クッキーは api.vrchat.cloud にだけ送る (リダイレクト先には送らない)
        let to_api = bufs.url.starts_with("https://api.vrchat.cloud/");
        let result = with_timeout(
            Duration::from_secs(45),
            noinline(call(net, bufs, Method::GET, None, to_api.then_some(cookie), |chunk| {
                if error.is_none()
                    && let Err(e) = png.feed(chunk)
                {
                    error = Some(e);
                }
            })),
        )
        .await
        .unwrap_or(Err(CallError::Timeout));
        *last = Instant::now();
        match result {
            Ok(Reply { status: 200, .. }) => {
                if let Some(e) = error {
                    trace!("image decode failed: {:?}", e);
                    return Err(Fail::Other);
                }
                return match png.finish() {
                    Ok(_) => Ok(png.finish().map_err(|_| Fail::Other)?),
                    Err(e) => {
                        trace!("image decode failed: {:?}", e);
                        Err(Fail::Other)
                    }
                };
            }
            Ok(Reply { status: 301 | 302 | 303 | 307 | 308, .. }) if !bufs.location.is_empty() => {
                let RestBufs { url, location, .. } = bufs;
                url.clear();
                let _ = url.push_str(location);
            }
            Ok(Reply { status: 429, .. }) => return Err(Fail::RateLimited),
            Ok(Reply { status, .. }) => {
                defmt::warn!("icon {}: HTTP {}", request.key.as_str(), status);
                return Err(Fail::Other);
            }
            Err(e) => {
                trace!("image request failed: {:?}", e);
                return Err(Fail::Other);
            }
        }
    }
    Err(Fail::Other)
}

// ============================================================
// 画面
// ============================================================

async fn display_loop(display: &mut Display, shared: &RefCell<Shared>, icons: &RefCell<IconCache>, sd: &SdVolumeManager, png: &RefCell<&mut PngIcon>) -> core::convert::Infallible {
    let mut page = 0usize;
    let mut next_flip = Instant::now() + PAGE_EVERY;
    let mut next_redraw = Instant::now() + REDRAW_EVERY;
    // 今出しているログインの札を出し始めた時刻
    let mut notice_since: Option<Instant> = None;
    let mut popup_drawn = false;
    let mut frames = 0u32;
    let mut next_frame = Instant::now();
    let mut showing_loading = false;
    let mut last_beat = 0;
    // 最後に描いた時計の分 (変わったら描き直す)
    let mut drawn_minute: Option<(u8, u8)> = None;
    'display: loop {
        if notice_since.is_some() {
            Timer::at(next_frame).await;
            next_frame = Instant::now() + ANIM_FRAME;
        } else {
            Timer::after_millis(200).await;
        }
        if blocked_secs() > 0 && !shared.borrow().loaded {
            wait_unblocked(display).await;
            showing_loading = false;
        }
        let beat = Instant::now().as_secs();
        'paint: {
            let mut s = shared.borrow_mut();
            if !s.loaded {
                if !showing_loading || s.dirty {
                    s.dirty = false;
                    let mut line: String<64> = String::new();
                    let _ = write!(line, "{} でログイン中", s.me.as_str());
                    draw_message(&mut frame(display), TITLE, &[&line, "お気に入りのフレンドを読んでる…"], CYAN);
                    showing_loading = true;
                } else {
                    continue 'display;
                }
            } else {
                showing_loading = false;
                if s.syncing {
                    if beat == last_beat { continue 'display; }
                    break 'paint; // 読み直し中も稼働表示だけ進める
                }
                let now = Instant::now();
                // ログインの札: 1 人ずつ clean::POPUP_MS だけ、動かしながら出す (その間ページは送らない)
                let popup = Duration::from_millis(u64::from(clean::POPUP_MS));
                let mut notice_changed = false;
                // ボタンを押せば札を閉じる
                let dismissed = notice_since.is_some() && core::mem::take(&mut s.next_page);
                let left = s.popup.as_ref().is_some_and(|(id, _)| !s.friends.iter().any(|f| f.id == *id));
                if left || notice_since.is_some_and(|t| dismissed || now >= t + popup) {
                    s.popup = None;
                    trace!("popup frames={}", frames);
                    notice_since = None;
                    notice_changed = true;
                    next_flip = now + PAGE_EVERY;
                }
                if notice_since.is_none() && s.popup.is_some() {
                    let Ok(mut work) = png.try_borrow_mut() else { continue 'display };
                    work.popup_buffer().fill(0);
                    frames = 0;
                    popup_drawn = false;
                    notice_since = Some(now);
                    notice_changed = true;
                }
                let flip = notice_since.is_none() && (now >= next_flip || s.next_page);
                let minute = clock_now().map(|c| (c.hour, c.minute));
                let tick = now >= next_redraw || minute != drawn_minute;
                // The popup stays still for most of its lifetime. Avoid rereading the SD on every tick.
                let stationary = notice_since.is_some_and(|t| clean::popup_stationary((now - t).as_millis() as u32));
                if !(s.dirty || flip || tick || notice_changed || (notice_since.is_some() && !(stationary && popup_drawn))) {
                    if beat == last_beat { continue 'display; }
                    break 'paint;
                }
                popup_drawn = stationary;
                if flip {
                    page = page.wrapping_add(1);
                    next_flip = now + PAGE_EVERY;
                    s.next_page = false;
                }
                next_redraw = now + REDRAW_EVERY;
                drawn_minute = minute;
                s.dirty = false;
                let notice = notice_since.and_then(|t| {
                    let ms = now.saturating_duration_since(t).as_millis().min(u64::from(u32::MAX)) as u32;
                    s.popup.as_ref().map(|(id, slot)| (id.clone(), *slot, ms))
                });
                let mut work = notice.as_ref().map(|_| png.borrow_mut());
                let buffer = work.as_mut().map(|p| p.popup_buffer());
                let (drawn, shown) = draw_friends(&mut frame(display), &s, &icons.borrow(), sd, page, notice.as_ref(), buffer);
                page = drawn;
                if notice.is_some() && !shown {
                    trace!("popup skipped: avatar read failed");
                    s.popup = None;
                    notice_since = None;
                    s.dirty = true;
                } else if shown {
                    if frames == 0 {
                        trace!("popup avatar ready");
                        // Start the animation after the one-time SD reads.
                        notice_since = Some(Instant::now());
                        next_frame = Instant::now() + ANIM_FRAME;
                    }
                    frames += 1;
                }
            }
        }
        if !showing_loading {
            clean::heartbeat(&mut frame(display), beat);
            last_beat = beat;
        }
        display.present().await;
        let s = shared.borrow();
        if s.loaded && !s.syncing {
            progress(if s.link == Link::Live { 8 } else { 7 }, s.friends.len() as u16);
        }
    }
}

/// 6 人ずつの画面 (案C) を描く。描いたページ (ページ数で丸めたもの) を返す
#[inline(never)]
fn draw_friends(f: &mut Frame<'_>, s: &Shared, icons: &IconCache, sd: &SdVolumeManager, page: usize, notice: Option<&(UserId, usize, u32)>, mut buffer: Option<&mut [u8; 32768]>) -> (usize, bool) {
    let now = now_s();
    let minutes = |t: u32| (t != 0).then(|| (now.saturating_sub(t) / 60).min(u32::from(u16::MAX)) as u16);
    let my_instance = s.my_instance();
    let mut cards: Vec<Card<'_>, ONLINE_MAX> = Vec::new();
    for fr in &s.friends {
        let world = (!fr.world.is_empty()).then(|| s.world(&fr.world)).flatten();
        // ワールド名 → (分からなければ) インスタンスの種類と一言
        let (place, note) = match world {
            Some(w) => (w.name.as_str(), fr.note.as_str()),
            None => (fr.place.label(), fr.note.as_str()),
        };
        let _ = cards.push(Card {
            name: &fr.name,
            status: fr.status,
            in_game: fr.in_game,
            place,
            note,
            icon: None,
            instance: fr.instance,
            users: s.users_of(fr.instance),
            since_min: if fr.in_game { minutes(fr.moved_at) } else { None },
            with_me: fr.instance != 0 && fr.instance == my_instance,
            fresh: fr.online_at != 0 && now.saturating_sub(fr.online_at) < FRESH_SECS,
            world_icon: None,
        });
    }
    // 見出しの左: 自分の居場所 (分からない / ゲームの外は空)
    let (_, my_world, my_place) = api::parse_location(&s.my_location);
    let me_world = match my_world {
        Some(id) => s.world_name(id).unwrap_or(my_place.label()),
        None => my_place.label(),
    };
    let head = Head {
        clock: clock_now(),
        synced: None,
        last_login_min: unix_now().filter(|_| s.my_last_login != 0).map(|t| t.saturating_sub(s.my_last_login) / 60),
        online: s.friends.len(),
        favorites: s.favorites.ids.len(),
        link: s.link,
        me: MePlace {
            world: me_world,
            users: s.users_of(my_instance),
            since_min: if my_world.is_some() { minutes(s.my_moved_at) } else { None },
            instance: my_instance,
        },
    };
    let offline = s.friends.is_empty();
    let page = clean::begin_grid(f, LAYOUT, &head, &cards, page, s.offline.iter().any(|o| s.favorites.ids.contains(&o.id)));
    let mut avatar = [0; ICON_SIZE * ICON_SIZE];
    let mut background = [0; ICON_SIZE * ICON_SIZE];
    if offline {
        for (i, o) in s.offline.iter().filter(|o| s.favorites.ids.contains(&o.id)).enumerate() {
            let icon = icons.index_hash(o.icon).and_then(|idx| icons.load(sd, idx, &mut avatar));
            let card = Card {
                name: &o.name,
                status: api::UserStatus::Offline,
                icon: icon.map(|px| IconRef { size: ICON_SIZE as u16, px }),
                since_min: minutes(o.at),
                ..Default::default()
            };
            clean::draw_offline_cell(f, i, &card);
        }
        return (0, false);
    }
    let index = |url: &str| api::icon_request(url).and_then(|r| icons.index(&r.key));
    let mut avatars = 0;
    let mut thumbs = 0;
    let moving = notice.is_some_and(|(_, _, ms)| !clean::popup_stationary(*ms));
    let mut shown = false;
    let mut draw = |i: usize, popup: Option<(usize, u32)>| {
        let fr = &s.friends[i];
        let mut card = cards[i];
        let tile = if popup.is_some() { clean::GRID6_PER_PAGE } else { i % clean::GRID6_PER_PAGE };
        let mut load = |idx, world, out: &mut [u16; 1600]| {
            if let Some(buf) = buffer.as_deref_mut() {
                clean::popup_image(buf, tile, world, idx, out, |dest| {
                    icons.load(sd, idx, dest).is_some()
                }).is_some()
            } else { icons.load(sd, idx, out).is_some() }
        };
        if let Some(idx) = popup.map(|(slot, _)| slot).or_else(|| index(&fr.icon))
            && load(idx, false, &mut avatar)
        {
            card.icon = Some(IconRef { size: ICON_SIZE as u16, px: &avatar });
            avatars += 1;
        }
        if let Some(idx) = s.world(&fr.world).and_then(|w| index(&w.thumb))
            && load(idx, true, &mut background)
        {
            card.world_icon = Some(IconRef { size: ICON_SIZE as u16, px: &background });
            thumbs += 1;
        }
        if let Some((_, ms)) = popup {
            if card.icon.is_some() {
                clean::draw_login_popup(f, &card, NoticeKind::Online, ms);
                shown = true;
            }
        } else {
            clean::draw_grid6_cell(f, i % clean::GRID6_PER_PAGE, &card, true, moving);
        }
    };
    let first = page * clean::GRID6_PER_PAGE;
    for i in first..cards.len().min(first + clean::GRID6_PER_PAGE) {
        draw(i, None);
    }
    if let Some((id, slot, ms)) = notice
        && let Some(i) = s.friends.iter().position(|fr| fr.id == *id)
    {
        draw(i, Some((*slot, *ms)));
    } else {
        let timed = cards.iter().skip(first).take(clean::GRID6_PER_PAGE).filter(|c| c.since_min.is_some()).count();
        trace!("draw page={} avatars={} backgrounds={} timers={}", page + 1, avatars, thumbs, timed);
    }
    (page, shown)
}

// ============================================================
// ボタン (S12 以降の基板の GP7)
// ============================================================

#[cfg(feature = "board-s12")]
async fn button_loop(button: &mut embassy_rp::gpio::Input<'_>, shared: &RefCell<Shared>) -> End {
    loop {
        button.wait_for_low().await;
        Timer::after_millis(30).await;
        if button.is_high() {
            continue; // チャタリング
        }
        match with_timeout(LONG_PRESS, button.wait_for_high()).await {
            Ok(()) => {
                let mut s = shared.borrow_mut();
                s.next_page = true;
            }
            Err(_) => return End::Logout,
        }
    }
}
