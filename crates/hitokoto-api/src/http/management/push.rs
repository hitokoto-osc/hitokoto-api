//! Best-effort delivery. No queue, shared request-path lock or retry of a
//! re-rendered cursor (the receiver compares bytes for duplicate cursors).
use std::net::IpAddr;
use std::path::PathBuf;
use std::time::Duration;

use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue};
use reqwest::{Client, Url};
use tokio::fs;
use tokio::io::AsyncReadExt;
use tokio::time::{self, Instant, MissedTickBehavior};
use tokio_util::sync::CancellationToken;
use tracing::warn;

use super::{ConfigError, Snapshot, StatusState, Summary};
use crate::http::response::JSON;

const PATH: &str = "/ingest/v1/snapshot";
const MAX_TOKEN_BYTES: u64 = 4096;
const MAX_BODY_BYTES: usize = 512 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const FINAL_TIMEOUT: Duration = Duration::from_secs(3);

pub(crate) struct PushConfig {
    endpoint: Url,
    token: Token,
    interval: Duration,
}

impl PushConfig {
    // Called before loading .env or the file configuration.
    pub(crate) fn capture() -> Result<Option<Self>, ConfigError> {
        Self::parse(|name| std::env::var_os(name).map(|v| v.into_string().unwrap_or_default()))
    }

    fn parse(get: impl Fn(&str) -> Option<String>) -> Result<Option<Self>, ConfigError> {
        let Some(origin) = get("HITOKOTO_MANAGEMENT__PUSH_URL") else {
            return Ok(None);
        };
        let endpoint = endpoint(&origin).ok_or(ConfigError::Push)?;
        let token = match (
            get("HITOKOTO_MANAGEMENT__PUSH_TOKEN"),
            get("HITOKOTO_MANAGEMENT__PUSH_TOKEN_FILE"),
        ) {
            (Some(raw), None) => Token::Fixed(bearer(&raw).ok_or(ConfigError::Push)?),
            (None, Some(path)) if !path.trim().is_empty() => Token::File(path.into()),
            _ => return Err(ConfigError::Push),
        };
        let secs = get("HITOKOTO_MANAGEMENT__PUSH_INTERVAL_SECS")
            .as_deref()
            .unwrap_or("6")
            .parse()
            .ok()
            .filter(|n| (1..=15).contains(n))
            .ok_or(ConfigError::Push)?;
        Ok(Some(Self {
            endpoint,
            token,
            interval: Duration::from_secs(secs),
        }))
    }
}

fn endpoint(origin: &str) -> Option<Url> {
    // Reject paths (including normalized dot segments), credentials and
    // ambiguous URL spellings before handing the authority to the URL parser.
    let (_, authority) = origin.split_once("://")?;
    let authority = authority.strip_suffix('/').unwrap_or(authority);
    if authority.is_empty()
        || authority.contains(['/', '\\', '@', '?', '#'])
        || origin.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let mut url = Url::parse(origin).ok()?;
    let host = url.host_str()?;
    let private = match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private(),
        Ok(IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local(),
        Err(_) => host == "localhost",
    };
    if url.port() == Some(0) || !(url.scheme() == "https" || (url.scheme() == "http" && private)) {
        return None;
    }
    url.set_path(PATH);
    Some(url)
}

enum Token {
    Fixed(HeaderValue),
    File(PathBuf),
}

fn bearer(raw: &str) -> Option<HeaderValue> {
    let token = raw.trim();
    if token.is_empty()
        || raw.len() as u64 > MAX_TOKEN_BYTES
        || !token.bytes().all(|b| b.is_ascii_graphic())
    {
        return None;
    }
    let mut header = HeaderValue::from_str(&format!("Bearer {token}")).ok()?;
    header.set_sensitive(true);
    Some(header)
}

impl Token {
    async fn read(&self) -> Option<HeaderValue> {
        match self {
            Self::Fixed(value) => Some(value.clone()),
            Self::File(path) => {
                if !fs::metadata(path).await.ok()?.is_file() {
                    return None;
                }
                let mut raw = String::new();
                fs::File::open(path)
                    .await
                    .ok()?
                    .take(MAX_TOKEN_BYTES + 1)
                    .read_to_string(&mut raw)
                    .await
                    .ok()?;
                bearer(&raw)
            }
        }
    }
}

pub(crate) struct Push {
    config: PushConfig,
    source: StatusState,
    client: Client,
    last: Option<(u64, u64)>,
}

impl Push {
    pub(crate) fn new(config: PushConfig, source: StatusState) -> Option<Self> {
        let Ok(client) = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(2))
            .timeout(REQUEST_TIMEOUT)
            .build()
        else {
            warn!("snapshot push disabled: HTTP client unavailable");
            return None;
        };
        Some(Self {
            config,
            source,
            client,
            last: None,
        })
    }

    pub(crate) async fn run(mut self, stop: CancellationToken) -> Self {
        let period = self.config.interval;
        let mut times = time::interval_at(Instant::now() + period, period);
        times.set_missed_tick_behavior(MissedTickBehavior::Skip);
        tokio::select! {
            biased;
            _ = stop.cancelled() => (),
            _ = async {
                loop {
                    times.tick().await;
                    let summary = self.source.summary.borrow().clone();
                    self.attempt(&summary, REQUEST_TIMEOUT).await;
                }
            } => (),
        }
        self
    }

    pub(crate) async fn finish(&mut self, summary: &Summary) {
        self.attempt(summary, FINAL_TIMEOUT).await;
    }

    async fn attempt(&mut self, summary: &Summary, budget: Duration) {
        let Some(cursor) = summary.observation.as_ref().and_then(|v| v.push_cursor()) else {
            return;
        };
        if self.last >= Some(cursor) {
            return;
        }
        self.last = Some(cursor);
        if time::timeout(budget, self.send(summary)).await.is_err() {
            warn!("snapshot push timed out");
        }
    }

    async fn send(&self, summary: &Summary) {
        let Some(auth) = self.config.token.read().await else {
            warn!("snapshot push skipped: token unavailable or invalid");
            return;
        };
        let Some(body) = Snapshot::capture(&self.source, summary)
            .ok()
            .and_then(|snapshot| serde_json::to_vec(&snapshot).ok())
            .filter(|body| body.len() <= MAX_BODY_BYTES)
        else {
            warn!("snapshot push skipped: payload unavailable or too large");
            return;
        };
        match self
            .client
            .post(self.config.endpoint.clone())
            .header(AUTHORIZATION, auth)
            .header(CONTENT_TYPE, JSON)
            .body(body)
            .send()
            .await
        {
            Ok(response) if response.status().is_success() => (),
            Ok(response) => warn!(
                status = response.status().as_u16(),
                "snapshot push rejected"
            ),
            Err(_) => warn!("snapshot push request failed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_origins_with_safe_transports() {
        for url in [
            "https://ingest.example.org/",
            "http://127.0.0.1:18082",
            "http://10.2.1.3:8082",
            "http://[::1]",
            "http://[fd00::1]:8082",
        ] {
            assert_eq!(endpoint(url).unwrap().path(), PATH);
        }
        for url in [
            "",
            "https:///host",
            "ftp://host",
            "http://example.org",
            "http://192.0.2.1",
            "https://host:0",
            "https://foo@host",
            "https://host/path",
            "https://host/path/..",
            "https://host/?q",
            "https://host#fragment",
            "https://host\\path",
        ] {
            assert!(endpoint(url).is_none());
        }
    }

    #[test]
    fn explicit_url_and_exactly_one_token_source() {
        let config = |vars: &[(&str, &str)]| {
            PushConfig::parse(|key| {
                vars.iter()
                    .find(|(k, _)| key == *k)
                    .map(|(_, v)| v.to_string())
            })
        };
        let url = ("HITOKOTO_MANAGEMENT__PUSH_URL", "https://example.org");
        let fixed = ("HITOKOTO_MANAGEMENT__PUSH_TOKEN", "marker");
        let file = ("HITOKOTO_MANAGEMENT__PUSH_TOKEN_FILE", "local-file");
        let interval = "HITOKOTO_MANAGEMENT__PUSH_INTERVAL_SECS";
        assert!(config(&[fixed, file]).unwrap().is_none());
        assert!(config(&[url]).is_err());
        assert!(config(&[url, fixed, file]).is_err());
        assert_eq!(
            config(&[url, fixed]).unwrap().unwrap().interval.as_secs(),
            6
        );
        for value in ["1", "15"] {
            assert!(config(&[url, file, (interval, value)]).is_ok());
        }
        for value in ["0", "-1", "16", "", "1s"] {
            assert!(config(&[url, fixed, (interval, value)]).is_err());
        }
    }

    #[test]
    fn trim_and_redact_authorization() {
        let header = bearer(" marker\r\n").unwrap();
        assert!(header.is_sensitive());
        assert!(header == "Bearer marker");
        assert!(!format!("{header:?}").contains("marker"));
        for bad in [
            "",
            "\t ",
            "two words",
            "one\r\ntwo",
            "\0",
            &"a".repeat(4097),
        ] {
            assert!(bearer(bad).is_none());
        }
    }
}
