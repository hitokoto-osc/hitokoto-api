use std::fs;

use super::{Store, StoreError, maintenance};
use crate::config::StatsCommand;
use crate::requests::{Batch, Origin, SLOTS, StatsStore, Totals};

#[test]
fn expired_checkpoint_restores_only_the_baseline() {
    use crate::config::Requests;
    use crate::requests::Service;
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path(), false).unwrap();
    let batch = next_batch(&mut store);
    store.commit(&batch).unwrap();
    drop(store);
    let service =
        Service::new(Store::open(tmp.path(), false).unwrap(), Requests::default()).unwrap();
    let data = serde_json::to_value(service.subscribe().borrow().render(true)).unwrap();
    assert_eq!(data["all"]["total"], 3);
    assert_eq!(data["all"]["past_day"], 0);
    assert_eq!(data["coverage"]["all"]["past_day"], 0);
}

fn next_batch(store: &mut Store) -> Batch {
    let mut head = store.recover().unwrap().head;
    head.sequence = 1;
    head.totals.all += 3;
    head.last_second += 3;
    Batch {
        buckets: [(
            head.last_second,
            Totals {
                all: 3,
                ..Totals::default()
            },
        )]
        .into(),
        head,
    }
}

#[test]
fn lease_replay_fencing_and_ambiguous_ack() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut store = Store::open(dir, false).unwrap();
    assert!(matches!(
        Store::open(dir, false),
        Err(StoreError::Lock { .. })
    ));
    let batch = next_batch(&mut store);
    assert!(!store.verify(&batch).unwrap());
    store.commit(&batch).unwrap();
    assert!(store.verify(&batch).unwrap());
    store.commit(&batch).unwrap();
    let mut bad = batch.clone();
    bad.head.totals.all += 1;
    assert!(matches!(store.commit(&bad), Err(StoreError::Conflict)));
    bad.head.sequence += 2;
    assert!(matches!(store.commit(&bad), Err(StoreError::Conflict)));
    bad.head.instance_id.push('x');
    bad.head.sequence -= 1;
    assert!(matches!(store.commit(&bad), Err(StoreError::Conflict)));
    drop(store);
    let mut reopened = Store::open(dir, false).unwrap();
    let restored = reopened.recover().unwrap();
    assert_eq!(restored.buckets, batch.buckets);
    assert_eq!(restored.head.totals.all, 3);
    assert_eq!(restored.head.instance_id, batch.head.instance_id);
    assert!(matches!(reopened.commit(&batch), Err(StoreError::Conflict)));
    let mut fresh = next_batch(&mut reopened);
    fresh.buckets.clear();
    fresh.head.last_second = 3 + SLOTS;
    fresh
        .buckets
        .insert(fresh.head.last_second, Totals::default());
    reopened.commit(&fresh).unwrap();
    let after = reopened.recover().unwrap();
    assert_eq!(after.buckets, fresh.buckets);
    assert_eq!(after.head.totals.all, 6);
}

#[test]
fn json_precedes_redis_then_reimport_is_explicit_and_absolute() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let path = dir.join("requests.json");
    fs::write(&path, r#"{"all":100,"hosts":{"a":42},"saved_at":"v2"}"#).unwrap();
    let mut store = Store::open(dir, true).unwrap();
    let batch = next_batch(&mut store);
    assert_eq!(batch.head.origin, Origin::Json);
    store.commit(&batch).unwrap();
    drop(store);
    maintenance(dir, StatsCommand::Export).unwrap();
    let mut totals = super::migration::read(dir).unwrap();
    assert_eq!(totals.all, 103);
    assert_eq!(totals.hosts["a"], 42);
    totals.all = 200;
    fs::write(&path, serde_json::to_vec(&totals).unwrap()).unwrap();
    assert_eq!(
        Store::open(dir, true)
            .unwrap()
            .recover()
            .unwrap()
            .head
            .totals
            .all,
        103
    );
    for _ in 0..2 {
        maintenance(dir, StatsCommand::Import).unwrap();
    }
    let restored = Store::open(dir, false).unwrap().recover().unwrap();
    assert_eq!(restored.head.totals, totals);
    assert_eq!(restored.buckets, batch.buckets);
    fs::write(&path, r#"{"all":0}"#).unwrap();
    assert!(matches!(
        maintenance(dir, StatsCommand::Import),
        Err(StoreError::Conflict)
    ));
}

#[test]
fn bad_source_and_damaged_store_never_reinitialize() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let path = dir.join("requests.redb");
    fs::write(dir.join("requests.json"), b"{").unwrap();
    assert!(Store::open(dir, false).is_err());
    assert!(!path.exists());
    fs::write(dir.join("requests.json"), br#"{"all":20}"#).unwrap();
    fs::write(&path, b"damaged").unwrap();
    assert!(Store::open(dir, false).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"damaged");
}

#[test]
fn aborted_transaction_and_corrupt_checkpoint() {
    use redb::{Database, TableDefinition};
    const META: TableDefinition<u8, &[u8]> = TableDefinition::new("checkpoint");
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut store = Store::open(dir, false).unwrap();
    let batch = next_batch(&mut store);
    store.commit(&batch).unwrap();
    drop(store);
    for abort in [true, false] {
        let db = Database::open(dir.join("requests.redb")).unwrap();
        let tx = db.begin_write().unwrap();
        tx.open_table(META)
            .unwrap()
            .insert(0, b"bad".as_slice())
            .unwrap();
        if abort {
            tx.abort().unwrap();
        } else {
            tx.commit().unwrap();
        }
        drop(db);
        let recovered = Store::open(dir, false).unwrap().recover();
        if abort {
            assert_eq!(recovered.unwrap().buckets, batch.buckets);
        } else {
            assert!(matches!(recovered, Err(StoreError::Corrupt)));
        }
    }
}

#[test]
fn pending_redis_blocks_export_and_survives_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut store = Store::open(dir, true).unwrap();
    let batch = next_batch(&mut store);
    store.commit(&batch).unwrap();
    drop(store);
    assert!(matches!(
        maintenance(dir, StatsCommand::Export),
        Err(StoreError::Pending)
    ));
    let restored = Store::open(dir, false).unwrap().recover().unwrap();
    assert_eq!(restored.head.origin, Origin::RedisPending);
    assert_eq!(restored.head.totals.all, 3);
}
