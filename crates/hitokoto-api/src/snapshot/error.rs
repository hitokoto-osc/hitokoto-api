use std::io;

use hitokoto_bundle_parser::ParseError;
use snafu::Snafu;

use crate::sentence_bundle::LoadError;

/// Keep raw URLs, file names and parser input out of Display and tracing.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub(super)))]
pub enum SyncError {
    #[snafu(display("cannot {operation} ({})", source.kind()))]
    Io {
        operation: &'static str,
        source: io::Error,
    },
    #[snafu(display("cannot acquire exclusive snapshot writer lock"))]
    Lock { source: std::fs::TryLockError },
    #[snafu(display("invalid source or bundle during {stage}"))]
    Source {
        stage: &'static str,
        source: ParseError,
    },
    #[snafu(display("invalid sentence index URL"))]
    Url,
    #[snafu(display("invalid sentence bundle: {source}"))]
    Bundle { source: LoadError },
    #[snafu(display("invalid bundle version"))]
    Version { source: semver::Error },
    #[snafu(display("cannot encode snapshot metadata"))]
    Json { source: serde_json::Error },
    #[snafu(display("file deadline exceeded"))]
    Timeout,
    #[snafu(display("mirrored file exceeds byte limit"))]
    TooLarge,
    #[snafu(display("source predates the last committed release"))]
    Downgrade,
    #[snafu(display("snapshot identity or directory mismatch"))]
    Identity,
    #[snafu(display("conflicting contents for the same release"))]
    Conflict,
    #[snafu(display("invalid six-field sync schedule"))]
    Schedule,
    #[snafu(display("cannot calculate next sync time"))]
    Cron { source: croner::CronError },
    #[snafu(display("snapshot task failed"))]
    Task { source: tokio::task::JoinError },
}

impl SyncError {
    pub(super) fn io_error(&self) -> Option<&io::Error> {
        match self {
            Self::Io { source, .. }
            | Self::Bundle {
                source: LoadError::Metadata { source },
            }
            | Self::Bundle {
                source:
                    LoadError::Parse {
                        source: ParseError::Io { source, .. },
                        ..
                    },
            } => Some(source),
            _ => None,
        }
    }

    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } | Self::Lock { .. } => "storage",
            Self::Source { .. } | Self::Url { .. } => "source",
            Self::Bundle { .. } => "validation",
            Self::Version { .. } | Self::Identity | Self::Conflict => "identity",
            Self::Json { .. } => "metadata",
            Self::Timeout => "timeout",
            Self::TooLarge => "file_limit",
            Self::Downgrade => "downgrade",
            Self::Schedule | Self::Cron { .. } => "schedule",
            Self::Task { .. } => "task",
        }
    }
}
