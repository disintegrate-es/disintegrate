//! Database initialization and migration utilities for the `PgEventStore`.
//!
//! This module provides helpers to:
//! - initialize the PostgreSQL schema for a fresh deployment
//! - apply schema migrations when upgrading versions
//!
//! The migrator is typically executed during application startup or via
//! dedicated administrative tooling.
use disintegrate::{DomainIdInfo, Event};
use disintegrate_serde::Serde;
use sqlx::AssertSqlSafe;

use crate::PgEventStore;

/// The column names the `event` table uses for its own bookkeeping.
///
/// A domain identifier cannot be named after one of them, otherwise its column would clash
/// with an existing one. The `Event` derive rejects them at compile time and
/// [`Migrator::init_event_store`] rejects them at startup.
pub const RESERVED_DOMAIN_ID_NAMES: &[&str] = &["event_id", "payload", "event_type", "inserted_at"];

/// PostgreSQL Migrator error.
#[derive(thiserror::Error, Debug)]
pub enum Error {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    /// A domain identifier is named after a column reserved by the event store.
    #[error("`{0}` is a reserved domain identifier name. Please use a different name")]
    ReservedDomainIdName(String),
}

/// Helper for initializing and migrating the `PgEventStore` database schema.
///
/// `Migrator` encapsulates the logic required to:
/// - initialize the database for a fresh deployment
/// - apply schema migrations when upgrading between versions
///
/// It is intended to be used during application startup or in dedicated
/// maintenance / administration workflows.
pub struct Migrator<E, S>
where
    E: Event + Clone,
    S: Serde<E> + Send + Sync,
{
    event_store: PgEventStore<E, S>,
}

impl<E, S> Migrator<E, S>
where
    E: Event + Clone,
    S: Serde<E> + Send + Sync,
{
    pub fn new(event_store: PgEventStore<E, S>) -> Self {
        Self { event_store }
    }

    /// Init `PgEventStore` database
    pub async fn init_event_store(&self) -> Result<(), Error> {
        sqlx::query(include_str!("event_store/sql/seq_event_event_id.sql"))
            .execute(&self.event_store.pool)
            .await?;
        sqlx::query(include_str!("event_store/sql/table_event.sql"))
            .execute(&self.event_store.pool)
            .await?;
        sqlx::query(include_str!("event_store/sql/idx_event_type.sql"))
            .execute(&self.event_store.pool)
            .await?;
        sqlx::query(include_str!(
            "event_store/sql/fn_event_store_current_epoch.sql"
        ))
        .execute(&self.event_store.pool)
        .await?;
        sqlx::query(include_str!(
            "event_store/sql/fn_event_store_begin_epoch.sql"
        ))
        .execute(&self.event_store.pool)
        .await?;
        for domain_id in E::SCHEMA.domain_ids {
            if RESERVED_DOMAIN_ID_NAMES.contains(&domain_id.ident) {
                return Err(Error::ReservedDomainIdName(domain_id.ident.to_string()));
            }
            self.add_domain_id_column("event", domain_id).await?;
        }
        Ok(())
    }

    /// Init `PgEventListener` database
    pub async fn init_listener(&self) -> Result<(), Error> {
        sqlx::query(include_str!("listener/sql/table_event_listener.sql"))
            .execute(&self.event_store.pool)
            .await?;
        sqlx::query(include_str!("listener/sql/fn_notify_event_listener.sql"))
            .execute(&self.event_store.pool)
            .await?;
        sqlx::query(include_str!(
            "listener/sql/trigger_notify_event_listener.sql"
        ))
        .execute(&self.event_store.pool)
        .await?;
        Ok(())
    }

    /// Migrate the database from version 2.1.0 to version 3.0.0
    ///
    /// Backward compatible migration replacing `HASH` indexes with `BTREE` indexes
    /// to improve performance.
    pub async fn migrate_v2_1_0_to_v3_0_0(&self) -> Result<(), Error> {
        self.migrate_hash_index_to_btree("idx_event_sequence_type", "event_sequence", "event_type")
            .await?;

        self.migrate_hash_index_to_btree("idx_events_type", "event", "event_type")
            .await?;

        for domain_id in E::SCHEMA.domain_ids {
            let column_name = domain_id.ident;

            self.migrate_hash_index_to_btree(
                &format!("idx_event_{column_name}"),
                "event",
                &column_name,
            )
            .await?;
            self.migrate_hash_index_to_btree(
                &format!("idx_event_sequence_{column_name}"),
                "event_sequence",
                &column_name,
            )
            .await?;
        }
        Ok(())
    }

    /// Migrate the database from version 3.x.x to version 4.0.0
    pub async fn migrate_v3_x_x_to_v4_0_0(&self) -> Result<(), Error> {
        // The sequence starts at 1, so an empty table must reset it to 1 without marking it as
        // called: the next event id is then 1.
        sqlx::query(
            "SELECT setval('seq_event_event_id', COALESCE(MAX(event_id), 1), MAX(event_id) IS NOT NULL) FROM event",
        )
        .execute(&self.event_store.pool)
        .await?;
        sqlx::query(
            "ALTER TABLE event ALTER COLUMN event_id SET DEFAULT nextval('seq_event_event_id')",
        )
        .execute(&self.event_store.pool)
        .await?;
        Ok(())
    }

    async fn add_domain_id_column(
        &self,
        table: &str,
        domain_id: &DomainIdInfo,
    ) -> Result<(), Error> {
        let column_name = domain_id.ident;
        let sql_type = match domain_id.type_info {
            disintegrate::IdentifierType::String => "TEXT",
            disintegrate::IdentifierType::i64 => "BIGINT",
            disintegrate::IdentifierType::Uuid => "UUID",
        };
        sqlx::query(AssertSqlSafe(format!(
            "ALTER TABLE {table} ADD COLUMN IF NOT EXISTS {column_name} {sql_type}"
        )))
        .execute(&self.event_store.pool)
        .await?;

        sqlx::query(AssertSqlSafe(format!(
            "CREATE INDEX IF NOT EXISTS idx_{table}_{column_name} ON {table} ({column_name}) WHERE {column_name} IS NOT NULL"
        )))
        .execute(&self.event_store.pool)
        .await?;
        Ok(())
    }

    async fn migrate_hash_index_to_btree(
        &self,
        index_name: &str,
        table: &str,
        column: &str,
    ) -> Result<(), Error> {
        let index_type: Option<String> = sqlx::query_scalar("SELECT am.amname AS index_type FROM pg_class c JOIN pg_am am ON am.oid = c.relam WHERE c.relname = $1")
        .bind(index_name)
        .fetch_optional(&self.event_store.pool)
        .await?;

        if index_type.is_some_and(|ty| ty == "hash") {
            // A concurrent build that failed leaves an invalid index behind. Drop it first,
            // otherwise a retry would skip the build and rename the invalid index into place.
            sqlx::query(AssertSqlSafe(format!(
                "DROP INDEX CONCURRENTLY IF EXISTS {index_name}_tmp"
            )))
            .execute(&self.event_store.pool)
            .await?;

            // Built concurrently so that the migration does not block writes on a table
            // that is, by definition, already populated.
            sqlx::query(AssertSqlSafe(format!(
                "CREATE INDEX CONCURRENTLY {index_name}_tmp ON {table} ({column})"
            )))
            .execute(&self.event_store.pool)
            .await?;

            sqlx::query(AssertSqlSafe(format!(
                "DROP INDEX CONCURRENTLY {index_name}"
            )))
            .execute(&self.event_store.pool)
            .await?;

            sqlx::query(AssertSqlSafe(format!(
                "ALTER INDEX {index_name}_tmp RENAME TO  {index_name}"
            )))
            .execute(&self.event_store.pool)
            .await?;
        }

        Ok(())
    }
}
