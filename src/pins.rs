//! ピン定義
//!
//! LTA042B010F (400x96 RGB666 TFT LCD) の接続ピン割り当て
//!
//! # 旧配線 (--no-default-features、S11 まで、RGB666)
//!
//! 既定の `board-s12` (S18 を含む) では GP19 が SD DAT0、GP7 がボタン。
//! LCD は GP7 / GP19 を駆動せず、GP2〜6、GP8〜18 の 16 本を使う。
//! GP0 / GP1 は I2C0 用 (`vrc-uart` は GP0 を TX に使用)。
//!
//! | GPIO | 用途 | LCD ピン |
//! |------|------|---------|
//! | GP0  | SD DAT0 (MISO) | - |
//! | GP1  | 未使用 | - |
//! | GP2  | B5 (青 MSB) | Pin 8 |
//! | GP3  | B4 | Pin 9 |
//! | GP4  | B3 | Pin 10 |
//! | GP5  | B2 | Pin 11 |
//! | GP6  | B1 | Pin 12 |
//! | GP7  | B0 (青 LSB) | Pin 13 |
//! | GP8  | G5 (緑 MSB) | Pin 15 |
//! | GP9  | G4 | Pin 16 |
//! | GP10 | G3 | Pin 17 |
//! | GP11 | G2 | Pin 18 |
//! | GP12 | G1 | Pin 19 |
//! | GP13 | G0 (緑 LSB) | Pin 20 |
//! | GP14 | R5 (赤 MSB) | Pin 22 |
//! | GP15 | R4 | Pin 23 |
//! | GP16 | R3 | Pin 24 |
//! | GP17 | R2 | Pin 25 |
//! | GP18 | R1 | Pin 26 |
//! | GP19 | R0 (赤 LSB) | Pin 27 |
//! | GP20 | NCLK (ドットクロック) | Pin 2 |
//! | GP21 | HSYNC (水平同期) | Pin 4 |
//! | GP22 | VSYNC (垂直同期) | Pin 5 |

/// RGB データのベース GPIO (GP2)
pub const RGB_BASE_PIN: u8 = 2;

/// PIO の OUT 幅。S12 以降も走査ワードの B0 / R0 の位置を詰めない。
pub const RGB_PIN_COUNT: u8 = 18;

/// NCLK (ドットクロック) の GPIO (GP20)
pub const NCLK_PIN: u8 = 20;

/// HSYNC (水平同期) の GPIO (GP21)
pub const HSYNC_PIN: u8 = 21;

/// VSYNC (垂直同期) の GPIO (GP22)
pub const VSYNC_PIN: u8 = 22;

/// S18 uses GPIO19 for DAT0. Keep the pin number used by USB diagnostics in sync with SdMisoPin.
pub const fn sd_bus(s12: bool) -> (u8, u8, u8, u8) {
    (if s12 { 19 } else { 0 }, 26, 27, 28)
}

#[cfg(feature = "board-s12")]
pub const SD_MISO_PIN: u8 = sd_bus(true).0;
#[cfg(not(feature = "board-s12"))]
pub const SD_MISO_PIN: u8 = sd_bus(false).0;

/// 基板の SD DAT0 だけを Peripherals から取り出す。型は `sdcard::SdMisoPin`。
#[macro_export]
macro_rules! sd_miso_pin {
    ($p:ident) => {{
        #[cfg(feature = "board-s12")]
        let pin = $p.PIN_19;
        #[cfg(not(feature = "board-s12"))]
        let pin = $p.PIN_0;
        pin
    }};
}

/// 共通 LCD ドライバに渡すリソース。Peripherals を部分ムーブして
/// SD、ボタン、Wi-Fi などのピンを呼び出し元に残す。
#[macro_export]
macro_rules! display_pins {
    ($p:ident) => {
        $crate::lcd::display::DisplayPins {
            pio0: $p.PIO0,
            pin2: $p.PIN_2,
            pin3: $p.PIN_3,
            pin4: $p.PIN_4,
            pin5: $p.PIN_5,
            pin6: $p.PIN_6,
            #[cfg(not(feature = "board-s12"))]
            pin7: $p.PIN_7,
            pin8: $p.PIN_8,
            pin9: $p.PIN_9,
            pin10: $p.PIN_10,
            pin11: $p.PIN_11,
            pin12: $p.PIN_12,
            pin13: $p.PIN_13,
            pin14: $p.PIN_14,
            pin15: $p.PIN_15,
            pin16: $p.PIN_16,
            pin17: $p.PIN_17,
            pin18: $p.PIN_18,
            #[cfg(not(feature = "board-s12"))]
            pin19: $p.PIN_19,
            pin20: $p.PIN_20,
            pin21: $p.PIN_21,
            pin22: $p.PIN_22,
            dma_ch0: $p.DMA_CH0,
            dma_ch1: $p.DMA_CH1,
            dma_ch2: $p.DMA_CH2,
            dma_ch3: $p.DMA_CH3,
        }
    };
}
