//! RAM-only fixed-gray LCD test for S18. Never presents again after startup.
//! A: original divider phase behavior. B: reset both divider accumulators at enable.
//! No SD commands, Wi-Fi task, flash writes, or explicit_buy.
#![no_std]
#![no_main]

#[cfg(feature = "tbyb")]
compile_error!("RAM diagnostic has its own unbought image metadata; omit tbyb");

use core::cell::RefCell;
use embassy_executor::Spawner;
use embassy_rp::bind_interrupts;
use embassy_rp::gpio::{Input, Level, Output, Pull};
use embassy_rp::pac;
use embassy_rp::peripherals::*;
use embassy_rp::pio::InterruptHandler;
use embassy_rp::usb::{Driver as UsbDriver, InterruptHandler as UsbInterruptHandler};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_time::{Duration, Timer};
use embassy_usb_logger::ReceiverHandler;
use pico2w_300yen_lcd::lcd::display::{Display, DisplayPins, FrameIrqHandler};
use pico2w_300yen_lcd::ticker::usb_access::AccessRequest;
use pico2w_300yen_lcd::ui::lcd_gray;
use pico2w_300yen_lcd::usb_reset::{LogClass, ResetUsbDevice, build_logged_usb_device};
use {defmt_rtt as _, panic_probe as _};

const PHASE_RESET: bool = cfg!(feature = "lcd-flicker-phase-reset");
const MODE: &str = if PHASE_RESET { "B" } else { "A" };

// Defense in depth: never buy this diagnostic, even if a RAM image is accidentally
// converted later. Host-side ELF checks additionally reject every flash load range.
#[unsafe(link_section = ".start_block")]
#[used]
pub static IMAGE_DEF: embassy_rp::block::Block<3> = {
    use embassy_rp::block::*;
    Block::new([
        item_generic_1bs(IMAGE_TYPE_EXE | IMAGE_TYPE_EXE_CHIP_RP2350
            | IMAGE_TYPE_EXE_CPU_ARM | IMAGE_TYPE_EXE_TYPE_SECURITY_S | IMAGE_TYPE_TBYB,
            1, ITEM_1BS_IMAGE_TYPE),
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

struct StatusHandler {
    requests: Mutex<CriticalSectionRawMutex, RefCell<AccessRequest>>,
}

impl ReceiverHandler for StatusHandler {
    fn new() -> Self {
        Self { requests: Mutex::new(RefCell::new(AccessRequest::new())) }
    }

    async fn handle_data(&self, data: &[u8]) {
        let count = self.requests.lock(|r| r.borrow_mut().receive(data));
        for _ in 0..count {
            log::info!("LCD_GRAY_STATUS mode={} phase_reset={} frames={} dma_errors={:08x} updates=0 ram=true",
                MODE, PHASE_RESET, Display::frame_count(), Display::scan_error_bits());
        }
    }
}

#[embassy_executor::task]
async fn usb_task(mut device: ResetUsbDevice, class: LogClass) -> ! {
    static LOGGER: static_cell::StaticCell<embassy_usb_logger::UsbLogger<2048, StatusHandler>> =
        static_cell::StaticCell::new();
    let logger = LOGGER.init(embassy_usb_logger::UsbLogger::new());
    logger.with_handler(StatusHandler::new());
    unsafe {
        let _ = log::set_logger_racy(&*logger);
        log::set_max_level_racy(log::LevelFilter::Info);
    }
    embassy_futures::join::join(device.run(), logger.create_future_from_class(class)).await;
    core::future::pending().await
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());
    let mut watchdog = embassy_rp::watchdog::Watchdog::new(p.WATCHDOG);
    watchdog.start(Duration::from_secs(8));
    // Keep the S18 SD bus deselected and static; GP19 is never a PIO output.
    let _sd_outputs = (Output::new(p.PIN_26, Level::High),
        Output::new(p.PIN_27, Level::High), Output::new(p.PIN_28, Level::Low));
    let unused_inputs = (Input::new(p.PIN_7, Pull::Up), Input::new(p.PIN_19, Pull::Up));
    let mut display = Display::new(DisplayPins {
        pio0: p.PIO0,
        pin2: p.PIN_2, pin3: p.PIN_3, pin4: p.PIN_4, pin5: p.PIN_5, pin6: p.PIN_6,
        pin8: p.PIN_8, pin9: p.PIN_9, pin10: p.PIN_10, pin11: p.PIN_11,
        pin12: p.PIN_12, pin13: p.PIN_13, pin14: p.PIN_14, pin15: p.PIN_15,
        pin16: p.PIN_16, pin17: p.PIN_17, pin18: p.PIN_18,
        pin20: p.PIN_20, pin21: p.PIN_21, pin22: p.PIN_22,
        dma_ch0: p.DMA_CH0, dma_ch1: p.DMA_CH1, dma_ch2: p.DMA_CH2, dma_ch3: p.DMA_CH3,
    });
    lcd_gray::render(&mut display.back().data, PHASE_RESET);
    display.start_gray_test(Irqs, PHASE_RESET);
    let expected = display.front_fingerprint();
    let (usb, class) = build_logged_usb_device(UsbDriver::new(p.USB, Irqs), "LCD Gray RAM Test");
    spawner.spawn(usb_task(usb, class)).unwrap();
    let mut previous = Display::frame_count();
    let mut seconds = 0u32;
    loop {
        Timer::after_millis(250).await;
        let current = Display::frame_count();
        if current != previous {
            watchdog.feed();
            previous = current;
        }
        seconds = seconds.wrapping_add(1);
        if seconds.is_multiple_of(4) {
            let fingerprint = display.front_fingerprint();
            let stalls = pac::PIO0.fdebug().read().txstall() & 3;
            pac::PIO0.fdebug().write(|w| w.set_txstall(3));
            let errors = Display::scan_error_bits();
            log::info!("LCD_GRAY mode={} frames={} front_crc={:08x} unchanged={} txstall_bits={} dma_errors={:08x} updates=0",
                MODE, current, fingerprint, fingerprint == expected, stalls, errors);
            assert_eq!(fingerprint, expected);
            assert_eq!(errors, 0);
            let _ = (unused_inputs.0.is_high(), unused_inputs.1.is_high());
        }
    }
}
