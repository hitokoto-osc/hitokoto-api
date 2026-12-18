use super::{Depth, Identity, Image, Layout};

fn choose(
    cols: u16,
    rows: u16,
    vars: &[(&str, &str)],
    probe: impl FnOnce(Option<Identity>) -> Option<Image>,
) -> Option<Layout> {
    super::choose(
        cols,
        rows,
        &|name| {
            vars.iter()
                .find_map(|(k, v)| (*k == name).then_some(*v))
                .unwrap_or(match name {
                    "TERM" => "xterm-256color",
                    "LANG" => "zh_CN.UTF-8",
                    _ => "",
                })
                .to_owned()
        },
        probe,
    )
}

fn never(_: Option<Identity>) -> Option<Image> {
    panic!("must not read terminal")
}

#[test]
fn gates_precede_all_inference() {
    for pair in [
        ("HITOKOTO_BANNER", "off"),
        ("CI", "1"),
        ("GITHUB_ACTIONS", "true"),
    ] {
        assert!(choose(80, 14, &[pair], never).is_none());
    }
    assert!(choose(23, 14, &[], never).is_none());
    assert!(choose(80, 3, &[], never).is_none());
    for (cols, rows) in [(24, 4), (79, 14), (80, 13)] {
        assert_eq!(choose(cols, rows, &[], never).unwrap().image, Image::None);
    }
    for pair in [
        ("HITOKOTO_BANNER", "plain"),
        ("HITOKOTO_BANNER", "typo"),
        ("NO_COLOR", "0"),
        ("TERM", "dumb"),
    ] {
        assert_eq!(choose(80, 14, &[pair], never).unwrap().depth, Depth::None);
    }
}

#[test]
fn requires_consistent_local_terminal_evidence() {
    for (vars, image) in [
        (
            [("TERM", "xterm-kitty"), ("KITTY_WINDOW_ID", "1")],
            Image::Kitty,
        ),
        (
            [("TERM", "xterm-ghostty"), ("TERM_PROGRAM", "ghostty")],
            Image::Kitty,
        ),
        (
            [("TERM_PROGRAM", "WezTerm"), ("WEZTERM_PANE", "0")],
            Image::Kitty,
        ),
        (
            [("TERM_PROGRAM", "iTerm.app"), ("ITERM_SESSION_ID", "w0")],
            Image::Inline,
        ),
        (
            [("TERM_PROGRAM", "WezTerm"), ("TERM", "xterm-kitty")],
            Image::Blocks,
        ),
        (
            [("TERM_PROGRAM", "iTerm.app"), ("WT_SESSION", "x")],
            Image::Blocks,
        ),
        (
            [("KONSOLE_VERSION", "250401"), ("KONSOLE_DBUS_SESSION", "1")],
            Image::Blocks,
        ),
    ] {
        assert_eq!(choose(80, 14, &vars, never).unwrap().image, image);
    }
    for pair in [
        ("SSH_TTY", "x"),
        ("SSH_CLIENT", "x"),
        ("TMUX", "x"),
        ("STY", "x"),
        ("HITOKOTO_BANNER", "halfblock"),
    ] {
        let vars = [("TERM", "xterm-kitty"), ("KITTY_WINDOW_ID", "1"), pair];
        assert_eq!(choose(80, 14, &vars, never).unwrap().image, Image::Blocks);
    }
}

#[test]
fn one_probe_and_local_fallback() {
    let layout = choose(80, 14, &[("TERM", "foot")], |id| {
        assert_eq!(id, Some(Identity::Foot));
        Some(Image::Sixel)
    })
    .unwrap();
    assert_eq!(layout.image, Image::Sixel);
    assert_eq!(choose(80, 14, &[], |_| None).unwrap().depth, Depth::Indexed);
    assert_eq!(
        choose(80, 14, &[("TERM", "vt100")], never).unwrap().depth,
        Depth::Basic
    );
    assert_eq!(
        choose(80, 14, &[("COLORTERM", "truecolor")], |_| None)
            .unwrap()
            .depth,
        Depth::TrueColor
    );
}
