use snafu::{ResultExt as _, Snafu};

#[derive(Debug, Snafu)]
#[snafu(visibility(pub(super)))]
pub enum StoreError {
    #[snafu(display("statistics directory unavailable"))]
    File { source: std::io::Error },
    #[snafu(display("statistics writer already active or lock unavailable"))]
    Lock { source: std::fs::TryLockError },
    #[snafu(display("statistics database unavailable"))]
    Database { source: redb::Error },
    #[snafu(display("statistics commit outcome unknown"))]
    Unknown { source: redb::CommitError },
    #[snafu(display("invalid statistics record"))]
    Format { source: serde_json::Error },
    #[snafu(display("damaged or incompatible statistics checkpoint"))]
    Corrupt,
    #[snafu(display("statistics writer, batch or totals conflict"))]
    Conflict,
    #[snafu(display("statistics migration would overwrite pending history"))]
    Pending,
    #[snafu(display("statistics export unavailable"))]
    Export { source: tempfile::PersistError },
}

pub(super) trait DatabaseResult<T> {
    fn db(self) -> Result<T, StoreError>;
}

impl<T, E: Into<redb::Error>> DatabaseResult<T> for Result<T, E> {
    fn db(self) -> Result<T, StoreError> {
        self.map_err(Into::into).context(DatabaseSnafu)
    }
}
