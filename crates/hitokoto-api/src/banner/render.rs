use std::fmt::Write as _;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use anstyle::{AnsiColor, Style};
use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

use super::artwork::{self, Depth, Image};
use super::capabilities::Layout;
use super::welcome::Welcome;
use crate::http::paths;
use crate::index::Integrity;

fn local(addr: SocketAddr) -> SocketAddr {
    match addr.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => {
            SocketAddr::from((Ipv4Addr::LOCALHOST, addr.port()))
        }
        IpAddr::V6(ip) if ip.is_unspecified() => {
            SocketAddr::from((Ipv6Addr::LOCALHOST, addr.port()))
        }
        _ => addr,
    }
}

struct Card {
    frame: String,
    layout: Layout,
    row: usize,
    label: Style,
}

impl Card {
    fn begin(&mut self) {
        if self.layout.image == Image::None {
            return;
        }
        if self.layout.image == Image::Blocks && self.row < 8 {
            artwork::blocks(&mut self.frame, self.row, self.layout.depth);
            self.frame.push_str("  ");
        } else {
            self.frame.push_str("                  ");
        }
    }

    fn finish(&mut self) {
        self.frame.push_str("\r\n");
        self.row += 1;
        if self.row == 8 {
            artwork::overlay(&mut self.frame, self.layout.image);
        }
    }

    fn title(&mut self, dev: bool) {
        let mode = if dev { "DEV" } else { "PROD" };
        let version = env!("CARGO_PKG_VERSION");
        let mut badge = Style::new();
        if self.layout.depth != Depth::None {
            let background = if dev {
                AnsiColor::BrightYellow
            } else {
                AnsiColor::BrightGreen
            };
            badge = badge
                .bold()
                .fg_color(Some(AnsiColor::Black.into()))
                .bg_color(Some(background.into()));
        }
        let label = self.label;
        self.begin();
        write!(self.frame, "{label}hitokoto-api{label:#} v{version}").expect("writing to String");
        if "hitokoto-api v".len() + version.len() + mode.len() + 4 > self.layout.columns {
            self.finish();
            self.begin();
        }
        write!(self.frame, "  {badge} {mode} {badge:#}").expect("writing to String");
        self.finish();
    }

    fn field(&mut self, label: &str, value: &str) {
        let indent = if self.layout.image == Image::None {
            0
        } else {
            18
        };
        let width = self.layout.columns - indent;
        let mut value = value;
        self.begin();
        let style = self.label;
        let mut remaining = if self.layout.wide {
            write!(self.frame, "{style}{label:<11}{style:#}").expect("writing to String");
            width - 11
        } else {
            self.frame.push_str(label);
            if value.width() + label.len() + 1 > width {
                self.finish();
                self.begin();
                width
            } else {
                self.frame.push(' ');
                width - label.len() - 1
            }
        };
        // No truncation of addresses, cron expressions or other fields.
        while !value.is_empty() {
            let mut end = 0;
            for ch in value.chars() {
                let columns = ch.width().unwrap_or_default();
                if columns > remaining {
                    break;
                }
                remaining -= columns;
                end += ch.len_utf8();
            }
            if end < value.len()
                && let Some(space) = value[..end].rfind(' ')
                && space > 0
            {
                end = space;
            }
            self.frame.push_str(&value[..end]);
            value = value[end..].trim_start();
            if !value.is_empty() {
                self.finish();
                self.begin();
                remaining = width;
            }
        }
        self.finish();
    }
}

pub(super) fn frame(w: &Welcome, layout: Layout) -> String {
    let label = if layout.depth == Depth::None {
        Style::new()
    } else {
        Style::new().bold().fg_color(layout.depth.purple())
    };
    let mut card = Card {
        frame: String::new(),
        layout,
        row: 0,
        label,
    };
    card.title(w.dev);
    let ms = w.elapsed.as_millis();
    let pid = std::process::id();
    if layout.wide {
        card.field(
            "Ready",
            &format!("{ms} ms  /  PID {pid}  /  Ctrl+C to stop"),
        );
    } else {
        card.field("Ready", &format!("{ms} ms  /  Ctrl+C"));
        card.field("PID", &pid.to_string());
    }
    let compression = if w.compressed {
        "gzip, br, deflate"
    } else {
        "compression off"
    };
    let workers = format!("{} Tokio worker threads", w.workers);
    if layout.wide {
        card.field("Runtime", &format!("{workers}  /  {compression}"));
    } else {
        card.field("Runtime", &workers);
        card.field("HTTP", compression);
    }
    if w.addresses.len() > 1 {
        card.field("Listeners", &w.addresses.len().to_string());
    }
    for (i, &addr) in w.addresses.iter().enumerate() {
        let mut url = format!("http://{addr}");
        if i == 0
            && let Some(api) = &w.api
        {
            let named = format!("{url}  (api: {api})");
            if layout.wide && named.width() + 29 <= layout.columns {
                url = named;
            } else {
                card.field("API", api);
            }
        }
        card.field("Listen", &url);
        let health = format!("http://{}{}", local(addr), paths::PING);
        if layout.wide {
            card.field("Health", &format!("{health}  /  GET {}", paths::STATUS));
        } else {
            card.field("Health", &health);
            card.field("GET", paths::STATUS);
        }
    }
    let integrity = match w.integrity {
        Integrity::Sha256 => "SHA-256 OK",
        Integrity::Partial => "partial SHA-256",
        Integrity::None => "no digest",
    };
    let counts = if layout.unicode {
        format!("{} 句  /  {} 类", w.total, w.categories)
    } else {
        format!("{} sentences  /  {} categories", w.total, w.categories)
    };
    if layout.wide {
        card.field(
            "Bundle",
            &format!("v{}  /  {counts}  /  {integrity}", w.bundle),
        );
    } else {
        card.field("Bundle", &format!("v{} / {integrity}", w.bundle));
        card.field("Count", &counts);
    }
    card.field("Updated", &w.updated);
    card.field("Last sync", &w.last);
    card.field("Next sync", &w.next);
    if layout.wide {
        card.field("Schedule", &format!("{}  (Asia/Shanghai)", w.schedule));
    } else {
        card.field("Schedule", &w.schedule);
        card.field("Zone", "Asia/Shanghai");
    }
    if let Some(quote) = &w.quote {
        write!(card.frame, "\r\n{quote}\r\n").expect("writing to String");
    }
    card.frame
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use unicode_width::UnicodeWidthStr as _;

    use super::{Depth, Image, Integrity, Layout, Welcome};

    #[test]
    fn multiple_listeners_and_narrow_fallback_preserve_every_field() {
        let card = Welcome {
            dev: true,
            elapsed: Duration::from_millis(42),
            workers: 3,
            compressed: false,
            addresses: vec![
                "0.0.0.0:9999".parse().unwrap(),
                "[::]:8080".parse().unwrap(),
            ],
            api: Some("测试实例".repeat(10)),
            bundle: "1.0.0".into(),
            total: 600,
            categories: 10,
            integrity: Integrity::Partial,
            updated: "2026-12-07 22:44:04 +08:00".into(),
            last: "unknown (recovered)".into(),
            next: "2026-12-18 21:30:01 +08:00".into(),
            schedule: "1 */30 * * * *".into(),
            quote: None,
        };
        for columns in [23, 31, 79] {
            let layout = Layout {
                columns,
                wide: columns >= 79,
                unicode: true,
                depth: Depth::None,
                image: Image::None,
            };
            let text = super::frame(&card, layout);
            assert!(text.lines().all(|line| line.width() <= columns));
            assert!(!text.contains('\x1b'));
            let joined = text.replace("\r\n", "");
            for field in [
                "DEV",
                "Ready",
                "PID",
                "Runtime",
                "compression off",
                "Listeners",
                "API",
                "http://0.0.0.0:9999",
                "http://127.0.0.1:9999/ping",
                "http://[::]:8080",
                "http://[::1]:8080/ping",
                "GET /status",
                "Bundle",
                "Updated",
                "Last sync",
                "Next sync",
                "Schedule",
                "Asia/Shanghai",
            ] {
                assert!(joined.contains(field), "missing {field} at {columns}");
            }
            assert!(!text.contains("SHA-256 OK"));
        }
    }
}
