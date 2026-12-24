use crate::{channel::*, usb_access::can_disclose};
use heapless::String;

#[test]
fn channel_and_image_are_bound_to_the_selected_board() {
    let mut url = String::<200>::new();
    set_manifest_url(&mut url, true).unwrap();
    assert_eq!(url, format!("https://raw.githubusercontent.com/{REPO}/s18-ota/manifest.json").as_str());
    set_asset_url(&mut url, true, "1.0.0", "ticker.bin").unwrap();
    assert_eq!(url, format!("https://github.com/{REPO}/releases/download/v1.0.0/ticker.bin").as_str());
    set_manifest_url(&mut url, false).unwrap();
    assert_eq!(url, format!("https://github.com/{REPO}/releases/latest/download/manifest.json").as_str());
    set_asset_url(&mut url, false, "1.0.0", "ticker.bin").unwrap();
    assert_eq!(url, format!("https://github.com/{REPO}/releases/latest/download/ticker.bin").as_str());
    assert!(set_manifest_url(&mut String::<8>::new(), true).is_err());
    assert!(set_asset_url(&mut String::<8>::new(), true, "1.0.0", "ticker.bin").is_err());
}

#[test]
fn neither_board_accepts_the_other_manifest() {
    for board in [None, Some("s18"), Some("S18"), Some(""), Some("other")] {
        assert_eq!(matches_board(true, board), board == Some("s18"));
        assert_eq!(matches_board(false, board), board.is_none());
    }
}

#[test]
fn usb_disclosure_requires_active_network_and_visible_settings() {
    for bits in 0..8 {
        assert_eq!(can_disclose(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0,
            "http://192.0.2.1/", "123456"), bits == 7);
    }
    for bad in ["", "12345", "1234567", "abc123"] {
        assert!(!can_disclose(true, true, true, "http://192.0.2.1/", bad));
    }
    assert!(!can_disclose(true, true, true, "", "123456"));
}
