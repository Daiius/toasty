use crate::{
    Db, Result,
    db::{Connect, Pool, Shared, pool::PoolConfig},
    engine::Engine,
};

use toasty_core::{
    driver::Driver,
    schema::{
        self,
        app::{self, ModelSet},
    },
};

use std::{sync::Arc, time::Duration};

/// Configures the schema and driver for a [`Db`] instance.
///
/// Provide model types with [`models`](Self::models) (using the
/// [`models!`](crate::models!) macro), optionally set a table name prefix with
/// [`table_name_prefix`](Self::table_name_prefix), then call
/// [`connect`](Self::connect) (URL-based) or [`build`](Self::build) (driver
/// instance) to open the database. [`connect_lazy`](Self::connect_lazy) and
/// [`build_lazy`](Self::build_lazy) do the same without connecting up front.
///
/// # Examples
///
/// ```
/// # tokio::runtime::Runtime::new().unwrap().block_on(async {
/// # #[derive(Debug, toasty::Model)]
/// # struct User {
/// #     #[key]
/// #     id: i64,
/// #     name: String,
/// # }
/// let driver = toasty_driver_sqlite::Sqlite::in_memory();
/// let db = toasty::Db::builder()
///     .models(toasty::models!(User))
///     .build(driver)
///     .await
///     .unwrap();
/// # });
/// ```
#[derive(Default)]
pub struct Builder {
    /// Model definitions from macro
    ///
    /// TODO: move this into `core::schema::Builder` after old schema file
    /// implementatin is removed.
    models: app::ModelSet,

    /// Schema builder
    core: schema::Builder,

    /// Connection pool configuration
    pool: PoolConfig,

    /// Leave delete cascades to the database's foreign keys.
    rely_on_database_foreign_keys: bool,
}

impl Builder {
    /// Set the models whose schemas will be included when the database is
    /// built. Related and embedded models are discovered automatically through
    /// field traversal, so you only need to list your entry-point models.
    ///
    /// Use the [`models!`](crate::models!) macro to build a [`ModelSet`] from
    /// your `#[derive(Model)]` types.
    ///
    /// # Examples
    ///
    /// ```
    /// # #[derive(Debug, toasty::Model)]
    /// # struct User {
    /// #     #[key]
    /// #     id: i64,
    /// #     name: String,
    /// # }
    /// let mut builder = toasty::Db::builder();
    /// builder.models(toasty::models!(User));
    /// ```
    pub fn models(&mut self, models: ModelSet) -> &mut Self {
        self.models = models;
        self
    }

    /// Set the table name prefix for all tables
    pub fn table_name_prefix(&mut self, prefix: &str) -> &mut Self {
        self.core.table_name_prefix(prefix);
        self
    }

    /// Set the maximum number of connections the pool will maintain.
    ///
    /// Defaults to `num_cpus * 2`.
    ///
    /// Drivers may cap this below the requested value. For example, an
    /// in-memory SQLite database forces a single connection. When that
    /// happens a warning is emitted and the driver cap is used.
    pub fn max_pool_size(&mut self, max_size: usize) -> &mut Self {
        self.pool.max_size = max_size;
        self
    }

    /// Set the maximum time to wait for a free connection from the pool
    /// before returning an error. Passing `None` disables the timeout,
    /// which is the default.
    pub fn pool_wait_timeout(&mut self, timeout: Option<Duration>) -> &mut Self {
        self.pool.timeouts.wait = timeout;
        self
    }

    /// Set the maximum time allowed for establishing a new database
    /// connection. Passing `None` disables the timeout, which is the
    /// default.
    pub fn pool_create_timeout(&mut self, timeout: Option<Duration>) -> &mut Self {
        self.pool.timeouts.create = timeout;
        self
    }

    /// Configure how often the pool's background sweep pings an idle
    /// connection to detect a silently-broken backend (a database
    /// restart, a load-balancer-closed socket, a session timeout). On
    /// success the connection is returned as most-recently-used; on
    /// failure the pool eagerly pings every other idle connection and
    /// drops the ones that fail, so a single bad result drains every
    /// dead connection in one pass.
    ///
    /// The same eager sweep also fires when a user query observes
    /// [`Error::is_connection_lost`](toasty_core::Error::is_connection_lost)
    /// — so a restart usually costs at most one failed query rather
    /// than one per pooled connection.
    ///
    /// Defaults to `Some(60s)`. Pass `None` to disable the sweep and
    /// rely on passive error-driven recovery only.
    pub fn pool_health_check_interval(&mut self, interval: Option<Duration>) -> &mut Self {
        self.pool.health_check_interval = interval;
        self
    }

    /// Validate every connection with an active ping before handing it
    /// to the caller. Useful for deployments that cannot tolerate even
    /// one failed user query — a public API behind a flaky network, an
    /// idempotent worker that does not implement retry. A failing ping
    /// evicts the connection and the pool reuses another idle slot or
    /// opens a fresh one; the caller sees either a healthy connection
    /// or a clean `connection_pool` error if no slot can be opened
    /// within [`pool_create_timeout`](Self::pool_create_timeout).
    ///
    /// The trade-off is one round-trip per checkout. Combine with a
    /// larger [`max_pool_size`](Self::max_pool_size) if the extra
    /// latency starts queueing requests. Independent of the background
    /// sweep — most deployments want one or the other, but enabling
    /// both is safe.
    ///
    /// Defaults to `false`.
    pub fn pool_pre_ping(&mut self, pre_ping: bool) -> &mut Self {
        self.pool.pre_ping = pre_ping;
        self
    }

    /// Evict any pooled connection older than this duration when the
    /// pool considers reusing it. Useful when an idle timeout on the
    /// server, a load balancer, or a NAT in front of the database
    /// silently closes long-lived sockets — capping the lifetime
    /// bounds how long a connection can survive past such a close.
    ///
    /// The check runs in `recycle` (when the pool considers handing
    /// the connection back out), not in the background. A query that
    /// holds a connection past the cap is allowed to finish; the
    /// connection is evicted on its next return.
    ///
    /// Recommended for any deployment that talks to a remote database:
    /// pick a duration shorter than every idle timeout in the path
    /// (server, load balancer, NAT). 30 minutes works for most clouds.
    ///
    /// Defaults to `None` (no cap).
    pub fn pool_max_connection_lifetime(&mut self, lifetime: Option<Duration>) -> &mut Self {
        self.pool.max_connection_lifetime = lifetime;
        self
    }

    /// Include bound parameter values in the per-query `toasty::query`
    /// tracing event.
    ///
    /// Off by default: parameter values are application data and may
    /// contain secrets (password hashes, personal information). Enable
    /// only when the log destination is trusted. Values are rendered in
    /// a bounded form — long strings are truncated and byte blobs are
    /// summarized by length.
    pub fn log_statement_params(&mut self, enabled: bool) -> &mut Self {
        self.pool.query_log.params = enabled;
        self
    }

    /// Emit the per-query `toasty::query` tracing event at `WARN` instead
    /// of `DEBUG` when a statement takes at least this long, so slow
    /// queries surface in production logs without enabling debug output.
    ///
    /// Defaults to `Some(1s)`. Pass `None` to disable the escalation.
    pub fn slow_statement_threshold(&mut self, threshold: Option<Duration>) -> &mut Self {
        self.pool.query_log.slow_statement_threshold = threshold;
        self
    }

    /// Evict any pooled connection that has been sitting unused for
    /// longer than this duration. Complements
    /// [`pool_max_connection_lifetime`](Self::pool_max_connection_lifetime):
    /// the idle cap targets connections specifically held idle past a
    /// known timeout, the lifetime cap targets all connections
    /// regardless of recent use.
    ///
    /// Checked in `recycle`, not in the background.
    ///
    /// Defaults to `None` (no cap).
    pub fn pool_max_connection_idle_time(&mut self, idle: Option<Duration>) -> &mut Self {
        self.pool.max_connection_idle_time = idle;
        self
    }

    /// Leave delete cascades to the database's `FOREIGN KEY` constraints
    /// where they do exactly what Toasty would do.
    ///
    /// Deleting a row normally makes Toasty delete (or detach) the rows its
    /// `has_one` / `has_many` relations point at, one statement per
    /// relation, before deleting the row itself. When this is enabled and
    /// the database's constraint does the same thing — `ON DELETE CASCADE`
    /// for a required `belongs_to`, `ON DELETE SET NULL` for an optional
    /// one — Toasty sends only the parent's `DELETE` and lets the database
    /// handle the rest.
    ///
    /// A relation is left to the database only when its whole subtree is:
    /// if the children it deletes have relations of their own that the
    /// database would not handle identically (a `RESTRICT` constraint, a
    /// `foreign_key(disabled)` relation, a required `has_one` owner, a
    /// `#[version]` field on rows set to `NULL`), Toasty keeps issuing the
    /// statements for that relation. Relations that are reassigned or
    /// cleared by an update are unaffected.
    ///
    /// Has no effect on drivers that do not create foreign keys
    /// ([`Capability::foreign_keys`](toasty_core::driver::Capability::foreign_keys)
    /// is `false`). Defaults to `false`.
    ///
    /// # Warning
    ///
    /// Toasty decides from the schema it built from your models, not from
    /// the database. It assumes the constraints exist as declared. If the
    /// database lacks them — a migration that adds or changes a constraint
    /// was not applied, the tables were created outside Toasty, or a
    /// constraint was dropped by hand — deletes silently leave orphaned
    /// child rows behind (or fail, if the database has a `RESTRICT`
    /// constraint instead). Enable this only when the database schema is
    /// managed by Toasty's migrations and kept up to date.
    pub fn rely_on_database_foreign_keys(&mut self, enabled: bool) -> &mut Self {
        self.rely_on_database_foreign_keys = enabled;
        self
    }

    /// Build and return the app-level schema from the registered models
    /// without opening a database connection.
    ///
    /// This is useful for tooling that needs the schema without a running
    /// database (e.g., migration generators).
    pub fn build_app_schema(&self) -> Result<app::Schema> {
        app::Schema::from_macro(self.models.clone())
    }

    /// Open a database connection using a URL string.
    ///
    /// The URL scheme selects the driver (`sqlite://`, `postgresql://`,
    /// `mysql://`, `dynamodb://`). The corresponding feature flag must be
    /// enabled.
    ///
    /// # Errors
    ///
    /// Returns an error if the URL cannot be parsed, the scheme is
    /// unsupported or its feature flag is not enabled, or the initial
    /// connection fails.
    ///
    /// # Examples
    ///
    /// ```
    /// # tokio::runtime::Runtime::new().unwrap().block_on(async {
    /// # #[derive(Debug, toasty::Model)]
    /// # struct User {
    /// #     #[key]
    /// #     id: i64,
    /// #     name: String,
    /// # }
    /// # #[cfg(feature = "sqlite")]
    /// let db = toasty::Db::builder()
    ///     .models(toasty::models!(User))
    ///     .connect("sqlite::memory:")
    ///     .await
    ///     .unwrap();
    /// # });
    /// ```
    pub async fn connect(&mut self, url: &str) -> Result<Db> {
        let con = Connect::new(url).await?;
        self.build(con).await
    }

    /// Build a [`Db`] from an already-constructed driver instance.
    ///
    /// Use this instead of [`connect`](Self::connect) when you need to
    /// configure the driver yourself (e.g., an in-memory SQLite database for
    /// tests).
    ///
    /// # Errors
    ///
    /// Returns an error if the driver reports invalid capabilities or the
    /// initial connection cannot be acquired.
    ///
    /// # Examples
    ///
    /// ```
    /// # tokio::runtime::Runtime::new().unwrap().block_on(async {
    /// # #[derive(Debug, toasty::Model)]
    /// # struct User {
    /// #     #[key]
    /// #     id: i64,
    /// #     name: String,
    /// # }
    /// let driver = toasty_driver_sqlite::Sqlite::in_memory();
    /// let db = toasty::Db::builder()
    ///     .models(toasty::models!(User))
    ///     .build(driver)
    ///     .await
    ///     .unwrap();
    /// # });
    /// ```
    pub async fn build(&mut self, driver: impl Driver) -> Result<Db> {
        let db = self.build_lazy(driver).await?;

        // see if we're able to acquire a valid connection
        let conn = db.shared.pool.get(db.shared.clone()).await?;
        std::mem::drop(conn);

        tracing::info!("database ready");
        Ok(db)
    }

    /// Open a database handle from a URL string without connecting to it.
    ///
    /// Like [`connect`](Self::connect), but skips the initial connection
    /// check: the schema is built from the registered models and the
    /// driver's capabilities, and the first connection is opened only when
    /// an operation needs one. Connection errors surface from that first
    /// operation instead of from this call.
    ///
    /// This is useful for tooling that only needs the schema and the
    /// driver's SQL generation, such as `toasty-cli migration generate`.
    ///
    /// # Errors
    ///
    /// Returns an error if the URL cannot be parsed, the scheme is
    /// unsupported or its feature flag is not enabled, or the schema cannot
    /// be built for the driver.
    ///
    /// # Examples
    ///
    /// ```
    /// # tokio::runtime::Runtime::new().unwrap().block_on(async {
    /// # #[derive(Debug, toasty::Model)]
    /// # struct User {
    /// #     #[key]
    /// #     id: i64,
    /// #     name: String,
    /// # }
    /// # #[cfg(feature = "sqlite")]
    /// let db = toasty::Db::builder()
    ///     .models(toasty::models!(User))
    ///     .connect_lazy("sqlite::memory:")
    ///     .await
    ///     .unwrap();
    /// # });
    /// ```
    pub async fn connect_lazy(&mut self, url: &str) -> Result<Db> {
        let con = Connect::new(url).await?;
        self.build_lazy(con).await
    }

    /// Build a [`Db`] from an already-constructed driver instance without
    /// connecting to it.
    ///
    /// Like [`build`](Self::build), but skips the initial connection check.
    /// See [`connect_lazy`](Self::connect_lazy) for details.
    ///
    /// # Errors
    ///
    /// Returns an error if the driver reports invalid capabilities or the
    /// schema cannot be built for the driver.
    ///
    /// # Examples
    ///
    /// ```
    /// # tokio::runtime::Runtime::new().unwrap().block_on(async {
    /// # #[derive(Debug, toasty::Model)]
    /// # struct User {
    /// #     #[key]
    /// #     id: i64,
    /// #     name: String,
    /// # }
    /// let driver = toasty_driver_sqlite::Sqlite::in_memory();
    /// let db = toasty::Db::builder()
    ///     .models(toasty::models!(User))
    ///     .build_lazy(driver)
    ///     .await
    ///     .unwrap();
    /// assert_eq!(db.schema().db.tables.len(), 1);
    /// # });
    /// ```
    pub async fn build_lazy(&mut self, driver: impl Driver) -> Result<Db> {
        tracing::info!(models = self.models.len(), "building database schema");
        let capability = driver.capability();
        capability.validate()?;
        let schema = self.core.build(self.build_app_schema()?, capability)?;

        tracing::info!(tables = schema.db.tables.len(), "schema built successfully");

        let mut engine = Engine::new(Arc::new(schema), capability);
        if self.rely_on_database_foreign_keys {
            engine = engine.rely_on_database_foreign_keys();
        }
        let pool = Pool::new(driver, engine.clone(), self.pool.clone())?;

        let shared = Arc::new(Shared { engine, pool });

        Ok(Db { shared })
    }
}
