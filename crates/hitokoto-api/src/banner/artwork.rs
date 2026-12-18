//! Pre-generated payloads. Framing is kept separate from the shared PNG.
use std::fmt::Write as _;

use anstyle::{Ansi256Color, AnsiColor, Color, RgbColor, Style};

const PNG: &str = include_str!("../../assets/banner/logo.b64");
const SIXEL: &str = include_str!("../../assets/banner/logo.sixel");
const MASK: &[u8; 256] = include_bytes!("../../assets/banner/logo.bin");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Image {
    Kitty,
    Inline,
    #[cfg_attr(
        not(any(unix, test)),
        expect(dead_code, reason = "Sixel requires a bounded cell-size query")
    )]
    Sixel,
    Blocks,
    None,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Depth {
    TrueColor,
    Indexed,
    Basic,
    None,
}

impl Depth {
    pub(super) fn purple(self) -> Option<Color> {
        match self {
            Self::TrueColor => Some(Color::Rgb(RgbColor(137, 33, 255))),
            Self::Indexed => Some(Color::Ansi256(Ansi256Color(93))),
            Self::Basic => Some(Color::Ansi(AnsiColor::BrightMagenta)),
            Self::None => None,
        }
    }
}

pub(super) fn blocks(output: &mut String, row: usize, depth: Depth) {
    let colors = [
        None,
        depth.purple(),
        Some(Color::Ansi(AnsiColor::BrightWhite)),
    ];
    let mut previous = Style::new();
    for i in row * 32..row * 32 + 16 {
        let (fg, bg, ch) = match (MASK[i], MASK[i + 16]) {
            (0, 0) => (0, 0, ' '),
            (0, d) => (d, 0, '▄'),
            (u, d) => (u, d, '▀'),
        };
        let style = Style::new()
            .fg_color(colors[fg as usize])
            .bg_color(colors[bg as usize]);
        if style != previous {
            write!(output, "{previous:#}{style}").expect("writing to String");
            previous = style;
        }
        output.push(ch);
    }
    write!(output, "{previous:#}").expect("writing to String");
}

fn kitty(output: &mut String) {
    // Emit transmit-and-display explicitly. termwiz 0.23.3 emitted a=Q
    // for this action. Only the first chunk carries placement metadata.
    for (offset, chunk) in PNG.as_bytes().chunks(4096).enumerate() {
        output.push_str("\x1b_G");
        if offset == 0 {
            output.push_str("a=T,f=100,c=16,r=8,C=1,");
        }
        let more = usize::from((offset + 1) * 4096 < PNG.len());
        let data = std::str::from_utf8(chunk).expect("embedded ASCII Base64");
        write!(output, "q=2,m={more};{data}\x1b\\").expect("writing to String");
    }
}

/// Eight rows of space already exist above the current line. Return to the
/// same column even when the protocol advances the cursor after drawing.
pub(super) fn overlay(output: &mut String, image: Image) {
    if matches!(image, Image::None | Image::Blocks) {
        return;
    }
    output.push_str("\x1b7\x1b[8A\r");
    match image {
        Image::Kitty => kitty(output),
        Image::Inline => {
            output.push_str("\x1b]1337;File=inline=1;width=16;height=8;preserveAspectRatio=1;doNotMoveCursor=1:");
            output.push_str(PNG);
            output.push('\x07');
        }
        Image::Sixel => output.push_str(SIXEL),
        Image::None | Image::Blocks => {}
    }
    output.push_str("\x1b8");
}

#[cfg(test)]
#[path = "artwork_tests.rs"]
mod tests;
