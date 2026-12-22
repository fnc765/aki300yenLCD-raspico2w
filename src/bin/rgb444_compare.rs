//! USB diagnostics: RGB565 vs RGB444 on legacy boards, RGB565 pin test on S12+.
//! Generate the exact scan words with `python scripts/make-rgb444-test.py` first.
//! No Wi-Fi, OTA or SD writes. Optional `lcd-rgb565-pins` releases GP7 and GP19;
//! generate its data with `python scripts/make-rgb444-test.py --rgb565-pins`.

#![no_std]
#![no_main]

#[cfg(feature = "tbyb")]
compile_error!(
    "rgb444_compare embeds its own unbought TBYB image; omit the production tbyb feature"
);

use embassy_executor::Spawner;
use embassy_rp::bind_interrupts;
use embassy_rp::gpio::{Input, Level, Output, Pull};
use embassy_rp::peripherals::*;
use embassy_rp::pio::InterruptHandler;
use embassy_rp::usb::{Driver as UsbDriver, InterruptHandler as UsbInterruptHandler};
use embassy_time::{Duration, Timer};
use pico2w_300yen_lcd::lcd::display::{BACK_SIZE, Display, FrameIrqHandler};
use pico2w_300yen_lcd::usb_reset::{LogClass, ResetUsbDevice, build_logged_usb_device};
use {defmt_rtt as _, panic_probe as _};

// Always TBYB, never explicitly bought: `picotool load -x` starts the diagnostic
// for this boot only. A normal reboot selects the existing non-TBYB application.
// Version 0.0 alone is NOT sufficient: a non-TBYB downgrade erases the other
// A/B partition's first sector during FLASH_UPDATE boot (RP2350 section 5.1.16).
#[unsafe(link_section = ".start_block")]
#[used]
pub static IMAGE_DEF: embassy_rp::block::Block<3> = {
    use embassy_rp::block::*;
    Block::new([
        item_generic_1bs(
            IMAGE_TYPE_EXE
                | IMAGE_TYPE_EXE_CHIP_RP2350
                | IMAGE_TYPE_EXE_CPU_ARM
                | IMAGE_TYPE_EXE_TYPE_SECURITY_S
                | IMAGE_TYPE_TBYB,
            1,
            ITEM_1BS_IMAGE_TYPE,
        ),
        item_generic_1bs(0, 2, ITEM_1BS_VERSION),
        0,
    ])
};

#[unsafe(link_section = ".bi_entries")]
#[used]
pub static PICOTOOL_ENTRIES: [embassy_rp::binary_info::EntryAddr; 2] = [
    embassy_rp::binary_info::rp_cargo_bin_name!(),
    embassy_rp::binary_info::rp_program_build_attribute!(),
];

bind_interrupts!(struct Irqs {
    PIO0_IRQ_0 => InterruptHandler<PIO0>;
    DMA_IRQ_1 => FrameIrqHandler;
    USBCTRL_IRQ => UsbInterruptHandler<USB>;
});

#[embassy_executor::task]
async fn usb_task(mut device: ResetUsbDevice, class: LogClass) -> ! {
    static LOGGER: embassy_usb_logger::UsbLogger<2048, embassy_usb_logger::DummyHandler> =
        embassy_usb_logger::UsbLogger::new();
    unsafe {
        let _ = log::set_logger_racy(&LOGGER);
        log::set_max_level_racy(log::LevelFilter::Info);
    }
    embassy_futures::join::join(device.run(), LOGGER.create_future_from_class(class)).await;
    core::future::pending().await
}

struct TestFrame {
    name: &'static str,
    seconds: u64,
    words: &'static [u8; BACK_SIZE * 4],
}

macro_rules! frame {
    ($name:literal, $seconds:literal) => {
        TestFrame {
            name: $name,
            seconds: $seconds,
            words: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/target/",
                frame_directory!(),
                "/",
                $name,
                ".bin"
            )),
        }
    };
}

#[cfg(not(feature = "board-s12"))]
macro_rules! frame_directory {
    () => {
        "rgb444-test"
    };
}

#[cfg(feature = "board-s12")]
macro_rules! frame_directory {
    () => {
        "rgb565-pins"
    };
}

#[cfg(not(feature = "board-s12"))]
const TEST_NAME: &str = "RGB444_COMPARE";
#[cfg(feature = "board-s12")]
const TEST_NAME: &str = "RGB565_PINS";

#[cfg(not(feature = "board-s12"))]
static FRAMES: &[TestFrame] = &[
    frame!("01-ramps", 8),
    frame!("02-tones", 8),
    frame!("03-sunset", 8),
    frame!("04-clouds", 8),
    frame!("05-bokeh", 8),
    frame!("06-full-565", 5),
    frame!("07-full-444-gnd", 5),
    frame!("08-full-444-replicated", 5),
];

#[cfg(feature = "board-s12")]
static FRAMES: &[TestFrame] = &[
    frame!("01-ramps", 8),
    frame!("02-tones", 8),
    frame!("03-sunset", 8),
];

fn check_display_pins() {
    use embassy_rp::pac;
    let mut rgb_outputs = 0;
    for pin in 2..=19 {
        let io = pac::IO_BANK0.gpio(pin);
        if cfg!(feature = "board-s12") && (pin == 7 || pin == 19) {
            assert_eq!(io.ctrl().read().funcsel(), 5); // SIO
            assert!(!io.status().read().oetopad());
            assert!(pac::PADS_BANK0.gpio(pin).read().pue());
            assert!(!pac::PADS_BANK0.gpio(pin).read().pde());
        } else {
            assert_eq!(io.ctrl().read().funcsel(), 6); // PIO0
            assert!(io.status().read().oetopad());
            rgb_outputs += 1;
        }
    }
    for pin in 20..=22 {
        assert_eq!(pac::IO_BANK0.gpio(pin).ctrl().read().funcsel(), 6);
        assert!(pac::IO_BANK0.gpio(pin).status().read().oetopad());
    }
    assert_eq!(
        rgb_outputs,
        if cfg!(feature = "board-s12") { 16 } else { 18 }
    );
    #[cfg(not(feature = "board-s12"))]
    log::info!("RGB444_COMPARE rgb_outputs=18 sync_outputs=3");
    #[cfg(feature = "board-s12")]
    log::info!(
        "RGB565_PINS rgb_outputs=16 sync_outputs=3 gp7_func=5 gp7_oe=0 gp19_func=5 gp19_oe=0 pull=up"
    );
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());
    let mut watchdog = embassy_rp::watchdog::Watchdog::new(p.WATCHDOG);
    watchdog.start(Duration::from_secs(8));
    // Keep SD deselected and idle. MISO is GP0 on legacy boards and GP19 on S12+.
    let _sd_outputs = (
        Output::new(p.PIN_26, Level::High),
        Output::new(p.PIN_27, Level::High),
        Output::new(p.PIN_28, Level::Low),
    );
    let _miso = Input::new(pico2w_300yen_lcd::sd_miso_pin!(p), Pull::Up);
    #[cfg(feature = "board-s12")]
    let _button = Input::new(p.PIN_7, Pull::Up);
    let mut display = Display::new(pico2w_300yen_lcd::display_pins!(p));
    display.start(Irqs);
    let (usb, class) = build_logged_usb_device(UsbDriver::new(p.USB, Irqs), TEST_NAME);
    spawner.spawn(usb_task(usb, class)).unwrap();

    let mut previous_scan = Display::frame_count();
    loop {
        for (index, frame) in FRAMES.iter().enumerate() {
            display.present_test_scan_words(frame.words).await;
            for second in 0..frame.seconds {
                log::info!(
                    "{} page={}/{} name={} second={} lcd_frames={}",
                    TEST_NAME,
                    index + 1,
                    FRAMES.len(),
                    frame.name,
                    second,
                    Display::frame_count()
                );
                check_display_pins();
                for _ in 0..4 {
                    Timer::after_millis(250).await;
                    let current_scan = Display::frame_count();
                    // Feed only while the main loop AND real LCD frame IRQs progress.
                    if current_scan != previous_scan {
                        watchdog.feed();
                        previous_scan = current_scan;
                    }
                }
            }
        }
    }
}
