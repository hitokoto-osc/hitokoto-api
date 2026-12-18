//! A single best-effort stderr frame, separate from structured logging.
mod artwork;
mod capabilities;
mod probe;
mod render;
#[cfg(unix)]
mod tty;
mod welcome;

pub(crate) use welcome::Welcome;
