//! Rebuild the terminal logo from the repository's official PNG.
#![forbid(unsafe_code)]

use std::error::Error;
use std::fs;
use std::path::Path;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use icy_sixel::{EncodeOptions, SixelImage};
use image::imageops::FilterType;

// Hand-tuned corners and stroke corrections for the 16 x 16 sample.
const CORRECTIONS: &[(usize, u8)] = &[
    (7, 1),
    (8, 1),
    (21, 1),
    (26, 1),
    (35, 1),
    (44, 1),
    (49, 1),
    (62, 1),
    (64, 1),
    (69, 2),
    (79, 1),
    (80, 1),
    (90, 2),
    (95, 1),
    (96, 1),
    (103, 2),
    (104, 2),
    (111, 1),
    (112, 1),
    (120, 2),
    (127, 1),
    (128, 1),
    (143, 1),
    (144, 1),
    (159, 1),
    (160, 1),
    (166, 1),
    (167, 1),
    (168, 1),
    (169, 1),
    (170, 1),
    (175, 1),
    (176, 1),
    (181, 2),
    (182, 2),
    (183, 2),
    (184, 2),
    (185, 2),
    (186, 2),
    (187, 2),
    (191, 1),
    (193, 1),
    (206, 1),
    (211, 1),
    (220, 1),
    (229, 1),
    (234, 1),
    (247, 1),
    (248, 1),
];

fn main() -> Result<(), Box<dyn Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = root.join("crates/hitokoto-api/assets/banner");
    let raw = fs::read(root.join("img/logo.png"))?;
    let png = STANDARD.encode(&raw);
    assert_eq!(STANDARD.decode(&png)?, raw);
    let logo = image::load_from_memory(&raw)?;
    let small = logo.resize_exact(16, 16, FilterType::Nearest).into_rgba8();
    let mut mask: Vec<u8> = small
        .pixels()
        .map(|p| {
            if p[3] < 110 {
                0
            } else if p[1] > 95 || p[0] > 190 {
                2
            } else {
                1
            }
        })
        .collect();
    for &(offset, color) in CORRECTIONS {
        mask[offset] = color;
    }

    let pixels = logo
        .resize_exact(128, 128, FilterType::Triangle)
        .into_rgba8();
    let rgba: Vec<_> = pixels
        .pixels()
        .flat_map(|p| {
            if p[3] < 128 {
                [0; 4]
            } else if p[1] > 110 {
                [255; 4]
            } else {
                [137, 33, 255, 255]
            }
        })
        .collect();
    let image = SixelImage::from_rgba(rgba, 128, 128);
    let sixel = image.encode_with(&EncodeOptions {
        max_colors: 2,
        ..EncodeOptions::default()
    })?;
    let decoded = SixelImage::decode(sixel.as_bytes())?;
    assert_eq!((decoded.width, decoded.height), (128, 128));
    // SIXEL palette components round to integer percentages.
    assert!(
        decoded
            .pixels
            .iter()
            .zip(&image.pixels)
            .all(|(a, b)| a.abs_diff(*b) <= 3)
    );
    fs::create_dir_all(&output)?;
    for (name, bytes) in [
        ("logo.b64", png.as_bytes()),
        ("logo.sixel", sixel.as_bytes()),
        ("logo.bin", mask.as_slice()),
    ] {
        let path = output.join(name);
        if std::env::args().any(|arg| arg == "--check") {
            assert!(fs::read(&path)? == bytes, "stale asset {name}");
        } else {
            fs::write(&path, bytes)?;
        }
    }
    Ok(())
}
