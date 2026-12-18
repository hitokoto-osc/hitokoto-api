//! One foreground query. On platforms without a safe interruptible TTY
//! path use passive evidence only, never a detached stdin reader.

use super::artwork::Image;
use super::capabilities::Identity;

#[cfg(any(unix, test))]
pub(super) const LIMIT: usize = 4096;

#[cfg(unix)]
pub(super) fn query(identity: Option<Identity>) -> Option<Image> {
    let id = rand::random_range(1..=u32::MAX);
    let request = format!(
        concat!(
            "\x1b_Gi={},s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\",
            "\x1b]1337;Capabilities\x1b\\",
            "\x1b[>0q\x1b[16t\x1b[c"
        ),
        id
    );
    let response = super::tty::exchange(request.as_bytes())?;
    select(&response, id, identity)
}

#[cfg(not(unix))]
pub(super) fn query(_: Option<Identity>) -> Option<Image> {
    None
}

#[cfg(any(unix, test))]
fn identify(version: &str) -> Option<Identity> {
    let lower = version.to_ascii_lowercase();
    let (name, _) = lower.split_once(['(', ' '])?;
    match name {
        "kitty" => Some(Identity::Kitty),
        "ghostty" => Some(Identity::Ghostty),
        "wezterm" => Some(Identity::WezTerm),
        "iterm2" => Some(Identity::ITerm),
        "foot" => Some(Identity::Foot),
        "xterm" => Some(Identity::Xterm),
        "windowsterminal" => Some(Identity::Windows),
        _ => None,
    }
}

#[cfg(any(unix, test))]
fn select(bytes: &[u8], id: u32, mut identity: Option<Identity>) -> Option<Image> {
    if bytes.len() > LIMIT || !bytes.is_ascii() {
        return None;
    }
    let mut input = std::str::from_utf8(bytes).ok()?;
    let mut kitty = false;
    let mut inline = false;
    let mut measured = false;
    let mut version = false;
    // DA1 is the fence. Reject partial replies, unexpected text and
    // conflicting hints instead of searching arbitrary input for a match.
    let sixel = loop {
        if let Some(rest) = input.strip_prefix("\x1b[?") {
            let flags = rest.strip_suffix('c')?;
            let mut numbers = flags.split(';').map(|n| n.parse::<u16>().ok());
            numbers.next()??;
            let mut supported = false;
            for n in numbers {
                supported |= n? == 4;
            }
            break supported;
        } else if let Some(rest) = input.strip_prefix("\x1b_Gi=") {
            let (packet, next) = rest.split_once("\x1b\\")?;
            let (reply, status) = packet.split_once(';')?;
            if reply.parse::<u32>().ok()? != id {
                return None;
            }
            kitty = status == "OK";
            input = next;
        } else if let Some(rest) = input.strip_prefix("\x1b]1337;Capabilities=") {
            let end = rest.find(['\x07', '\x1b'])?;
            let (features, terminator) = rest.split_at(end);
            let next = terminator
                .strip_prefix('\x07')
                .or_else(|| terminator.strip_prefix("\x1b\\"))?;
            inline = features.contains('F');
            input = next;
        } else if let Some(rest) = input.strip_prefix("\x1bP>|") {
            let (name, next) = rest.split_once("\x1b\\")?;
            let reported = identify(name)?;
            if version || identity.is_some_and(|known| known != reported) {
                return None;
            }
            version = true;
            identity = Some(reported);
            input = next;
        } else {
            let rest = input.strip_prefix("\x1b[6;")?;
            let (dimensions, next) = rest.split_once('t')?;
            let (height, width) = dimensions.split_once(';')?;
            measured = height.parse::<u16>().ok()? >= 16 && width.parse::<u16>().ok()? >= 8;
            input = next;
        }
    };
    if kitty
        && matches!(
            identity,
            None | Some(Identity::Kitty | Identity::Ghostty | Identity::WezTerm)
        )
    {
        Some(Image::Kitty)
    } else if inline && version && identity == Some(Identity::ITerm) {
        Some(Image::Inline)
    } else if sixel
        && measured
        && matches!(
            identity,
            Some(Identity::Foot | Identity::Xterm | Identity::Windows)
        )
    {
        Some(Image::Sixel)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{Identity, Image};

    #[test]
    fn requires_correlated_complete_responses() {
        let ok = b"\x1b_Gi=42;OK\x1b\\\x1b[?1;4c";
        assert_eq!(super::select(ok, 42, None), Some(Image::Kitty));
        assert_eq!(super::select(ok, 43, None), None);
        assert_eq!(super::select(&ok[..ok.len() - 1], 42, None), None);
        assert_eq!(
            super::select(b"\x1b]1337;Capabilities=F\x07\x1b[?1c", 1, None),
            None
        );
        let inline = b"\x1b]1337;Capabilities=F\x1b\\\x1bP>|iTerm2(3.5)\x1b\\\x1b[?1c";
        assert_eq!(super::select(inline, 1, None), Some(Image::Inline));
        assert_eq!(super::select(inline, 1, Some(Identity::Kitty)), None);
    }

    #[test]
    fn requires_pixel_room_and_a_distinct_sixel_flag() {
        for (dims, flags, result) in [
            ("16;8", "1;4;22", Some(Image::Sixel)),
            ("15;8", "1;4", None),
            ("20;7", "1;4", None),
            ("20;10", "1;44;14", None),
        ] {
            let reply = format!("\x1b[6;{dims}t\x1b[?{flags}c");
            assert_eq!(
                super::select(reply.as_bytes(), 1, Some(Identity::Foot)),
                result
            );
            assert_eq!(super::select(reply.as_bytes(), 1, None), None);
        }
    }
}
