//! Reconstruct the LCD inputs from the S18 J1 wiring, using real firmware pixels.
use crate::{lcd::framebuffer::rgb666, pins, ui::color};

#[test]
fn s18_keeps_the_18_bit_pio_span_and_original_sync_pins() {
    assert_eq!(pins::RGB_BASE_PIN, 2);
    assert_eq!(pins::RGB_PIO_PIN_COUNT, 18);
    assert_eq!(pins::RGB_PIN_COUNT, 16);
    assert_eq!((pins::NCLK_PIN, pins::HSYNC_PIN, pins::VSYNC_PIN), (20, 21, 22));
}

#[test]
fn s18_sd_bus_uses_gp19_and_reserves_gp0_for_i2c() {
    // S18 final-netlist: SD1.7 -> U1.25, SD1.2/3/5 -> U1.31/32/34.
    assert_eq!((pins::SD_MISO_PIN, pins::SD_CS_PIN, pins::SD_MOSI_PIN, pins::SD_CLK_PIN), (19, 26, 27, 28));
    assert!(![pins::SD_MISO_PIN, pins::SD_CS_PIN, pins::SD_MOSI_PIN, pins::SD_CLK_PIN].contains(&0));
}

fn read_lcd_channel(gpio_levels: u32, msb_to_lsb: [u8; 6]) -> u8 {
    msb_to_lsb.into_iter().fold(0, |channel, gpio| {
        (channel << 1) | ((gpio_levels >> gpio) & 1) as u8
    })
}

#[test]
fn all_rgb565_colors_survive_s18_wiring_without_gp7_or_gp19() {
    // These are the physical J1 connections in B5..B0 / G5..G0 / R5..R0 order.
    let blue = [2, 3, 4, 5, 6, 2];
    let green = [8, 9, 10, 11, 12, 13];
    let red = [14, 15, 16, 17, 18, 14];
    for value in 0..=u16::MAX {
        let expected = color::to_666(value);
        let word = rgb666(expected.0.into(), expected.1.into(), expected.2.into());
        let levels = (word << pins::RGB_BASE_PIN) & !((1 << 7) | (1 << 19));
        // Neither spare pad can affect the LCD, even when used for another signal.
        for spare_levels in [0, 1 << 7, 1 << 19, (1 << 7) | (1 << 19)] {
            let actual = (
                read_lcd_channel(levels | spare_levels, red),
                read_lcd_channel(levels | spare_levels, green),
                read_lcd_channel(levels | spare_levels, blue),
            );
            assert_eq!(actual, expected, "RGB565={value:04x}, spare={spare_levels:x}");
        }
    }
}
