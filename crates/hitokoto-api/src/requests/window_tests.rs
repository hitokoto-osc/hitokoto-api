use std::collections::BTreeMap;

use serde_json::to_value;

use super::window::History;
use super::{SLOTS, Totals};

const HOST: &str = "v1.hitokoto.cn";

fn sample(all: u64, host: Option<u64>) -> Totals {
    Totals {
        all,
        hosts: host.into_iter().map(|n| (HOST.to_owned(), n)).collect(),
    }
}

// Test-only reference for the v2 cumulative ring, including its backfill
// of missed ticks with the new total and missing-host null semantics.
#[derive(Default)]
struct Legacy(BTreeMap<i64, Totals>);

impl Legacy {
    fn tick(&mut self, now: i64, totals: &Totals) {
        let first = self.0.keys().next_back().map_or(now, |last| last + 1);
        for s in first.max(now - SLOTS + 1)..=now {
            self.0.insert(s, totals.clone());
        }
        while self
            .0
            .first_key_value()
            .is_some_and(|(&s, _)| s <= now - SLOTS)
        {
            self.0.pop_first();
        }
    }

    fn diff(&self, now: i64, width: i64, host: bool) -> Option<u64> {
        let count = |t| {
            let totals = self.0.get(&t)?;
            if host {
                totals.hosts.get(HOST).copied()
            } else {
                Some(totals.all)
            }
        };
        Some(count(now)? - count(now - width)?)
    }

    fn host_hour(&self, now: i64) -> Option<u64> {
        if self.0.contains_key(&(now - 3600)) {
            self.diff(now, 3600, true)
        } else {
            Some(0)
        }
    }
}

#[test]
fn cold_start_keeps_baseline_outside_observations() {
    let mut history = History::new(&[HOST.into(), "other.example".into()]);
    let mut totals = sample(1000, None);
    let mut legacy = Legacy::default();
    let empty = to_value(history.summary(0, &totals, false).render(true)).unwrap();
    assert_eq!(empty["coverage"]["all"]["past_minute"], 0);
    for second in 1..=61 {
        let n = u64::from(second <= 7);
        let delta = sample(n, Some(n));
        totals.add(&delta).unwrap();
        history.observe(second, &delta);
        legacy.tick(second, &totals);
        if [20, 59, 60, 61].contains(&second) {
            let summary = history.summary(second, &totals, false);
            assert!(
                to_value(summary.render(false))
                    .unwrap()
                    .get("coverage")
                    .is_none()
            );
            let data = to_value(summary.render(true)).unwrap();
            assert_eq!(data["all"]["total"], 1007);
            assert_eq!(data["all"]["past_minute"], if second == 61 { 6 } else { 7 });
            assert_eq!(data["coverage"]["all"]["past_minute"], second.min(60));
            assert_eq!(
                legacy.diff(second, 60, false),
                if second == 61 { Some(6) } else { None }
            );
            assert_eq!(legacy.host_hour(second), Some(0));
            assert_eq!(data["hosts"][HOST]["day_map"][0], 7);
            assert!(data["hosts"][HOST].get("five_minutes_map").is_none());
        }
    }
}

#[test]
fn gaps_late_hosts_known_zero_and_expiry() {
    let mut legacy = Legacy::default();
    let mut history = History::new(&[HOST.into(), "hidden.example".into()]);
    history.observe(1, &Totals::default());
    legacy.tick(1, &Totals::default());
    let mut totals = sample(10, Some(5));
    totals.hosts.insert("hidden.example".into(), 2);
    history.observe(121, &totals);
    legacy.tick(121, &totals);
    assert_eq!(legacy.0[&61].all, 10);
    assert_eq!(legacy.diff(121, 60, false), Some(0));
    assert_eq!(legacy.diff(121, 120, true), None);
    let data = to_value(history.summary(121, &totals, false).render(true)).unwrap();
    assert_eq!(data["all"]["past_minute"], 10);
    assert_eq!(data["coverage"]["all"]["past_hour"], 2);
    assert_eq!(data["coverage"]["hosts"][HOST]["past_hour"], 1);
    assert!(data["hosts"].get("hidden.example").is_none());
    history.observe(181, &sample(0, None));
    let data = to_value(history.summary(181, &totals, false).render(true)).unwrap();
    assert_eq!(data["all"]["past_minute"], 0);
    assert_eq!(data["coverage"]["all"]["past_minute"], 1);
    assert_eq!(data["coverage"]["hosts"][HOST]["past_minute"], 0);
    history.observe(181 + SLOTS, &sample(0, Some(0)));
    let data = to_value(history.summary(181 + SLOTS, &totals, false).render(true)).unwrap();
    assert_eq!(data["all"]["total"], 10);
    assert_eq!(data["all"]["past_day"], 0);
    assert_eq!(data["coverage"]["hosts"][HOST]["past_hour"], 1);
}

#[test]
fn complete_ring_matches_legacy_after_wrap_and_orders_bursts() {
    let mut history = History::new(&[]);
    let mut totals = Totals::default();
    let mut legacy = Legacy::default();
    let now = SLOTS + 20;
    for s in 1..=now {
        let n = match now - s {
            0 => 5,
            60 => 4,
            3600 => 3,
            86400 => 50,
            _ => 1,
        };
        let delta = sample(n, None);
        history.observe(s, &delta);
        totals.add(&delta).unwrap();
        legacy.tick(s, &totals);
    }
    assert!(!legacy.0.contains_key(&20));
    let data = to_value(history.summary(now, &totals, false).render(true)).unwrap();
    let all = &data["all"];
    for (key, width) in [
        ("past_minute", 60),
        ("past_hour", 3600),
        ("past_day", 86400),
    ] {
        assert_eq!(all[key], legacy.diff(now, width, false).unwrap());
        assert_eq!(data["coverage"]["all"][key], width);
    }
    assert_eq!(
        all["five_minutes_map"],
        to_value([64, 63, 60, 60, 60]).unwrap()
    );
    let hours = all["day_map"].as_array().unwrap();
    assert_eq!(hours.len(), 24);
    assert_eq!(hours[0], 3607);
    assert_eq!(hours[1], 3602);
    assert_eq!(
        hours.iter().map(|v| v.as_u64().unwrap()).sum::<u64>(),
        all["past_day"]
    );
}
