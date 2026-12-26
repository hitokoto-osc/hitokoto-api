//! A private projection of the same drained deltas as the legacy counters.
//! Process values deliberately exclude recovered and imported totals.
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{Checkpoint, Origin, Totals};
use crate::site::SiteKey;

// Retention is a migration policy, not an assertion that missing hours are covered.
const ANCHOR_CAPACITY: usize = 12;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct Counts {
    all: u64,
    pub(crate) sites: BTreeMap<SiteKey, u64>,
}

impl Counts {
    fn valid(&self) -> bool {
        self.sites.contains_key(&SiteKey::Other)
            && self
                .sites
                .values()
                .copied()
                .try_fold(0_u64, u64::checked_add)
                == Some(self.all)
    }

    fn project(&self, totals: &Totals) -> Option<Self> {
        let mut sites = self.sites.clone();
        let mut other = totals.all;
        for (name, value) in &mut sites {
            if *name != SiteKey::Other {
                *value = totals
                    .hosts
                    .get(name.into_str())
                    .copied()
                    .unwrap_or_default();
                other = other.checked_sub(*value)?;
            }
        }
        sites.insert(SiteKey::Other, other);
        Some(Self {
            all: totals.all,
            sites,
        })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Sample {
    instance_id: String,
    generation: u64,
    sample_seq: u64,
    sampled_at_s: i64,
    lifetime: Option<Counts>,
    process: Counts,
    pending_import: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct Receipt {
    generation: u64,
    sequence: u64,
    through_sample_seq: u64,
    pub(crate) last_second: i64,
}

/// A receipt belongs to the first batch covering this exact sample. Keep it
/// with the sample when a restart fences that writer and resets the sequence.
#[derive(Clone, Debug, Deserialize, Serialize)]
struct Anchor {
    #[serde(flatten)]
    sample: Sample,
    durable: Receipt,
}

impl Anchor {
    fn valid_for(&self, head: &Checkpoint) -> bool {
        let Self { sample, durable } = self;
        sample.instance_id == head.instance_id
            && sample.sampled_at_s > 0
            && sample.sampled_at_s.rem_euclid(3600) == 0
            && sample.generation > 0
            && sample.sample_seq > 0
            && sample.pending_import == (head.origin == Origin::RedisPending)
            && durable.generation == sample.generation
            && durable.sequence > 0
            && durable.through_sample_seq >= sample.sample_seq
            && durable.last_second >= sample.sampled_at_s
            && durable.last_second <= head.last_second
            && (durable.generation, durable.sequence) <= (head.generation, head.sequence)
            && sample.process.valid()
            && sample.process.all <= head.totals.all
            && sample.lifetime.as_ref().is_none_or(|counts| {
                counts.valid()
                    && counts.all <= head.totals.all
                    && counts.all >= sample.process.all
                    && counts.sites.keys().eq(sample.process.sites.keys())
            })
    }

    fn follows(&self, previous: &Self) -> bool {
        if self.sample.sampled_at_s <= previous.sample.sampled_at_s {
            return false;
        }
        if self.sample.generation != previous.sample.generation {
            return self.sample.generation > previous.sample.generation;
        }
        if self.sample.sample_seq <= previous.sample.sample_seq {
            return false;
        }
        // A batch may cover several anchors, all with the exact same receipt.
        self.durable == previous.durable
            || (self.durable.sequence > previous.durable.sequence
                && self.sample.sample_seq > previous.durable.through_sample_seq
                && self.sample.sampled_at_s > previous.durable.last_second)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(transparent)]
pub(crate) struct Anchors(Arc<VecDeque<Anchor>>);

impl Anchors {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[cfg(test)]
    pub(super) fn seconds(&self) -> Vec<i64> {
        self.0.iter().map(|a| a.sample.sampled_at_s).collect()
    }

    fn push(&mut self, anchor: Anchor) {
        let entries = Arc::make_mut(&mut self.0);
        if entries.len() == ANCHOR_CAPACITY {
            entries.pop_front();
        }
        entries.push_back(anchor);
    }

    /// Check the stored evidence against the checkpoint before serving it.
    pub(crate) fn valid_for(&self, head: &Checkpoint) -> bool {
        self.0.len() <= ANCHOR_CAPACITY
            && self.0.iter().all(|anchor| anchor.valid_for(head))
            && self
                .0
                .iter()
                .zip(self.0.iter().skip(1))
                .all(|(a, b)| b.follows(a))
    }
}

/// Carried by the writer until commit or verification succeeds. Never read
/// the current sampler to reconstruct a receipt for an older batch.
pub(super) struct Confirmation {
    origin: Origin,
    anchors: Anchors,
    receipt: Receipt,
}

#[derive(Clone, Serialize)]
pub(crate) struct Observation {
    sample: Option<Sample>,
    anchors: Anchors,
    #[serde(skip)]
    pending: VecDeque<Sample>,
    pub(crate) durable: Option<Receipt>,
    #[serde(skip)]
    pub(crate) process: Counts,
    #[serde(skip)]
    sequence: u64,
}

impl Observation {
    /// The ingest endpoint requires both a live sample and a durable checkpoint.
    pub(crate) fn push_cursor(&self) -> Option<(u64, u64)> {
        self.durable?;
        let sample = self.sample.as_ref()?;
        Some((sample.generation, sample.sample_seq))
    }

    pub(super) fn new(hosts: &[String], anchors: Anchors) -> Self {
        let mut process = Counts::default();
        for site in hosts.iter().filter_map(|host| SiteKey::from_host(host)) {
            process.sites.insert(site, 0);
        }
        process.sites.insert(SiteKey::Other, 0);
        Self {
            process,
            sample: None,
            anchors,
            pending: VecDeque::new(),
            durable: None,
            sequence: 0,
        }
    }

    pub(super) fn imported(&mut self) {
        // Do not relabel a pre-import sample with post-import history.
        self.sample = None;
        self.pending.clear();
        self.anchors = Anchors::default();
        self.durable = None;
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
                .get_mut(&site)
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
            if self.pending.len() == ANCHOR_CAPACITY {
                self.pending.pop_front();
            }
            self.pending.push_back(sample.clone());
        }
        self.sample = Some(sample);
    }

    // Capture while the batch is formed. The writer may lag the sampler.
    pub(super) fn stage(&mut self, head: &mut Checkpoint) -> Confirmation {
        let receipt = Receipt {
            generation: head.generation,
            sequence: head.sequence,
            through_sample_seq: self.sequence,
            last_second: head.last_second,
        };
        for sample in self.pending.drain(..) {
            head.anchors.push(Anchor {
                sample,
                durable: receipt,
            });
        }
        Confirmation {
            origin: head.origin,
            anchors: head.anchors.clone(),
            receipt,
        }
    }

    pub(super) fn confirm(&mut self, origin: Origin, written: Confirmation) {
        // Redis may have completed while a pre-import batch was in flight.
        if written.origin == origin {
            self.anchors = written.anchors;
            self.durable = Some(written.receipt);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use super::{ANCHOR_CAPACITY, Anchors, Checkpoint, Observation, Origin, Totals};
    use crate::site::SiteKey;

    fn checkpoint() -> Checkpoint {
        Checkpoint {
            instance_id: "node".into(),
            generation: 3,
            sequence: 1,
            origin: Origin::Local,
            anchors: Anchors::default(),
            totals: Totals {
                all: 90,
                ..Default::default()
            },
            last_second: 3600,
        }
    }

    #[test]
    fn site_keys_preserve_the_wire_format_and_reject_unknown_labels() {
        let host = SiteKey::V1.into_str();
        let mut view = Observation::new(
            &[host.into(), SiteKey::Other.into_str().into()],
            Anchors::default(),
        );
        let delta = Totals {
            all: 9,
            hosts: BTreeMap::from([(host.into(), 5), (SiteKey::Other.into_str().into(), 1)]),
        };
        view.observe(&checkpoint(), &delta);
        let encoded = serde_json::to_vec(&view.process.sites).unwrap();
        let wire: BTreeMap<String, u64> = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(
            wire,
            BTreeMap::from([(host.into(), 5), (SiteKey::Other.into_str().into(), 4)])
        );
        let restored: BTreeMap<SiteKey, u64> = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(restored, view.process.sites);
        let bad = BTreeMap::from([("unknown.invalid", 1)]);
        assert!(
            serde_json::from_slice::<BTreeMap<SiteKey, u64>>(&serde_json::to_vec(&bad).unwrap())
                .is_err()
        );
    }

    #[test]
    fn same_batch_history_process_and_acknowledgement_are_distinct() {
        const UNLISTED: &str = "unlisted";
        let site = SiteKey::V1.into_str();
        let mut view = Observation::new(&[site.into(), UNLISTED.into()], Anchors::default());
        let mut head = checkpoint();
        head.origin = Origin::RedisPending;
        let delta = Totals {
            all: 10,
            hosts: BTreeMap::from([(site.into(), 7), (UNLISTED.into(), 2)]),
        };
        head.totals.add(&delta).unwrap();
        view.observe(&head, &delta);
        let stale = view.stage(&mut head);
        assert!(head.anchors.0[0].sample.pending_import);
        assert!(view.anchors.is_empty());
        view.imported();
        head.origin = Origin::Redis;
        head.totals.all += 500;
        head.anchors = Anchors::default();
        view.confirm(head.origin, stale);
        assert!(view.sample.is_none() && view.anchors.is_empty() && view.durable.is_none());
        for hour in 2..=ANCHOR_CAPACITY + 3 {
            head.last_second = hour as i64 * 3600;
            head.totals.add(&delta).unwrap();
            view.observe(&head, &delta);
        }
        head.sequence += 1;
        let written = view.stage(&mut head);
        head.last_second += 3601;
        view.observe(&head, &Totals::default());
        view.confirm(head.origin, written);
        assert_eq!(view.anchors.0.len(), ANCHOR_CAPACITY);
        assert_eq!(view.anchors.0[0].sample.sampled_at_s, 4 * 3600);
        let last = view.anchors.0.back().unwrap();
        let sample = &last.sample;
        assert_eq!(
            sample.lifetime.as_ref().unwrap().all - sample.process.all,
            590
        );
        assert_eq!(sample.process.sites[&SiteKey::Other], 3 * sample.sample_seq);
        assert_eq!(last.durable.through_sample_seq, sample.sample_seq);
        assert_eq!(view.durable.unwrap().last_second, sample.sampled_at_s);
        assert!(view.anchors.valid_for(&head));
    }

    #[test]
    fn reject_uncovered_mismatched_or_unordered_anchor_evidence() {
        let mut head = checkpoint();
        let mut view = Observation::new(&[], Anchors::default());
        for t in [3600, 7200] {
            head.last_second = t;
            view.observe(&head, &Totals::default());
        }
        view.stage(&mut head);
        assert!(head.anchors.valid_for(&head));
        let reject = |change: fn(&mut super::Anchor)| {
            let mut bad = head.anchors.clone();
            change(&mut Arc::make_mut(&mut bad.0)[1]);
            assert!(!bad.valid_for(&head));
        };
        reject(|a| a.sample.instance_id.push('x'));
        reject(|a| a.sample.sampled_at_s = 3600);
        reject(|a| a.sample.sampled_at_s -= 1);
        reject(|a| a.durable.sequence += 1);
        reject(|a| a.durable.generation -= 1);
        reject(|a| a.durable.last_second -= 1);
        reject(|a| a.durable.through_sample_seq -= 1);
        reject(|a| a.durable.through_sample_seq += 1);
        reject(|a| a.sample.process.all += 1);
        reject(|a| a.sample.pending_import = true);
    }
}
