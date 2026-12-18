mod settings;
mod source;

pub(crate) use settings::{Config, Redis, Requests, Sentences, StatsCommand};
pub use source::ConfigError;
pub(crate) use source::load;
