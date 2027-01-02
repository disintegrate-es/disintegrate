use std::error::Error as StdError;
use thiserror::Error;

use crate::migrator;

/// Represents all the ways a method can fail within Disintegrate Postgres.
#[derive(Error, Debug)]
pub enum Error {
    /// Error returned from the migrator.
    #[error(transparent)]
    Migration(#[from] migrator::Error),
    /// Error returned from the database.
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    /// An error occurred while deserializing an event payload.
    #[error(transparent)]
    Deserialization(#[from] disintegrate_serde::Error),
    /// An error occurred while acquiring an append permit.
    #[error(transparent)]
    AppendPermit(#[from] tokio::sync::AcquireError),
    /// An error occurred while mapping the event store event to the query event
    #[error("unable to map the event store event to the query event: {0}")]
    QueryEventMapping(#[source] Box<dyn StdError + 'static + Send + Sync>),
    // An error occurred while attempting to persist events using an outdated version of the event set.
    ///
    /// This error indicates that another process has inserted a new event that was not included in the event stream query
    /// used to make the current business decision. The event store's state has changed, potentially affecting the decision-making process.
    #[error("concurrent modification error")]
    Concurrency,
}

/// Maps a database error to an event store error.
///
/// A serialization failure (`40001`) of a `SERIALIZABLE` transaction becomes
/// [`Error::Concurrency`]; any other error becomes [`Error::Database`]. Postgres can abort any
/// statement of the transaction with `40001`, not only the commit, so every statement of an
/// append must go through this.
pub(crate) fn map_database_err(err: sqlx::Error) -> Error {
    if let sqlx::Error::Database(ref description) = err {
        if description.code().as_deref() == Some("40001") {
            return Error::Concurrency;
        }
    }
    Error::Database(err)
}
