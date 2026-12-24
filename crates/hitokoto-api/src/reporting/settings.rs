//! No implicit SDK environment, dotenv or file configuration.
use std::env;

use reqwest::Url;
use sentry::types::Dsn;
use strum::{EnumString, IntoStaticStr};

// Public ingestion address, without a secret key. Only an absent override falls back.
const DEFAULT_DSN: &str =
    "https://9e3019aa154c45ba8affa9a34c7fe162@o673612.ingest.us.sentry.io/5768310";
const ENABLED: &str = "HITOKOTO_SENTRY__ENABLED";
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

#[derive(Clone, Copy, Default, EnumString, IntoStaticStr)]
#[strum(serialize_all = "lowercase", const_into_str)]
pub(super) enum Environment {
    Production,
    Staging,
    #[default]
    Development,
}

pub(super) struct SampleRate(f32);

impl SampleRate {
    pub(super) fn get(&self) -> f32 {
        self.0
    }
}

impl Settings {
    pub(crate) fn capture() -> Option<Self> {
        Self::from_env(env::var_os).unwrap_or_else(|key| {
            eprintln!("invalid {key}, Sentry disabled");
            None
        })
    }

    fn from_env(
        get: impl Fn(&'static str) -> Option<std::ffi::OsString>,
    ) -> Result<Option<Self>, &'static str> {
        let read = |key| {
            get(key)
                .map(|v| v.into_string().map_err(|_| key))
                .transpose()
        };
        match read(ENABLED)?.as_deref() {
            Some("false") => return Ok(None),
            Some("true") | None => {}
            _ => return Err(ENABLED),
        }
        let dsn = read(DSN)?;
        let dsn = dsn.as_deref().unwrap_or(DEFAULT_DSN);
        if dsn.is_empty() {
            return Ok(None);
        }
        Self::parse(
            dsn,
            read(ENVIRONMENT)?.as_deref(),
            read(SAMPLE_RATE)?.as_deref(),
        )
    }

    pub(super) fn parse(
        dsn: &str,
        environment: Option<&str>,
        rate: Option<&str>,
    ) -> Result<Option<Self>, &'static str> {
        let project = Project::parse(dsn).ok_or(DSN)?;
        let environment = environment
            .map(str::parse::<Environment>)
            .transpose()
            .map_err(|_| ENVIRONMENT)?
            .unwrap_or_default();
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
pub(super) const TEST_DSN: &str = "https://public@example.invalid/42";

#[cfg(test)]
mod tests {
    use super::{DSN, ENABLED, SAMPLE_RATE, Settings, TEST_DSN};

    #[test]
    fn only_a_missing_dsn_uses_the_public_project() {
        // Parse settings in isolation. Never construct a transport for the public DSN.
        let settings = Settings::from_env(|_| None).unwrap().unwrap();
        assert_eq!(
            settings.project.endpoint().as_str(),
            "https://o673612.ingest.us.sentry.io/api/5768310/envelope/"
        );
        let custom = Settings::from_env(|key| (key == DSN).then(|| TEST_DSN.into()))
            .unwrap()
            .unwrap();
        assert_eq!(
            custom.project.endpoint().as_str(),
            "https://example.invalid/api/42/envelope/"
        );
        for (key, value) in [(ENABLED, "false"), (DSN, ""), (SAMPLE_RATE, "0")] {
            let result = Settings::from_env(|k| (k == key).then(|| value.into()));
            assert!(result.unwrap().is_none());
        }
        for key in [DSN, ENABLED] {
            let result = Settings::from_env(|k| (k == key).then(|| "invalid".into()));
            assert_eq!(result.err(), Some(key));
        }
    }

    #[test]
    fn fail_closed_and_never_return_input_in_errors() {
        let default = Settings::parse(TEST_DSN, None, None).unwrap().unwrap();
        assert_eq!(default.environment.into_str(), "development");
        assert_eq!(default.rate.get(), 1.);
        assert!(
            Settings::parse(TEST_DSN, None, Some("0"))
                .unwrap()
                .is_none()
        );
        for rate in ["NaN", "inf", "-0.1", "1.00001", ""] {
            assert!(Settings::parse(TEST_DSN, None, Some(rate)).is_err());
        }
        assert!(Settings::parse(TEST_DSN, Some("invalid-environment"), None).is_err());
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
