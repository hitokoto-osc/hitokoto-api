//! Local bundle adapter. Stream validation belongs here, indexing does not perform I/O.

use std::collections::HashSet;
use std::path::Path;

use futures_util::StreamExt;
use hitokoto_bundle_parser::{Bundle, OpenOptions, ParseError, source::FsSource};
use hitokoto_bundle_schema::v1::{RecordPath, VersionData};
use serde::Deserialize;
use snafu::{ResultExt as _, Snafu, ensure};
use tokio::task::{self, JoinError};

use crate::index::{Category, IndexError, IndexedSentences, Integrity, Metadata, Payload, Record};

#[derive(Clone, Copy, Default, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema, serde::Serialize))]
#[serde(rename_all = "lowercase")]
pub(crate) enum IntegrityMode {
    #[default]
    Required,
    Auto,
}

#[derive(Debug, Snafu)]
pub enum LoadError {
    #[snafu(display("invalid local bundle during {stage}"))]
    Parse {
        stage: &'static str,
        source: ParseError,
    },
    #[snafu(display("required integrity expects a SHA-256 digest and size for every file"))]
    MissingIntegrity,
    #[snafu(display("unsafe or duplicate bundle file"))]
    InvalidPath,
    #[snafu(display("cannot inspect bundle path"))]
    Metadata { source: std::io::Error },
    #[snafu(display("incomplete category stream"))]
    Incomplete,
    #[snafu(display("cannot encode sentence"))]
    Encode { source: serde_json::Error },
    #[snafu(display("index construction task failed"))]
    Task { source: JoinError },
    #[snafu(display("cannot build index: {source}"))]
    Index { source: IndexError },
}

pub(crate) fn integrity(
    version: &VersionData,
    mode: IntegrityMode,
) -> Result<Integrity, LoadError> {
    let index = &version.categories;
    let fields = usize::from(index.sha256.is_some())
        + usize::from(index.size.is_some())
        + version
            .sentences
            .iter()
            .map(|r| usize::from(r.sha256.is_some()) + usize::from(r.size.is_some()))
            .sum::<usize>();
    let integrity = if fields == 2 * (version.sentences.len() + 1) {
        Integrity::Sha256
    } else if matches!(mode, IntegrityMode::Required) {
        return MissingIntegritySnafu.fail();
    } else if fields == 0 {
        Integrity::None
    } else {
        tracing::warn!("local bundle has partial integrity metadata");
        Integrity::Partial
    };
    Ok(integrity)
}

/// Reserve the index name and reject aliases before opening any record.
pub(crate) fn paths(version: &VersionData) -> Result<Vec<RecordPath<'_>>, LoadError> {
    let mut seen = HashSet::from([String::from("version.json")]);
    std::iter::once(&version.categories.path)
        .chain(version.sentences.iter().map(|r| &r.path))
        .map(|raw| {
            let path = RecordPath::try_from(raw.as_str()).map_err(|_| LoadError::InvalidPath)?;
            let relative = path.as_relative();
            ensure!(
                !relative.split('/').any(|part| part.ends_with(['.', ' ']))
                    && seen.insert(relative.to_ascii_lowercase()),
                InvalidPathSnafu
            );
            Ok(path)
        })
        .collect()
}

/// Snapshot directories are private to a single writer. Do not follow links in
/// imported bundles, including a link in an intermediate directory.
pub(crate) async fn check_file(root: &Path, relative: &str) -> Result<(), LoadError> {
    let mut file = root.to_path_buf();
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        file.push(part);
        let meta = tokio::fs::symlink_metadata(&file)
            .await
            .context(MetadataSnafu)?;
        ensure!(
            if parts.peek().is_none() {
                meta.is_file()
            } else {
                meta.is_dir()
            },
            InvalidPathSnafu
        );
    }
    Ok(())
}

/// A manifest and its local source. Only one category is materialized at a time.
pub(crate) struct SentenceBundle {
    source: Bundle<FsSource>,
    meta: Metadata,
}

impl SentenceBundle {
    pub(crate) async fn open(root: &Path, mode: IntegrityMode) -> Result<Self, LoadError> {
        check_file(root, "version.json").await?;
        let source = Bundle::open(FsSource::new(root), OpenOptions::default())
            .await
            .context(ParseSnafu { stage: "manifest" })?;
        let version = source.version();
        let integrity = integrity(version, mode)?;
        for path in paths(version)? {
            check_file(root, path.as_relative()).await?;
        }
        let categories = source.categories().await.context(ParseSnafu {
            stage: "categories",
        })?;
        let keys: HashSet<_> = categories.iter().map(|c| &c.key).collect();
        if keys.len() != version.sentences.len()
            || version.sentences.iter().any(|r| !keys.contains(&r.key))
        {
            tracing::warn!("status and query manifests list different categories");
        }
        let meta = Metadata {
            protocol_version: version.protocol_version.clone(),
            bundle_version: version.bundle_version.clone(),
            updated_at: version.updated_at,
            synced_at: None,
            category_names: categories
                .iter()
                .map(|c| (c.key.clone(), c.name.clone()))
                .collect(),
            integrity,
            categories: categories.into_iter().map(|c| c.key).collect(),
        };
        Ok(Self { source, meta })
    }

    /// Every stream is provisional until EOF. An error discards all prepared categories.
    pub(crate) async fn into_index(self) -> Result<IndexedSentences, LoadError> {
        let records = &self.source.version().sentences;
        let mut entries = Vec::with_capacity(records.len());
        for record in records {
            let mut stream = self
                .source
                .sentences(&record.key)
                .await
                .context(ParseSnafu {
                    stage: "open category",
                })?;
            let mut sentences = Vec::new();
            while let Some(sentence) = stream.next().await {
                sentences.push(sentence.context(ParseSnafu {
                    stage: "read category",
                })?);
            }
            ensure!(stream.summary().is_some(), IncompleteSnafu);
            // Await each job before opening the next file to limit peak scratch space.
            let category = task::spawn_blocking(move || {
                let mut rows = Vec::with_capacity(sentences.len());
                for sentence in sentences {
                    let json = serde_json::to_vec(&sentence).context(EncodeSnafu)?;
                    rows.push(Record {
                        id: sentence.id,
                        length: sentence.length,
                        payload: Payload {
                            json: json.into_boxed_slice().into(),
                            text: sentence.hitokoto.into(),
                        },
                    });
                }
                Category::build(rows).context(IndexSnafu)
            })
            .await
            .context(TaskSnafu)??;
            entries.push((record.key.clone(), category));
        }
        IndexedSentences::build(self.meta, entries).context(IndexSnafu)
    }
}
