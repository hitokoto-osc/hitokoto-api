use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest as _, Sha256};

use super::{Depth, Image, MASK, SIXEL};

#[test]
fn static_payloads_match_the_reviewed_logo() {
    let png = include_bytes!("../../../../img/logo.png");
    for (bytes, hash) in [
        (
            png.as_slice(),
            "b3edec9f5a12393892232224d532318aa58fa27c101c1d4c5b59135efa549817",
        ),
        (
            SIXEL.as_bytes(),
            "096d32c95eea0ee051a259507868ea5d7bf4c5712d712b8d2dd6af73ea54533d",
        ),
        (
            MASK.as_slice(),
            "f71b9f21eb5b5c33645c263804454f87d9cc67f59eccb75872a838f643181bd1",
        ),
    ] {
        assert_eq!(
            Sha256::digest(bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            hash
        );
    }
    assert!(MASK.iter().all(|&v| v <= 2));
    let mut kitty = String::new();
    super::kitty(&mut kitty);
    let chunks: Vec<_> = kitty.split_terminator("\x1b\\").collect();
    let mut encoded = String::new();
    assert_eq!(chunks.len(), 3);
    for (packet, expected) in chunks.iter().zip([
        "\x1b_Ga=T,f=100,c=16,r=8,C=1,q=2,m=1",
        "\x1b_Gq=2,m=1",
        "\x1b_Gq=2,m=0",
    ]) {
        let (header, data) = packet.split_once(';').unwrap();
        assert_eq!(header, expected);
        assert!(data.len() <= 4096);
        encoded.push_str(data);
    }
    assert_eq!(STANDARD.decode(encoded).unwrap(), png);
    let mut inline = String::new();
    super::overlay(&mut inline, Image::Inline);
    let payload = inline
        .split_once(':')
        .unwrap()
        .1
        .strip_suffix("\x07\x1b8")
        .unwrap();
    assert_eq!(STANDARD.decode(payload).unwrap(), png);
    let mut sixel = String::new();
    super::overlay(&mut sixel, Image::Sixel);
    assert!(sixel.starts_with("\x1b7\x1b[8A\r\x1bP"));
    assert!(sixel.ends_with("\x1b\\\x1b8"));
}

#[test]
fn single_purple_at_every_depth() {
    for (depth, purple) in [
        (Depth::TrueColor, ";2;137;33;255"),
        (Depth::Indexed, ";5;93"),
        (Depth::Basic, "95"),
    ] {
        let mut frame = String::new();
        for row in 0..8 {
            super::blocks(&mut frame, row, depth);
        }
        assert!(frame.contains(purple));
        assert_eq!(
            frame
                .chars()
                .filter(|ch| matches!(ch, '▀' | '▄' | ' '))
                .count(),
            128
        );
    }
}
