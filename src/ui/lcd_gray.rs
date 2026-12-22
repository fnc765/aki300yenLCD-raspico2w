//! Fixed diagnostic pixels shared by the RAM program and ui-sim.
use super::{PIXELS, canvas::Canvas, color};

pub const GRAY: u16 = color::rgb(128, 128, 128);

pub fn render(pixels: &mut [u16], phase_reset: bool) {
    assert_eq!(pixels.len(), PIXELS);
    pixels.fill(GRAY);
    let mut canvas = Canvas::new(pixels);
    canvas.fill_rect(0, 0, 400, 12, color::palette::BLACK);
    canvas.fill_rect(0, 84, 400, 12, color::palette::BLACK);
    canvas.small(
        if phase_reset {
            "B PHASE RESET - GRAY HOLD"
        } else {
            "A BASELINE - GRAY HOLD"
        },
        6,
        1,
        color::palette::WHITE,
    );
    canvas.small(
        "400x96  NO UPDATES  NO SD/WIFI",
        6,
        85,
        color::palette::WHITE,
    );
}
