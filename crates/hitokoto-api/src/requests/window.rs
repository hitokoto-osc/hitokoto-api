use std::collections::VecDeque;

use serde_json::{Value, json};

use super::model::{SLOTS, Totals};

pub(super) const LIMITED_HOSTS: [&str; 6] = [
    "v1.hitokoto.cn",
    "international.v1.hitokoto.cn",
    "api.a632079.me",
    "legacy.api.a632079.me",
    "api.hitokoto.cn",
    "sslapi.hitokoto.cn",
];

pub(crate) struct Summary {
    pub(crate) observation: Option<super::Observation>,
    counts: Value,
    coverage: Value,
    pub(crate) pending_import: bool,
}

impl Summary {
    pub(crate) fn render(&self, coverage: bool) -> Value {
        let mut result = self.counts.clone();
        if coverage {
            result["coverage"] = self.coverage.clone();
        }
        result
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
            .filter(|host| LIMITED_HOSTS.contains(&host.as_str()))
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

    fn series(&self, now: i64, col: usize, total: u64) -> (Value, Value) {
        let range = |width: i64, i: i64| {
            let end = self.at(now - width * i, col);
            let start = self.at(now - width * (i + 1), col);
            (end.count - start.count, end.seconds - start.seconds)
        };
        let (minute, cm) = range(60, 0);
        let (hour, ch) = range(3600, 0);
        let (day, cd) = range(86400, 0);
        let chart = |width, len| {
            (0..len)
                .map(|i| range(width, i))
                .unzip::<_, _, Vec<_>, Vec<_>>()
        };
        let (hours, coverage) = chart(3600, 24);
        let mut values = json!({
            "total": total,
            "past_minute": minute,
            "past_hour": hour,
            "past_day": day,
            "day_map": hours,
        });
        let mut observed = json!({
            "past_minute": cm,
            "past_hour": ch,
            "past_day": cd,
            "day_map": coverage,
        });
        if col == 0 {
            let (minutes, coverage) = chart(60, 5);
            values["five_minutes_map"] = json!(minutes);
            observed["five_minutes_map"] = json!(coverage);
        }
        (values, observed)
    }

    pub(super) fn summary(&self, now: i64, totals: &Totals, pending_import: bool) -> Summary {
        let (all, seconds) = self.series(now, 0, totals.all);
        let mut counts = json!({"all":all,"hosts":{}});
        let mut coverage = json!({"all":seconds,"hosts":{}});
        for (index, host) in self.hosts.iter().enumerate() {
            if let Some(&total) = totals.hosts.get(host).filter(|n| **n > 0) {
                let (values, observed) = self.series(now, index + 1, total);
                counts["hosts"][host] = values;
                coverage["hosts"][host] = observed;
            }
        }
        Summary {
            observation: None,
            counts,
            coverage,
            pending_import,
        }
    }
}
