//! One redb writer per instance. The independent lease spans reopen after
//! an uncertain commit, including the interval when redb releases its lock.
use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use redb::{
    Database, ReadableDatabase as _, ReadableTable as _, ReadableTableMetadata as _,
    TableDefinition,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest as _, Sha256};
use snafu::{ResultExt as _, ensure};

use super::error::{
    ConflictSnafu, CorruptSnafu, DatabaseResult as _, ExportSnafu, FileSnafu, FormatSnafu,
    LockSnafu, PendingSnafu, StoreError, UnknownSnafu,
};
use super::migration;
use crate::config::StatsCommand;
use crate::directory;
use crate::requests::{Batch, Checkpoint, Origin, Recovery, SLOTS, StatsStore, Totals};

pub(super) const META: TableDefinition<u8, &[u8]> = TableDefinition::new("checkpoint");
const SECONDS: TableDefinition<i64, &[u8]> = TableDefinition::new("seconds");
pub(super) const DATABASE_FILE: &str = "requests.redb";
const LEASE_FILE: &str = ".requests.lock";
pub(super) const CHECKPOINT_KEY: u8 = 0;
const CACHE: usize = 4 * 1024 * 1024;
const SCHEMA: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Header {
    schema: u32,
    head: Checkpoint,
    digest: [u8; 32],
    rows: u64,
}

#[derive(Serialize, Deserialize)]
struct Row {
    generation: u64,
    sequence: u64,
    second: i64,
    delta: Totals,
}

fn encode(record: &impl Serialize) -> Result<Vec<u8>, StoreError> {
    let mut bytes = serde_json::to_vec(record).context(FormatSnafu)?;
    bytes.extend_from_slice(&Sha256::digest(&bytes));
    Ok(bytes)
}

fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, StoreError> {
    ensure!(bytes.len() > 32, CorruptSnafu);
    let (body, checksum) = bytes.split_at(bytes.len() - 32);
    ensure!(&Sha256::digest(body)[..] == checksum, CorruptSnafu);
    serde_json::from_slice(body).context(FormatSnafu)
}

fn header(db: &Database) -> Result<Header, StoreError> {
    let tx = db.begin_read().db()?;
    let table = tx.open_table(META).db()?;
    let entry = table.get(CHECKPOINT_KEY).db()?.ok_or(StoreError::Corrupt)?;
    let record: Header = decode(entry.value())?;
    ensure!(
        record.schema == SCHEMA
            && !record.head.instance_id.is_empty()
            && record.head.last_second >= 0
            && record.rows <= SLOTS as u64
            && record.head.anchors.valid_for(&record.head),
        CorruptSnafu
    );
    Ok(record)
}

fn write_header(db: &Database, header: &Header) -> Result<(), StoreError> {
    let mut tx = db.begin_write().db()?;
    tx.set_durability(redb::Durability::Immediate).db()?;
    tx.open_table(SECONDS).db()?;
    tx.open_table(META)
        .db()?
        .insert(CHECKPOINT_KEY, encode(header)?.as_slice())
        .db()?;
    tx.commit().context(UnknownSnafu)
}

fn initialize(dir: &Path, path: &Path, redis: bool) -> Result<(), StoreError> {
    let (totals, origin) = if dir
        .join(migration::HISTORY_FILE)
        .try_exists()
        .context(FileSnafu)?
    {
        (migration::read(dir)?, Origin::Json)
    } else {
        (
            Totals::default(),
            if redis {
                Origin::RedisPending
            } else {
                Origin::Local
            },
        )
    };
    let temp = tempfile::NamedTempFile::new_in(dir).context(FileSnafu)?;
    let db = Database::builder()
        .set_cache_size(CACHE)
        .create(temp.path())
        .db()?;
    let head = Checkpoint {
        instance_id: format!("{:032x}", rand::random::<u128>()),
        anchors: Default::default(),
        generation: 0,
        sequence: 0,
        last_second: 0,
        totals,
        origin,
    };
    write_header(
        &db,
        &Header {
            schema: SCHEMA,
            head,
            digest: [0; 32],
            rows: 0,
        },
    )?;
    drop(db);
    temp.persist_noclobber(path).context(ExportSnafu)?;
    directory::sync(dir).context(FileSnafu)
}

pub(crate) struct Store {
    db: Option<Database>,
    path: PathBuf,
    _lease: File,
}

impl Store {
    pub(crate) fn open(dir: &Path, redis: bool) -> Result<Self, StoreError> {
        Self::acquire(dir, Some(redis))
    }

    fn acquire(dir: &Path, create: Option<bool>) -> Result<Self, StoreError> {
        directory::create_all(dir).context(FileSnafu)?;
        let lease = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .read(true)
            .open(dir.join(LEASE_FILE))
            .context(FileSnafu)?;
        lease.try_lock().context(LockSnafu)?;
        let path = dir.join(DATABASE_FILE);
        if !path.try_exists().context(FileSnafu)?
            && let Some(redis) = create
        {
            initialize(dir, &path, redis)?;
        }
        let db = Database::builder().set_cache_size(CACHE).open(&path).db()?;
        Ok(Self {
            db: Some(db),
            path,
            _lease: lease,
        })
    }

    fn db(&self) -> Result<&Database, StoreError> {
        self.db.as_ref().ok_or(StoreError::Corrupt)
    }

    fn load(&self) -> Result<(Header, BTreeMap<i64, Totals>), StoreError> {
        let db = self.db()?;
        let record = header(db)?;
        let head = &record.head;
        let mut buckets = BTreeMap::new();
        let mut sum = Totals::default();
        let mut lower = head.last_second - SLOTS;
        let mut previous = (0, 0);
        // Bound both transaction lifetime and temporary bytes while rebuilding.
        loop {
            let page = {
                let tx = db.begin_read().db()?;
                let table = tx.open_table(SECONDS).db()?;
                ensure!(table.len().db()? == record.rows, CorruptSnafu);
                table
                    .range(lower + 1..=head.last_second)
                    .db()?
                    .take(512)
                    .map(|item| {
                        let (k, v) = item.db()?;
                        Ok((k.value(), v.value().to_vec()))
                    })
                    .collect::<Result<Vec<_>, StoreError>>()?
            };
            let done = page.len() < 512;
            for (second, bytes) in page {
                let row: Row = decode(&bytes)?;
                let stamp = (row.generation, row.sequence);
                ensure!(
                    second == row.second
                        && second > 0
                        && row.sequence > 0
                        && row.generation > 0
                        && stamp >= previous
                        && stamp <= (head.generation, head.sequence),
                    CorruptSnafu
                );
                sum.add(&row.delta).map_err(|_| StoreError::Corrupt)?;
                buckets.insert(second, row.delta);
                lower = second;
                previous = stamp;
            }
            if done || lower == head.last_second {
                break;
            }
        }
        ensure!(
            head.totals.includes(&sum)
                && buckets.len() as u64 == record.rows
                && buckets.keys().next_back().copied().unwrap_or_default() == head.last_second,
            CorruptSnafu
        );
        Ok((record, buckets))
    }
}

fn advance(db: &Database, record: &mut Header) -> Result<(), StoreError> {
    record.head.generation = record
        .head
        .generation
        .checked_add(1)
        .ok_or(StoreError::Conflict)?;
    record.head.sequence = 0;
    record.digest = [0; 32];
    write_header(db, record)
}

pub(crate) fn maintenance(dir: &Path, command: StatsCommand) -> Result<(), StoreError> {
    let store = Store::acquire(dir, None)?;
    let (mut record, _) = store.load()?;
    ensure!(record.head.origin != Origin::RedisPending, PendingSnafu);
    match command {
        StatsCommand::Export => migration::export(dir, &record.head.totals),
        StatsCommand::Import => {
            let totals = migration::read(dir)?;
            ensure!(totals.includes(&record.head.totals), ConflictSnafu);
            record.head.totals = totals;
            record.head.origin = Origin::Json;
            record.head.anchors = Default::default();
            advance(store.db()?, &mut record)
        }
    }
}

fn digest(batch: &Batch) -> Result<[u8; 32], StoreError> {
    Ok(Sha256::digest(serde_json::to_vec(batch).context(FormatSnafu)?).into())
}

// Absolute totals make retries safe only after matching the exact writer,
// sequence and canonical (sorted map) payload.
fn acknowledged(record: &Header, batch: &Batch, hash: [u8; 32]) -> Result<bool, StoreError> {
    let old = &record.head;
    let new = &batch.head;
    ensure!(
        old.instance_id == new.instance_id && old.generation == new.generation && new.sequence > 0,
        ConflictSnafu
    );
    if old.sequence == new.sequence {
        ensure!(record.digest == hash, ConflictSnafu);
        return Ok(true);
    }
    ensure!(
        old.sequence.checked_add(1) == Some(new.sequence)
            && new.totals.includes(&old.totals)
            && new.last_second >= old.last_second
            && (old.origin == new.origin
                || (old.origin == Origin::RedisPending && new.origin == Origin::Redis)),
        ConflictSnafu
    );
    Ok(false)
}

impl StatsStore for Store {
    type Error = StoreError;

    fn recover(&mut self) -> Result<Recovery, StoreError> {
        let (mut record, buckets) = self.load()?;
        advance(self.db()?, &mut record)?;
        Ok(Recovery {
            head: record.head,
            buckets,
        })
    }

    fn verify(&mut self, batch: &Batch) -> Result<bool, StoreError> {
        drop(self.db.take());
        self.db = Some(
            Database::builder()
                .set_cache_size(CACHE)
                .open(&self.path)
                .db()?,
        );
        acknowledged(&header(self.db()?)?, batch, digest(batch)?)
    }

    fn commit(&mut self, batch: &Batch) -> Result<(), StoreError> {
        let db = self.db()?;
        let mut record = header(db)?;
        let hash = digest(batch)?;
        if acknowledged(&record, batch, hash)? {
            return Ok(());
        }
        let head = &batch.head;
        ensure!(head.anchors.valid_for(head), ConflictSnafu);
        let cutoff = head.last_second - SLOTS;
        ensure!(
            batch
                .buckets
                .keys()
                .next_back()
                .copied()
                .unwrap_or(record.head.last_second)
                == head.last_second,
            ConflictSnafu
        );
        // Never acknowledge a batch whose buckets exceed its new totals.
        let mut minimum = record.head.totals.clone();
        for delta in batch.buckets.values() {
            minimum.add(delta).map_err(|_| StoreError::Conflict)?;
        }
        ensure!(head.totals.includes(&minimum), ConflictSnafu);
        let mut tx = db.begin_write().db()?;
        tx.set_durability(redb::Durability::Immediate).db()?;
        {
            let mut table = tx.open_table(SECONDS).db()?;
            table.retain_in(..=cutoff, |_, _| false).db()?;
            for (&second, delta) in &batch.buckets {
                ensure!(
                    second > record.head.last_second && second > cutoff,
                    ConflictSnafu
                );
                let row = Row {
                    generation: head.generation,
                    sequence: head.sequence,
                    second,
                    delta: delta.clone(),
                };
                table.insert(second, encode(&row)?.as_slice()).db()?;
            }
            record.rows = table.len().db()?;
        }
        record.digest = hash;
        record.head.clone_from(head);
        tx.open_table(META)
            .db()?
            .insert(CHECKPOINT_KEY, encode(&record)?.as_slice())
            .db()?;
        tx.commit().context(UnknownSnafu)
    }
}
