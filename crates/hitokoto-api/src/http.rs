mod debug;
mod error;
mod favicon;
pub(crate) mod management;
mod metrics;
#[cfg(feature = "sentry")]
pub(crate) use metrics::{ROUTE_LABEL, Route};
mod middleware;
#[cfg(feature = "otlp")]
pub(crate) mod telemetry;
pub(crate) use middleware::Traffic;
pub(crate) mod paths;
mod ping;
mod query;
mod response;
mod routes;
mod sentence;
mod status;

pub(crate) use routes::router;
pub(crate) use status::{Sampler, StatusState};
