use vrc_trust::{Cache, LEN, SLOT, seal};

// Public *.vrchat.cloud leaf, GoGetSSL ECC DV SSL CA 2 and Sectigo E46.
// Fixed verification time keeps the tests deterministic after renewal.
const NOW: u64 = 1_797_400_000;
fn fixture() -> [u8; LEN] {
    let chain = include_bytes!("vrchat.chain");
    let mut buf = [0; LEN];
    for slot in buf[4..LEN - 4].chunks_exact_mut(SLOT) {
        slot[..chain.len()].copy_from_slice(chain);
    }
    seal(&mut buf);
    buf
}

#[test]
fn both_hosts_and_validity() {
    let buf = fixture();
    let cache = Cache::load(&buf, NOW).unwrap();
    assert_eq!(cache.0[0], cache.0[1]);
    assert_eq!(cache.expiry(), 1_806_623_999);
    assert!(Cache::load(&buf, cache.0[0].from - 1).is_err());
    assert!(Cache::load(&buf, cache.expiry()).is_err());
    assert!(Cache::load(&buf, cache.expiry() + 1).is_err());
}

#[test]
fn forged_crc_does_not_authorize_a_changed_signature() {
    for base in [4, 4 + SLOT] {
        let mut buf = fixture();
        let size = u16::from_le_bytes([buf[base], buf[base + 1]]) as usize;
        buf[base + 1 + size] ^= 1;
        seal(&mut buf);
        assert!(Cache::load(&buf, NOW).is_err());
    }
}

#[test]
fn rejects_truncation_missing_issuer_and_bad_lengths() {
    let mut buf = fixture();
    assert!(Cache::load(&buf[..LEN - 1], NOW).is_err());
    let size = u16::from_le_bytes([buf[4], buf[5]]) as usize;
    buf[6 + size..4 + SLOT].fill(0);
    seal(&mut buf);
    assert!(Cache::load(&buf, NOW).is_err());
    buf[4..6].fill(255);
    seal(&mut buf);
    assert!(Cache::load(&buf, NOW).is_err());
}
