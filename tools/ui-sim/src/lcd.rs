//! Host tests use the firmware's actual scan-word packing and timing constants.
#[path = "../../../src/lcd/timing.rs"]
#[allow(dead_code)]
pub mod timing;
#[path = "../../../src/lcd/framebuffer.rs"]
pub mod framebuffer;
