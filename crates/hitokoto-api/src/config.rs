mod settings;
mod source;

pub(crate) use settings::{Config, Sentences};
pub use source::ConfigError;
pub(crate) use source::load;
