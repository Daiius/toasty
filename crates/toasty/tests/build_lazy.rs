//! `Builder::build_lazy` builds the schema without opening a connection,
//! while `Builder::build` still fails fast when the database is unreachable.

use std::borrow::Cow;

use async_trait::async_trait;
use toasty_core::{
    Result,
    driver::{Capability, ConnectContext, Connection, Driver},
    schema::{db::Migration, diff},
};

#[derive(Debug, toasty::Model)]
struct User {
    #[key]
    #[auto]
    id: u64,
    name: String,
}

/// A driver whose database is never reachable. Schema building and SQL
/// generation are delegated to SQLite; every connection attempt fails.
#[derive(Debug)]
struct UnreachableDriver {
    inner: toasty_driver_sqlite::Sqlite,
}

impl UnreachableDriver {
    fn new() -> Self {
        Self {
            inner: toasty_driver_sqlite::Sqlite::in_memory(),
        }
    }
}

#[async_trait]
impl Driver for UnreachableDriver {
    fn url(&self) -> Cow<'_, str> {
        self.inner.url()
    }

    fn capability(&self) -> &'static Capability {
        self.inner.capability()
    }

    async fn connect(&self, _cx: &ConnectContext) -> Result<Box<dyn Connection>> {
        Err(toasty_core::Error::connection_lost(std::io::Error::other(
            "database is unreachable",
        )))
    }

    fn generate_migration(&self, diff: &diff::Schema<'_>) -> Migration {
        self.inner.generate_migration(diff)
    }

    async fn reset_db(&self) -> Result<()> {
        unreachable!("reset_db is not called by these tests")
    }
}

#[tokio::test]
async fn build_fails_when_database_is_unreachable() {
    let res = toasty::Db::builder()
        .models(toasty::models!(User))
        .build(UnreachableDriver::new())
        .await;
    assert!(res.is_err());
}

#[tokio::test]
async fn build_lazy_does_not_connect() {
    let db = toasty::Db::builder()
        .models(toasty::models!(User))
        .build_lazy(UnreachableDriver::new())
        .await
        .unwrap();

    let tables = &db.schema().db.tables;
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].name, "users");

    // SQL generation needs only the driver, not a connection.
    let empty = toasty::schema::db::Schema::default();
    let hints = diff::RenameHints::default();
    let schema_diff = diff::Schema::from(&empty, &db.schema().db, &hints);
    let Migration::Sql(sql) = db.driver().generate_migration(&schema_diff);
    assert!(sql.contains("CREATE TABLE"), "{sql}");
}

#[tokio::test]
async fn build_lazy_reports_connection_errors_on_first_use() {
    let mut db = toasty::Db::builder()
        .models(toasty::models!(User))
        .build_lazy(UnreachableDriver::new())
        .await
        .unwrap();

    let res = User::create().name("alice").exec(&mut db).await;
    assert!(res.is_err());
}
