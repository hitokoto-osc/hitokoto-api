//! Configuration allows arbitrary hostnames. Only known sites may appear
//! as individual accounting dimensions or be restored from a checkpoint.
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

pub(crate) const DEFAULT_HOSTS: [&str; 5] = [
    "v1.hitokoto.cn",
    "international.v1.hitokoto.cn",
    "api.a632079.me",
    "api.hitokoto.cn",
    "sslapi.hitokoto.cn",
];
const LEGACY_HOST: &str = "legacy.api.a632079.me";

/// Keep lexical ordering for canonical checkpoint and snapshot encoding.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub(crate) struct SiteKey(&'static str);

impl SiteKey {
    pub(crate) const OTHER: Self = Self("other");

    /// The catch-all label is never a configured host dimension.
    pub(crate) fn from_host(host: &str) -> Option<Self> {
        DEFAULT_HOSTS
            .into_iter()
            .chain([LEGACY_HOST])
            .find(|&name| name == host)
            .map(Self)
    }

    pub(crate) fn as_str(self) -> &'static str {
        self.0
    }
}

impl FromStr for SiteKey {
    type Err = &'static str;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        if name == Self::OTHER.as_str() {
            return Ok(Self::OTHER);
        }
        Self::from_host(name).ok_or("unknown request site")
    }
}

impl<'de> Deserialize<'de> for SiteKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_HOSTS, LEGACY_HOST, SiteKey};

    #[test]
    fn site_keys_round_trip_without_promoting_unknown_hosts() {
        assert!(!DEFAULT_HOSTS.contains(&LEGACY_HOST));
        for host in DEFAULT_HOSTS.into_iter().chain([LEGACY_HOST]) {
            let site = SiteKey::from_host(host).unwrap();
            assert_eq!(site.as_str(), host);
            let bytes = serde_json::to_vec(&site).unwrap();
            assert_eq!(serde_json::from_slice::<SiteKey>(&bytes).unwrap(), site);
        }
        assert!(SiteKey::from_host(SiteKey::OTHER.as_str()).is_none());
        assert!("outside.invalid".parse::<SiteKey>().is_err());
    }
}
