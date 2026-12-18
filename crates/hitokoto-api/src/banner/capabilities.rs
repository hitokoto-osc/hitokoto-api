use std::env;
use std::io::{self, IsTerminal as _};

use terminal_size::{Height, Width};

use super::artwork::{Depth, Image};
use super::probe;

#[derive(Clone, Copy, Debug)]
pub(super) struct Layout {
    pub(super) columns: usize,
    pub(super) wide: bool,
    pub(super) unicode: bool,
    pub(super) depth: Depth,
    pub(super) image: Image,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Identity {
    Kitty,
    Ghostty,
    WezTerm,
    ITerm,
    Konsole,
    Foot,
    Xterm,
    Windows,
}

type Env<'a> = dyn Fn(&str) -> String + 'a;

pub(super) fn detect() -> Option<Layout> {
    let stderr = io::stderr();
    if !stderr.is_terminal() {
        return None;
    }
    let (Width(cols), Height(rows)) = terminal_size::terminal_size_of(&stderr)?;
    choose(
        cols,
        rows,
        &|name| {
            env::var_os(name)
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        },
        probe::query,
    )
}

fn color(term: &str, program: &str, env: &Env<'_>) -> Depth {
    let hint = env("COLORTERM").to_ascii_lowercase();
    if matches!(hint.as_str(), "truecolor" | "24bit")
        || matches!(term, "xterm-kitty" | "xterm-ghostty" | "foot-direct")
        || matches!(program, "WezTerm" | "iTerm.app")
        || !env("WT_SESSION").is_empty()
    {
        Depth::TrueColor
    } else if term.contains("256color") {
        Depth::Indexed
    } else if !term.is_empty() && term != "unknown" {
        Depth::Basic
    } else {
        Depth::None
    }
}

fn choose(
    cols: u16,
    rows: u16,
    env: &Env<'_>,
    query: impl FnOnce(Option<Identity>) -> Option<Image>,
) -> Option<Layout> {
    let mode = env("HITOKOTO_BANNER");
    let term = env("TERM");
    let ci = env("CI").to_ascii_lowercase();
    if cols < 24
        || rows < 4
        || mode == "off"
        || !matches!(ci.as_str(), "" | "false" | "0" | "no")
        || ["GITHUB_ACTIONS", "GITLAB_CI", "TF_BUILD", "BUILDKITE"]
            .iter()
            .any(|k| env(k).eq_ignore_ascii_case("true"))
    {
        return None;
    }
    let program = env("TERM_PROGRAM");
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .map(|k| env(k))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let unicode = cfg!(windows) || locale.contains("utf-8") || locale.contains("utf8");
    let wide = cols >= 80 && rows >= 14;
    let mut layout = Layout {
        columns: usize::from(cols) - 1,
        wide,
        unicode,
        depth: Depth::None,
        image: Image::None,
    };
    if !wide
        || !unicode
        || !matches!(mode.as_str(), "" | "auto" | "halfblock")
        || !env("NO_COLOR").is_empty()
        || term == "dumb"
    {
        return Some(layout);
    }
    layout.depth = color(&term, &program, env);
    if layout.depth == Depth::None {
        return Some(layout);
    }
    layout.image = Image::Blocks;
    if mode == "halfblock"
        || term.starts_with("screen")
        || term.starts_with("tmux")
        || [
            "SSH_TTY",
            "SSH_CONNECTION",
            "SSH_CLIENT",
            "TMUX",
            "STY",
            "ZELLIJ",
            "MOSH_IP",
        ]
        .iter()
        .any(|key| !env(key).is_empty())
    {
        return Some(layout);
    }
    let Some((identity, passive)) = identify(&term, &program, env) else {
        return Some(layout);
    };
    if let Some(image) = passive.or_else(|| query(identity)) {
        layout.image = image;
    }
    Some(layout)
}

// None means conflicting/inherited identity or an unsupported terminal. An
// unknown direct xterm-like endpoint may still be queried on a foreground TTY.
fn identify(term: &str, program: &str, env: &Env<'_>) -> Option<(Option<Identity>, Option<Image>)> {
    let mut identity = match program {
        "" => None,
        "ghostty" => Some(Identity::Ghostty),
        "kitty" => Some(Identity::Kitty),
        "WezTerm" => Some(Identity::WezTerm),
        "iTerm.app" => Some(Identity::ITerm),
        "konsole" => Some(Identity::Konsole),
        _ => return None,
    };
    for (present, candidate) in [
        (
            term == "xterm-kitty" || !env("KITTY_WINDOW_ID").is_empty(),
            Identity::Kitty,
        ),
        (
            term == "xterm-ghostty" || !env("GHOSTTY_RESOURCES_DIR").is_empty(),
            Identity::Ghostty,
        ),
        (!env("WEZTERM_PANE").is_empty(), Identity::WezTerm),
        (!env("ITERM_SESSION_ID").is_empty(), Identity::ITerm),
        (
            !env("KONSOLE_VERSION").is_empty() || !env("KONSOLE_DBUS_SESSION").is_empty(),
            Identity::Konsole,
        ),
        (matches!(term, "foot" | "foot-direct"), Identity::Foot),
        (!env("XTERM_VERSION").is_empty(), Identity::Xterm),
        (!env("WT_SESSION").is_empty(), Identity::Windows),
    ] {
        if present {
            if identity.is_some_and(|id| id != candidate) {
                return None;
            }
            identity = Some(candidate);
        }
    }
    let passive = match identity {
        Some(Identity::Kitty)
            if term == "xterm-kitty"
                && env("KITTY_WINDOW_ID").parse::<u32>().is_ok_and(|id| id > 0) =>
        {
            Some(Image::Kitty)
        }
        Some(Identity::Ghostty) if term == "xterm-ghostty" && program == "ghostty" => {
            Some(Image::Kitty)
        }
        Some(Identity::WezTerm)
            if program == "WezTerm" && env("WEZTERM_PANE").parse::<u32>().is_ok() =>
        {
            Some(Image::Kitty)
        }
        Some(Identity::ITerm) if program == "iTerm.app" && !env("ITERM_SESSION_ID").is_empty() => {
            Some(Image::Inline)
        }
        // No Konsole version has passed the inline cursor checks yet.
        Some(Identity::Konsole) => return None,
        None if !term.starts_with("xterm") && term != "wezterm" => return None,
        _ => None,
    };
    Some((identity, passive))
}

#[cfg(test)]
#[path = "capabilities_tests.rs"]
mod tests;
