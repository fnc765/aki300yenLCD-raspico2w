//! The renewal path makes two TLS handshakes, with no HTTP or login data.
use super::*;
use embedded_nal_async::{AddrType, Dns, TcpConnect};
use embedded_tls::{Aes128GcmSha256, Certificate, TlsConnection, TlsContext};
use pico2w_300yen_lcd::{
    ab_boot,
    ota::slot,
    sdcard::{self, SdVolumeManager},
    ticker::sntp_net,
};
use rand_chacha_03::{ChaCha12Rng, rand_core::SeedableRng};

use vrc_trust::{Cache, Chain, HOSTS, LEN, Pin, ROOT, Renewal, SLOT, seal};

const FILE: &str = "VRCTLS.BIN";
const MARKER: u32 = 0x56524354;

pub fn reboot(force: bool) -> ! {
    let own = slot::find_slots().ok().map(|s| s.own.start_offset());
    boot_trace::clear();
    boot_trace::write_fallback_marker(if force { MARKER } else { 0 });
    if let Some(offset) = own {
        ab_boot::reboot_flash_update(offset, 100);
    }
    supervisor::reset_now()
}
pub fn requested() -> bool {
    boot_trace::read_scratch0() == MARKER
}

fn read(sd: &SdVolumeManager, buf: &mut [u8; LEN], now: u64) -> Option<Cache> {
    let n = sdcard::with_deadline(8000, || sdcard::read_root_file(sd, FILE, buf)).ok()?;
    Cache::load(&buf[..n], now).ok()
}
fn save(sd: &SdVolumeManager, buf: &[u8; LEN]) -> Result<(), &'static str> {
    use embedded_sdmmc::{Mode, VolumeIdx};
    sdcard::with_deadline(12000, || {
        let volume = sd.open_volume(VolumeIdx(0)).map_err(|_| "SD volume")?;
        let root = volume.open_root_dir().map_err(|_| "SD root")?;
        let file = root
            .open_file_in_dir(FILE, Mode::ReadWriteCreateOrTruncate)
            .map_err(|_| "SD create")?;
        file.write(buf).map_err(|_| "SD write")?;
        file.flush().map_err(|_| "SD flush")?;
        file.close().map_err(|_| "SD close")
    })
}
async fn clock(stack: Stack<'_>) -> Option<sntp_net::Sync> {
    let mut b = sntp_net::SntpBuffers::new();
    for host in ["ntp.nict.jp", "pool.ntp.org", "time.cloudflare.com"] {
        if let Ok(Ok(sync)) = with_timeout(
            Duration::from_secs(7),
            sntp_net::query(stack, &mut b, host, Duration::from_secs(4)),
        )
        .await
            && sync.now_unix() >= 1789430400
        {
            return Some(sync);
        }
    }
    None
}

#[inline(never)]
async fn handshake(
    net: &Net<'_>,
    bufs: &mut RestBufs,
    store: &mut [u8],
    host: &'static str,
    now: u64,
) -> Result<Pin, &'static str> {
    let ip = net
        .dns
        .get_host_by_name(host, AddrType::IPv4)
        .await
        .map_err(|_| "DNS")?;
    let socket = net
        .tcp
        .connect(core::net::SocketAddr::new(ip, 443))
        .await
        .map_err(|_| "TCP")?;
    let mut tls =
        TlsConnection::<_, Aes128GcmSha256>::new(socket, &mut bufs.tls_rx, &mut bufs.tls_tx);
    let config = embedded_tls::TlsConfig::new()
        .with_server_name(host)
        .with_ca(Certificate::X509(ROOT));
    let mut seed = [0; 32];
    for part in seed.chunks_exact_mut(4) {
        part.copy_from_slice(&RoscRng.next_u32().to_le_bytes())
    }
    let mut pin = None;
    let provider = Renewal {
        rng: ChaCha12Rng::from_seed(seed),
        verifier: Chain::new(host, now, &mut pin, store),
    };
    tls.open(TlsContext::new(&config, provider))
        .await
        .map_err(|e| {
            trace!("renew {} TLS {:?}", host, e);
            "CA/TLS"
        })?;
    pin.ok_or("missing signature")
}

async fn get(
    net: &Net<'_>,
    rest: &mut RestBufs,
    store: &mut [u8],
    host: &'static str,
    now: u64,
) -> Result<Pin, &'static str> {
    with_timeout(
        CALL_TIMEOUT,
        noinline(handshake(net, rest, store, host, now)),
    )
    .await
    .map_err(|_| "TLS timeout")?
}

#[allow(clippy::too_many_arguments)]
pub async fn prepare(
    stack: Stack<'_>,
    net: &Net<'_>,
    rest: &mut RestBufs,
    sd: &SdVolumeManager,
    buf: &mut [u8; LEN],
    forced: bool,
    display: &mut Display,
) -> Result<(Cache, Instant), &'static str> {
    let sync = noinline(clock(stack)).await.ok_or("NTP")?;
    let now = sync.now_unix() as u64;
    let old = read(sd, buf, now);
    if !forced && let Some(cache) = old {
        trace!(
            "SD certificates verified until={} now={}",
            cache.expiry(),
            now
        );
        return Ok((
            cache,
            sync.at + Duration::from_millis(cache.expiry() * 1000 - sync.unix_millis as u64),
        ));
    }
    trace!("CA renewal start forced={} now={}", forced, now);
    draw_message(
        &mut frame(display),
        TITLE,
        &["TLS certificate update"],
        CYAN,
    );
    display.present().await;
    let api = get(net, rest, &mut buf[4..4 + SLOT], HOSTS[0], now).await?;
    let pipeline = get(net, rest, &mut buf[4 + SLOT..LEN - 4], HOSTS[1], now).await?;
    let cache = Cache([api, pipeline]);
    if !cache.valid(sync.now_unix() as u64) {
        return Err("expired certificate");
    }
    if old == Some(cache) {
        // Transient mismatch. Both fresh handshakes proved possession of the stored keys.
        return Ok((
            cache,
            sync.at + Duration::from_millis(cache.expiry() * 1000 - sync.unix_millis as u64),
        ));
    }
    seal(buf);
    trace!("CA validated both hosts until={}", cache.expiry());
    save(sd, buf)?;
    if read(sd, buf, sync.now_unix() as u64) != Some(cache) {
        return Err("SD readback");
    }
    trace!("SD verified, restarting");
    Timer::after_millis(500).await;
    reboot(false)
}

#[embassy_executor::task]
pub async fn expiry(deadline: Instant) {
    Timer::at(deadline).await;
    reboot(true)
}
