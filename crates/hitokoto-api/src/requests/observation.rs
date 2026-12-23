//! A private projection of the same drained deltas as the legacy counters.
//! Process values deliberately exclude recovered and imported totals.
use std::collections::{BTreeMap, VecDeque};

use serde::Serialize;

use super::{Checkpoint, Origin, Totals, window::LIMITED_HOSTS};

// Retention is a migration policy, not an assertion that missing hours are covered.
const ANCHOR_CAPACITY: usize = 2;

#[derive(Clone, Default, Serialize)]
pub(crate) struct Counts {
    all: u64,
    pub(crate) sites: BTreeMap<&'static str, u64>,
}

impl Counts {
    fn project(&self, totals: &Totals) -> Option<Self> {
        let mut sites = self.sites.clone();
        let mut other = totals.all;
        for (name, value) in &mut sites {
            if *name != "other" {
                *value = totals.hosts.get(*name).copied().unwrap_or_default();
                other = other.checked_sub(*value)?;
            }
        }
        sites.insert("other", other);
        Some(Self {
            all: totals.all,
            sites,
        })
    }
}

#[derive(Clone, Serialize)]
pub(crate) struct Sample {
    instance_id: String,
    generation: u64,
    sample_seq: u64,
    sampled_at_s: i64,
    lifetime: Option<Counts>,
    process: Counts,
    pending_import: bool,
}

#[derive(Clone, Copy, Serialize)]
pub(crate) struct Receipt {
    generation: u64,
    sequence: u64,
    through_sample_seq: u64,
    pub(crate) last_second: i64,
}

#[derive(Clone, Serialize)]
pub(crate) struct Observation {
    sample: Option<Sample>,
    anchors: VecDeque<Sample>,
    pub(crate) durable: Option<Receipt>,
    #[serde(skip)]
    pub(crate) process: Counts,
    #[serde(skip)]
    sequence: u64,
}

impl Observation {
    pub(super) fn new(hosts: &[String]) -> Self {
        let mut process = Counts::default();
        for host in LIMITED_HOSTS {
            if hosts.iter().any(|h| h == host) {
                process.sites.insert(host, 0);
            }
        }
        process.sites.insert("other", 0);
        Self {
            process,
            sample: None,
            anchors: VecDeque::new(),
            durable: None,
            sequence: 0,
        }
    }

    pub(super) fn imported(&mut self) {
        // Do not relabel a pre-import sample with post-import history.
        self.sample = None;
        self.anchors.clear();
    }

    pub(super) fn observe(&mut self, head: &Checkpoint, delta: &Totals) {
        self.sequence += 1;
        self.process.all += delta.all;
        for (site, count) in self
            .process
            .project(delta)
            .expect("drain sums all sites")
            .sites
        {
            *self
                .process
                .sites
                .get_mut(site)
                .expect("same site projection") += count;
        }
        let sample = Sample {
            instance_id: head.instance_id.clone(),
            generation: head.generation,
            sample_seq: self.sequence,
            sampled_at_s: head.last_second,
            lifetime: self.process.project(&head.totals),
            process: self.process.clone(),
            pending_import: head.origin == Origin::RedisPending,
        };
        if head.last_second.rem_euclid(3600) == 0 {
            if self.anchors.len() == ANCHOR_CAPACITY {
                self.anchors.pop_front();
            }
            self.anchors.push_back(sample.clone());
        }
        self.sample = Some(sample);
    }

    // Capture while the batch is formed. The writer may lag the sampler.
    pub(super) fn receipt(&self, head: &Checkpoint) -> Receipt {
        Receipt {
            generation: head.generation,
            sequence: head.sequence,
            through_sample_seq: self.sequence,
            last_second: head.last_second,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ANCHOR_CAPACITY, BTreeMap, Checkpoint, LIMITED_HOSTS, Observation, Origin, Totals,
    };
    #[test]
    fn same_batch_history_process_and_acknowledgement_are_distinct() {
        let site = LIMITED_HOSTS[0];
        let mut view = Observation::new(&[site.into(), "unlisted".into()]);
        let mut head = Checkpoint {
            instance_id: "node".into(),
            generation: 3,
            sequence: 1,
            origin: Origin::RedisPending,
            totals: Totals {
                all: 90,
                ..Default::default()
            },
            last_second: 3600,
        };
        let delta = Totals {
            all: 10,
            hosts: BTreeMap::from([(site.into(), 7), ("unlisted".into(), 2)]),
        };
        head.totals.add(&delta).unwrap();
        view.observe(&head, &delta);
        let receipt = view.receipt(&head);
        assert!(view.anchors[0].pending_import);
        view.imported();
        assert!(view.sample.is_none() && view.anchors.is_empty());
        head.origin = Origin::Redis;
        head.totals.all += 500;
        for hour in 2..=ANCHOR_CAPACITY + 3 {
            head.last_second = hour as i64 * 3600;
            head.totals.add(&delta).unwrap();
            view.observe(&head, &delta);
        }
        head.last_second += 3601;
        view.observe(&head, &Totals::default());
        view.durable = Some(receipt);
        assert_eq!(view.anchors.len(), ANCHOR_CAPACITY);
        assert_eq!(view.anchors.front().unwrap().sampled_at_s, 4 * 3600);
        let last = view.anchors.back().unwrap();
        assert_eq!(last.lifetime.as_ref().unwrap().all - last.process.all, 590);
        assert_eq!(last.process.sites["other"], 3 * last.sample_seq);
        assert_eq!(view.durable.unwrap().through_sample_seq, 1);
        assert!(view.durable.unwrap().last_second < last.sampled_at_s);
    }
}
