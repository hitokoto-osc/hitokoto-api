//! No implicit SDK environment, dotenv or file configuration.
use std::env;

use reqwest::Url;
use sentry::types::Dsn;

const DSN: &str = "HITOKOTO_SENTRY__DSN";
const ENVIRONMENT: &str = "HITOKOTO_SENTRY__ENVIRONMENT";
const SAMPLE_RATE: &str = "HITOKOTO_SENTRY__SAMPLE_RATE";

pub(crate) struct Settings {
    pub(super) project: Project,
    pub(super) environment: Environment,
    pub(super) rate: SampleRate,
}

pub(super) struct Project(Dsn);

impl Project {
    fn parse(raw: &str) -> Option<Self> {
        // URL parsing may silently discard whitespace or normalize path segments.
        if raw.contains(['?', '#', '\\']) || raw.bytes().any(|c| c.is_ascii_control() || c == b' ')
        {
            return None;
        }
        let url = Url::parse(raw).ok()?;
        let dsn = raw.parse::<Dsn>().ok()?;
        if url.scheme() != "https"
            || url.password().is_some()
            || dsn.port() == 0
            || !dsn
                .public_key()
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            || !dsn.project_id().value().bytes().all(|c| c.is_ascii_digit())
        {
            return None;
        }
        Some(Self(dsn))
    }

    pub(super) fn endpoint(&self) -> Url {
        self.0.envelope_api_url()
    }
    pub(super) fn into_dsn(self) -> Dsn {
        self.0
    }
}

#[derive(Clone, Copy)]
pub(super) enum Environment {
    Production,
    Staging,
    Development,
}

impl Environment {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Production => "production",
            Self::Staging => "staging",
            Self::Development => "development",
        }
    }
}

pub(super) struct SampleRate(f32);

impl SampleRate {
    pub(super) fn get(&self) -> f32 {
        self.0
    }
}

impl Settings {
    pub(crate) fn capture() -> Option<Self> {
        let read = |key| {
            env::var_os(key)
                .map(|v| v.into_string().map_err(|_| key))
                .transpose()
        };
        let parse = || {
            let Some(dsn) = read(DSN)? else {
                return Ok(None);
            };
            if dsn.is_empty() {
                return Ok(None);
            }
            Self::parse(
                &dsn,
                read(ENVIRONMENT)?.as_deref(),
                read(SAMPLE_RATE)?.as_deref(),
            )
        };
        parse().unwrap_or_else(|key: &'static str| {
            eprintln!("invalid {key}, Sentry disabled");
            None
        })
    }

    pub(super) fn parse(
        dsn: &str,
        environment: Option<&str>,
        rate: Option<&str>,
    ) -> Result<Option<Self>, &'static str> {
        let project = Project::parse(dsn).ok_or(DSN)?;
        let environment = match environment.unwrap_or("development") {
            "production" => Environment::Production,
            "staging" => Environment::Staging,
            "development" => Environment::Development,
            _ => return Err(ENVIRONMENT),
        };
        let rate = rate
            .unwrap_or("1")
            .parse::<f64>()
            .ok()
            .filter(|n| (0.0..=1.0).contains(n))
            .ok_or(SAMPLE_RATE)?;
        Ok((rate as f32 > 0.0).then_some(Self {
            project,
            environment,
            rate: SampleRate(rate as f32),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::Settings;

    #[test]
    fn fail_closed_and_never_return_input_in_errors() {
        let demo = "https://public@example.invalid/42";
        let default = Settings::parse(demo, None, None).unwrap().unwrap();
        assert_eq!(default.environment.name(), "development");
        assert_eq!(default.rate.get(), 1.);
        assert!(Settings::parse(demo, None, Some("0")).unwrap().is_none());
        for rate in ["NaN", "inf", "-0.1", "1.00001", ""] {
            assert!(Settings::parse(demo, None, Some(rate)).is_err());
        }
        assert!(Settings::parse(demo, Some("invalid-environment"), None).is_err());
        for dsn in [
            "http://public@example.invalid/42",
            "https://example.invalid/42",
            "https://public:marker@example.invalid/42",
            "https://public@example.invalid/",
            "https://public@example.invalid/42?x",
            "https://public@example.invalid/42#x",
            "https://public@example.invalid/project",
            "https://public@example.invalid/4\n2",
        ] {
            assert_eq!(Settings::parse(dsn, None, None).err(), Some(super::DSN));
        }
    }
}
