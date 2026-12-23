//! Configuration allows arbitrary hostnames. Only known sites may appear
//! as individual accounting dimensions or be restored from a checkpoint.
use std::cmp::Ordering;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};
use strum::{EnumIter, EnumString, IntoEnumIterator, IntoStaticStr};

/// Declaration order preserves the public configuration defaults.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, EnumString, IntoStaticStr, EnumIter)]
#[serde(into = "&'static str")]
#[strum(const_into_str)]
pub(crate) enum SiteKey {
    #[strum(serialize = "v1.hitokoto.cn")]
    V1,
    #[strum(serialize = "international.v1.hitokoto.cn")]
    International,
    #[strum(serialize = "api.a632079.me")]
    A632079,
    #[strum(serialize = "api.hitokoto.cn")]
    Api,
    #[strum(serialize = "sslapi.hitokoto.cn")]
    SslApi,
    #[strum(serialize = "legacy.api.a632079.me")]
    Legacy,
    #[strum(serialize = "other")]
    Other,
}

// BTreeMap checkpoints and snapshots sort by wire name, independently of config order.
impl Ord for SiteKey {
    fn cmp(&self, other: &Self) -> Ordering {
        self.into_str().cmp(other.into_str())
    }
}

impl PartialOrd for SiteKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl SiteKey {
    pub(crate) fn default_hosts() -> Vec<String> {
        Self::iter()
            .filter(|site| !matches!(site, Self::Legacy | Self::Other))
            .map(|site| site.into_str().to_owned())
            .collect()
    }

    /// The catch-all label is never a configured host dimension.
    pub(crate) fn from_host(host: &str) -> Option<Self> {
        host.parse().ok().filter(|&site| site != Self::Other)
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
    use strum::IntoEnumIterator;

    use super::SiteKey;

    #[test]
    fn site_keys_round_trip_in_canonical_wire_order() {
        let mut sites: Vec<_> = SiteKey::iter().collect();
        sites.sort();
        assert!(sites.iter().map(SiteKey::into_str).is_sorted());
        for site in sites {
            let name = site.into_str();
            assert_eq!(
                SiteKey::from_host(name),
                (site != SiteKey::Other).then_some(site)
            );
            let bytes = serde_json::to_vec(&site).unwrap();
            assert_eq!(serde_json::from_slice::<SiteKey>(&bytes).unwrap(), site);
        }
        assert!("outside.invalid".parse::<SiteKey>().is_err());
    }
}
