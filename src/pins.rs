//! ピン定義
//!
//! LTA042B010F (400x96 RGB666 TFT LCD) の接続ピン割り当て
//!
//! # S18 キャリアのピン割り当て (RGB565、色16本 + 同期3本)
//!
//! LCD ピンは J1 端子番号。GP 番号と Pico の物理端子番号は異なる。
//! B0 は B5、R0 は R5 と基板上で接続済み。GP7/GP19 は LCD に接続しない。
//! PIO の走査ワードは従来どおり18ビットで、2本のパッドだけ出力から外す。
//! 全配線と電源は `docs/s18-wiring.md` を参照。
//!
//! | GPIO | 用途 | LCD ピン |
//! |------|------|---------|
//! | GP0  | I2C0 SDA 用 (LCD/SDは使用しない) | - |
//! | GP1  | I2C0 SCL 用 (LCD/SDは使用しない) | - |
//! | GP2  | B5 + B0 (青 MSB を LSB へ複製) | Pin 8 + 13 |
//! | GP3  | B4 | Pin 9 |
//! | GP4  | B3 | Pin 10 |
//! | GP5  | B2 | Pin 11 |
//! | GP6  | B1 | Pin 12 |
//! | GP7  | アクティブLowボタン用 (LCDは使用しない) | - |
//! | GP8  | G5 (緑 MSB) | Pin 15 |
//! | GP9  | G4 | Pin 16 |
//! | GP10 | G3 | Pin 17 |
//! | GP11 | G2 | Pin 18 |
//! | GP12 | G1 | Pin 19 |
//! | GP13 | G0 (緑 LSB) | Pin 20 |
//! | GP14 | R5 + R0 (赤 MSB を LSB へ複製) | Pin 22 + 27 |
//! | GP15 | R4 | Pin 23 |
//! | GP16 | R3 | Pin 24 |
//! | GP17 | R2 | Pin 25 |
//! | GP18 | R1 | Pin 26 |
//! | GP19 | SD DAT0/MISO (SIO入力・プルアップ) | - |
//! | GP20 | NCLK (ドットクロック) | Pin 2 |
//! | GP21 | HSYNC (水平同期) | Pin 4 |
//! | GP22 | VSYNC (垂直同期) | Pin 5 |

/// RGB データのベース GPIO (GP2)
pub const RGB_BASE_PIN: u8 = 2;

/// S18 で実際に駆動する色データのピン数 (B 5本 + G 6本 + R 5本)
pub const RGB_PIN_COUNT: u8 = 16;

/// PIO OUT の連続範囲。配線を詰めず GP2..GP19 の18ビットを維持する。
pub const RGB_PIO_PIN_COUNT: u8 = 18;

/// NCLK (ドットクロック) の GPIO (GP20)
pub const NCLK_PIN: u8 = 20;

/// HSYNC (水平同期) の GPIO (GP21)
pub const HSYNC_PIN: u8 = 21;

/// VSYNC (垂直同期) の GPIO (GP22)
pub const VSYNC_PIN: u8 = 22;

/// S18 SD SPI: DAT0 moved from GP0 to GP19; physical Pico pin 25.
pub const SD_MISO_PIN: u8 = 19;
pub const SD_CS_PIN: u8 = 26;
pub const SD_MOSI_PIN: u8 = 27;
pub const SD_CLK_PIN: u8 = 28;
