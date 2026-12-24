//! The two boards share a repository, but never an update channel.
use core::fmt::Write;
use heapless::String;

pub const REPO: &str = "fnc765/aki300yenLCD-raspico2w";
pub const MANIFEST_NAME: &str = "manifest.json";

/// Legacy releases do not carry a board tag. Missing tags are never valid on S18.
pub fn matches_board(s18: bool, board: Option<&str>) -> bool {
    matches!((s18, board), (true, Some("s18")) | (false, None))
}

pub fn set_manifest_url<const N: usize>(out: &mut String<N>, s18: bool) -> core::fmt::Result {
    out.clear();
    if s18 {
        write!(out, "https://raw.githubusercontent.com/{REPO}/s18-ota/{MANIFEST_NAME}")
    } else {
        write!(out, "https://github.com/{REPO}/releases/latest/download/{MANIFEST_NAME}")
    }
}

/// Version comes from a parsed numeric Version, never a URL from the network.
pub fn set_asset_url<const N: usize>(
    out: &mut String<N>, s18: bool, version: impl core::fmt::Display, name: &str,
) -> core::fmt::Result {
    out.clear();
    if s18 {
        write!(out, "https://github.com/{REPO}/releases/download/v{version}/{name}")
    } else {
        write!(out, "https://github.com/{REPO}/releases/latest/download/{name}")
    }
}
