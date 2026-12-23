use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use serde::Serialize;

use super::model::{SLOTS, Totals};
use crate::site::SiteKey;

#[cfg(test)]
#[path = "window_tests.rs"]
mod tests;

#[derive(Serialize)]
struct Series {
    #[serde(skip_serializing_if = "Option::is_none")]
    total: Option<u64>,
    past_minute: u64,
    past_hour: u64,
    past_day: u64,
    day_map: [u64; 24],
    #[serde(skip_serializing_if = "Option::is_none")]
    five_minutes_map: Option<[u64; 5]>,
}

#[derive(Serialize)]
struct Breakdown {
    all: Series,
    hosts: BTreeMap<String, Series>,
}

/// Share the published windows with each response, including optional coverage.
#[derive(Serialize)]
pub(crate) struct RequestSummary {
    #[serde(flatten)]
    counts: Arc<Breakdown>,
    #[serde(skip_serializing_if = "Option::is_none")]
    coverage: Option<Arc<Breakdown>>,
}

pub(crate) struct Summary {
    pub(crate) observation: Option<Arc<super::Observation>>,
    counts: Arc<Breakdown>,
    coverage: Arc<Breakdown>,
    pub(crate) pending_import: bool,
}

impl Summary {
    pub(crate) fn render(&self, coverage: bool) -> RequestSummary {
        RequestSummary {
            counts: Arc::clone(&self.counts),
            coverage: coverage.then(|| Arc::clone(&self.coverage)),
        }
    }

    #[cfg(test)]
    pub(crate) fn past_day(&self) -> (u64, u64) {
        (self.counts.all.past_day, self.coverage.all.past_day)
    }

    #[cfg(test)]
    pub(crate) fn total(&self) -> u64 {
        self.counts
            .all
            .total
            .expect("counts include the cumulative total")
    }
}

#[derive(Clone, Copy, Default)]
struct Prefix {
    count: u64,
    seconds: u64,
}

impl Prefix {
    fn observe(&mut self, count: u64) {
        // All increments are bounded by the checked cumulative total.
        self.count += count;
        self.seconds += 1;
    }
}

struct Frame {
    second: i64,
    columns: Vec<Prefix>,
}

/// Sorted sparse ring. Keep the cumulative prefix immediately before its
/// first retained observation so eviction never loses a boundary delta.
pub(super) struct History {
    hosts: Vec<String>,
    base: Vec<Prefix>,
    frames: VecDeque<Frame>,
}

impl History {
    pub(super) fn new(hosts: &[String]) -> Self {
        let hosts: Vec<_> = hosts
            .iter()
            .filter(|host| SiteKey::from_host(host).is_some())
            .cloned()
            .collect();
        Self {
            base: vec![Prefix::default(); hosts.len() + 1],
            hosts,
            frames: VecDeque::new(),
        }
    }

    pub(super) fn observe(&mut self, second: i64, delta: &Totals) {
        debug_assert!(self.frames.back().is_none_or(|f| f.second < second));
        while self
            .frames
            .front()
            .is_some_and(|f| f.second <= second - SLOTS)
        {
            self.base = self.frames.pop_front().expect("front was present").columns;
        }
        let mut columns = self
            .frames
            .back()
            .map_or(&self.base, |f| &f.columns)
            .clone();
        columns[0].observe(delta.all);
        for (host, column) in self.hosts.iter().zip(&mut columns[1..]) {
            if let Some(n) = delta.hosts.get(host) {
                column.observe(*n);
            }
        }
        self.frames.push_back(Frame { second, columns });
    }

    fn at(&self, second: i64, col: usize) -> Prefix {
        let end = self.frames.partition_point(|f| f.second <= second);
        if end == 0 {
            self.base[col]
        } else {
            self.frames[end - 1].columns[col]
        }
    }

    fn series(&self, now: i64, col: usize, total: u64) -> (Series, Series) {
        let range = |width: i64, i: i64| {
            let end = self.at(now - width * i, col);
            let start = self.at(now - width * (i + 1), col);
            (end.count - start.count, end.seconds - start.seconds)
        };
        let (minute, cm) = range(60, 0);
        let (hour, ch) = range(3600, 0);
        let (day, cd) = range(86400, 0);
        let hours: [_; 24] = std::array::from_fn(|i| range(3600, i as i64));
        let minutes: Option<[_; 5]> =
            (col == 0).then(|| std::array::from_fn(|i| range(60, i as i64)));
        let counts = Series {
            total: Some(total),
            past_minute: minute,
            past_hour: hour,
            past_day: day,
            day_map: hours.map(|(count, _)| count),
            five_minutes_map: minutes.map(|m| m.map(|(count, _)| count)),
        };
        let coverage = Series {
            total: None,
            past_minute: cm,
            past_hour: ch,
            past_day: cd,
            day_map: hours.map(|(_, seconds)| seconds),
            five_minutes_map: minutes.map(|m| m.map(|(_, seconds)| seconds)),
        };
        (counts, coverage)
    }

    pub(super) fn summary(&self, now: i64, totals: &Totals, pending_import: bool) -> Summary {
        let (all, seconds) = self.series(now, 0, totals.all);
        let mut counts = Breakdown {
            all,
            hosts: BTreeMap::new(),
        };
        let mut coverage = Breakdown {
            all: seconds,
            hosts: BTreeMap::new(),
        };
        for (index, host) in self.hosts.iter().enumerate() {
            if let Some(&total) = totals.hosts.get(host).filter(|n| **n > 0) {
                let (values, observed) = self.series(now, index + 1, total);
                counts.hosts.insert(host.clone(), values);
                coverage.hosts.insert(host.clone(), observed);
            }
        }
        Summary {
            observation: None,
            counts: Arc::new(counts),
            coverage: Arc::new(coverage),
            pending_import,
        }
    }
}
