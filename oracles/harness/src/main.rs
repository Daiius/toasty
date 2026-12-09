//! Runs `on_delete` histories for the oracles in `oracles/src`.
//!
//! Reads one JSON request per line on stdin and answers one JSON line on
//! stdout. A request names a backend, the rows to create, and the actions to
//! run; the answer gives, for each action, its result and every row of every
//! table afterwards. The harness decides nothing: the oracles compare.
//!
//! Built with `--features schemata`, the engine's `on_delete` code carries
//! every mutant (see `../schemata`), and the environment picks one:
//! `SCHEMATA_ACTIVE` (a mutant id), `SCHEMATA_BUDGET` (sites a request may
//! pass) and `SCHEMATA_RECORD` (a file to which the harness appends, on exit,
//! the sites reached and infected and the most sites one request passed).
//!
//! The schema is fixed (the attributes are compile-time). It places each
//! `on_delete` action at each depth that matters:
//!
//! ```text
//! R ─┬─ Kc cascade ─┬─ Gc cascade ─┬─ Hc cascade
//!    │              │              └─ Hr restrict
//!    │              ├─ Gn set_null
//!    │              ├─ Gr restrict
//!    │              └─ Gd set_default(0)
//!    ├─ Kn set_null ─── Gk cascade
//!    ├─ Kd set_default(0)
//!    ├─ Kr restrict
//!    ├─ Kx no_action
//!    ├─ Vn set_null, with #[version]
//!    ├─ Ku cascade, with no has_many on R
//!    ├─ Kq cascade, through R's non-unique `code` (no database constraint)
//!    └─ Kz foreign_key(disabled)
//! ```

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Debug, toasty::Model)]
struct R {
    #[key]
    id: i64,
    /// `id + 10`; referenced by `Kq`. Not unique, so the database gets no
    /// constraint for `Kq` and the engine carries out its `on_delete`.
    #[index]
    code: i64,
    #[has_many(pair = p)]
    kcs: toasty::Deferred<Vec<Kc>>,
    #[has_many(pair = p)]
    kns: toasty::Deferred<Vec<Kn>>,
    #[has_many(pair = p)]
    kds: toasty::Deferred<Vec<Kd>>,
    #[has_many(pair = p)]
    krs: toasty::Deferred<Vec<Kr>>,
    #[has_many(pair = p)]
    kxs: toasty::Deferred<Vec<Kx>>,
    #[has_many(pair = p)]
    vns: toasty::Deferred<Vec<Vn>>,
    #[has_many(pair = p)]
    kqs: toasty::Deferred<Vec<Kq>>,
}

#[derive(Debug, toasty::Model)]
struct Kc {
    #[key]
    id: i64,
    #[index]
    p_id: i64,
    #[belongs_to(key = p_id, references = id, foreign_key(on_delete = cascade))]
    p: toasty::Deferred<R>,
    #[has_many(pair = p)]
    gcs: toasty::Deferred<Vec<Gc>>,
    #[has_many(pair = p)]
    gns: toasty::Deferred<Vec<Gn>>,
    #[has_many(pair = p)]
    grs: toasty::Deferred<Vec<Gr>>,
    #[has_many(pair = p)]
    gds: toasty::Deferred<Vec<Gd>>,
}

#[derive(Debug, toasty::Model)]
struct Kn {
    #[key]
    id: i64,
    #[index]
    p_id: Option<i64>,
    #[belongs_to(key = p_id, references = id, foreign_key(on_delete = set_null))]
    p: toasty::Deferred<Option<R>>,
    #[has_many(pair = p)]
    gks: toasty::Deferred<Vec<Gk>>,
}

#[derive(Debug, toasty::Model)]
struct Kd {
    #[key]
    id: i64,
    #[index]
    #[default(0)]
    p_id: i64,
    #[belongs_to(key = p_id, references = id, foreign_key(on_delete = set_default))]
    p: toasty::Deferred<R>,
}

#[derive(Debug, toasty::Model)]
struct Kr {
    #[key]
    id: i64,
    #[index]
    p_id: i64,
    #[belongs_to(key = p_id, references = id, foreign_key(on_delete = restrict))]
    p: toasty::Deferred<R>,
}

#[derive(Debug, toasty::Model)]
struct Kx {
    #[key]
    id: i64,
    #[index]
    p_id: i64,
    #[belongs_to(key = p_id, references = id, foreign_key(on_delete = no_action))]
    p: toasty::Deferred<R>,
}

#[derive(Debug, toasty::Model)]
struct Vn {
    #[key]
    id: i64,
    #[index]
    p_id: Option<i64>,
    #[belongs_to(key = p_id, references = id, foreign_key(on_delete = set_null))]
    p: toasty::Deferred<Option<R>>,
    #[version]
    version: u64,
}

#[derive(Debug, toasty::Model)]
struct Ku {
    #[key]
    id: i64,
    #[index]
    p_id: i64,
    #[belongs_to(key = p_id, references = id, foreign_key(on_delete = cascade))]
    p: toasty::Deferred<R>,
}

#[derive(Debug, toasty::Model)]
struct Kq {
    #[key]
    id: i64,
    #[index]
    p_code: i64,
    #[belongs_to(key = p_code, references = code, foreign_key(on_delete = cascade))]
    p: toasty::Deferred<R>,
}

#[derive(Debug, toasty::Model)]
struct Kz {
    #[key]
    id: i64,
    #[index]
    p_id: i64,
    #[belongs_to(key = p_id, references = id, foreign_key(disabled))]
    p: toasty::Deferred<R>,
}

#[derive(Debug, toasty::Model)]
struct Gc {
    #[key]
    id: i64,
    #[index]
    p_id: i64,
    #[belongs_to(key = p_id, references = id, foreign_key(on_delete = cascade))]
    p: toasty::Deferred<Kc>,
    #[has_many(pair = p)]
    hcs: toasty::Deferred<Vec<Hc>>,
    #[has_many(pair = p)]
    hrs: toasty::Deferred<Vec<Hr>>,
}

#[derive(Debug, toasty::Model)]
struct Gn {
    #[key]
    id: i64,
    #[index]
    p_id: Option<i64>,
    #[belongs_to(key = p_id, references = id, foreign_key(on_delete = set_null))]
    p: toasty::Deferred<Option<Kc>>,
}

#[derive(Debug, toasty::Model)]
struct Gr {
    #[key]
    id: i64,
    #[index]
    p_id: i64,
    #[belongs_to(key = p_id, references = id, foreign_key(on_delete = restrict))]
    p: toasty::Deferred<Kc>,
}

#[derive(Debug, toasty::Model)]
struct Gd {
    #[key]
    id: i64,
    #[index]
    #[default(0)]
    p_id: i64,
    #[belongs_to(key = p_id, references = id, foreign_key(on_delete = set_default))]
    p: toasty::Deferred<Kc>,
}

#[derive(Debug, toasty::Model)]
struct Gk {
    #[key]
    id: i64,
    #[index]
    p_id: i64,
    #[belongs_to(key = p_id, references = id, foreign_key(on_delete = cascade))]
    p: toasty::Deferred<Kn>,
}

#[derive(Debug, toasty::Model)]
struct Hc {
    #[key]
    id: i64,
    #[index]
    p_id: i64,
    #[belongs_to(key = p_id, references = id, foreign_key(on_delete = cascade))]
    p: toasty::Deferred<Gc>,
}

#[derive(Debug, toasty::Model)]
struct Hr {
    #[key]
    id: i64,
    #[index]
    p_id: i64,
    #[belongs_to(key = p_id, references = id, foreign_key(on_delete = restrict))]
    p: toasty::Deferred<Gc>,
}

const TYPES: [&str; 17] = [
    "R", "Kc", "Kn", "Kd", "Kr", "Kx", "Vn", "Ku", "Kq", "Kz", "Gc", "Gn", "Gr", "Gd", "Gk", "Hc",
    "Hr",
];

#[derive(Deserialize)]
struct Request {
    backend: String,
    /// `[type, id, parent id or null]`, parents before children.
    rows: Vec<(String, i64, Option<i64>)>,
    actions: Vec<Action>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Action {
    /// `Type::filter_by_id(id).delete()`
    Delete {
        #[serde(rename = "type")]
        ty: String,
        id: i64,
    },
    /// `Type::all().delete()`
    DeleteAll {
        #[serde(rename = "type")]
        ty: String,
    },
    /// `parent.<relation>().remove(&child)`, on the parent the child points at.
    Remove {
        #[serde(rename = "type")]
        ty: String,
        id: i64,
    },
}

/// The result of one action, as the oracles compare it: `ok`, `fk` (an error
/// with `is_foreign_key_violation()`), `skip` (a remove whose child or parent
/// is absent), or `error: <message>`.
fn outcome<T>(r: toasty::Result<T>) -> String {
    match r {
        Ok(_) => "ok".into(),
        Err(e) if e.is_foreign_key_violation() => "fk".into(),
        // The message names the worker that went away; keep only the kind.
        Err(e) if e.is_connection_lost() => "error: connection lost".into(),
        Err(e) => {
            let msg = e.to_string();
            format!(
                "error: {}",
                msg.lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(160)
                    .collect::<String>()
            )
        }
    }
}

/// Calls `$body` with `$T` bound to the model named by `$ty`.
macro_rules! by_type {
    ($ty:expr, |$T:ident| $body:expr) => {
        match $ty {
            "R" => {
                type $T = R;
                $body
            }
            "Kc" => {
                type $T = Kc;
                $body
            }
            "Kn" => {
                type $T = Kn;
                $body
            }
            "Kd" => {
                type $T = Kd;
                $body
            }
            "Kr" => {
                type $T = Kr;
                $body
            }
            "Kx" => {
                type $T = Kx;
                $body
            }
            "Vn" => {
                type $T = Vn;
                $body
            }
            "Ku" => {
                type $T = Ku;
                $body
            }
            "Kq" => {
                type $T = Kq;
                $body
            }
            "Kz" => {
                type $T = Kz;
                $body
            }
            "Gc" => {
                type $T = Gc;
                $body
            }
            "Gn" => {
                type $T = Gn;
                $body
            }
            "Gr" => {
                type $T = Gr;
                $body
            }
            "Gd" => {
                type $T = Gd;
                $body
            }
            "Gk" => {
                type $T = Gk;
                $body
            }
            "Hc" => {
                type $T = Hc;
                $body
            }
            "Hr" => {
                type $T = Hr;
                $body
            }
            other => panic!("unknown type {other}"),
        }
    };
}

async fn create(db: &mut toasty::Db, ty: &str, id: i64, p: Option<i64>) -> toasty::Result<()> {
    let need = || p.expect("a required parent");
    match ty {
        "R" => R::create().id(id).code(id + 10).exec(db).await.map(drop),
        "Kc" => Kc::create().id(id).p_id(need()).exec(db).await.map(drop),
        "Kn" => Kn::create().id(id).p_id(p).exec(db).await.map(drop),
        "Kd" => Kd::create().id(id).p_id(need()).exec(db).await.map(drop),
        "Kr" => Kr::create().id(id).p_id(need()).exec(db).await.map(drop),
        "Kx" => Kx::create().id(id).p_id(need()).exec(db).await.map(drop),
        "Vn" => Vn::create().id(id).p_id(p).exec(db).await.map(drop),
        "Ku" => Ku::create().id(id).p_id(need()).exec(db).await.map(drop),
        "Kq" => Kq::create()
            .id(id)
            .p_code(need() + 10)
            .exec(db)
            .await
            .map(drop),
        "Kz" => Kz::create().id(id).p_id(need()).exec(db).await.map(drop),
        "Gc" => Gc::create().id(id).p_id(need()).exec(db).await.map(drop),
        "Gn" => Gn::create().id(id).p_id(p).exec(db).await.map(drop),
        "Gr" => Gr::create().id(id).p_id(need()).exec(db).await.map(drop),
        "Gd" => Gd::create().id(id).p_id(need()).exec(db).await.map(drop),
        "Gk" => Gk::create().id(id).p_id(need()).exec(db).await.map(drop),
        "Hc" => Hc::create().id(id).p_id(need()).exec(db).await.map(drop),
        "Hr" => Hr::create().id(id).p_id(need()).exec(db).await.map(drop),
        other => panic!("unknown type {other}"),
    }
}

/// Every row of every table: `[id]` for `R`, `[id, parent]` for the others,
/// and `[id, parent, version]` for `Vn`. Sorted by id.
async fn dump(db: &mut toasty::Db) -> toasty::Result<Value> {
    let mut out = serde_json::Map::new();
    for ty in TYPES {
        let mut rows: Vec<Value> = match ty {
            "R" => R::all()
                .exec(db)
                .await?
                .into_iter()
                .map(|x| json!([x.id]))
                .collect(),
            "Kc" => Kc::all()
                .exec(db)
                .await?
                .into_iter()
                .map(|x| json!([x.id, x.p_id]))
                .collect(),
            "Kd" => Kd::all()
                .exec(db)
                .await?
                .into_iter()
                .map(|x| json!([x.id, x.p_id]))
                .collect(),
            "Kr" => Kr::all()
                .exec(db)
                .await?
                .into_iter()
                .map(|x| json!([x.id, x.p_id]))
                .collect(),
            "Kx" => Kx::all()
                .exec(db)
                .await?
                .into_iter()
                .map(|x| json!([x.id, x.p_id]))
                .collect(),
            "Ku" => Ku::all()
                .exec(db)
                .await?
                .into_iter()
                .map(|x| json!([x.id, x.p_id]))
                .collect(),
            "Kz" => Kz::all()
                .exec(db)
                .await?
                .into_iter()
                .map(|x| json!([x.id, x.p_id]))
                .collect(),
            "Gc" => Gc::all()
                .exec(db)
                .await?
                .into_iter()
                .map(|x| json!([x.id, x.p_id]))
                .collect(),
            "Gr" => Gr::all()
                .exec(db)
                .await?
                .into_iter()
                .map(|x| json!([x.id, x.p_id]))
                .collect(),
            "Gd" => Gd::all()
                .exec(db)
                .await?
                .into_iter()
                .map(|x| json!([x.id, x.p_id]))
                .collect(),
            "Gk" => Gk::all()
                .exec(db)
                .await?
                .into_iter()
                .map(|x| json!([x.id, x.p_id]))
                .collect(),
            "Hc" => Hc::all()
                .exec(db)
                .await?
                .into_iter()
                .map(|x| json!([x.id, x.p_id]))
                .collect(),
            "Hr" => Hr::all()
                .exec(db)
                .await?
                .into_iter()
                .map(|x| json!([x.id, x.p_id]))
                .collect(),
            "Kn" => Kn::all()
                .exec(db)
                .await?
                .into_iter()
                .map(|x| json!([x.id, x.p_id]))
                .collect(),
            "Vn" => Vn::all()
                .exec(db)
                .await?
                .into_iter()
                .map(|x| json!([x.id, x.p_id, x.version]))
                .collect(),
            "Gn" => Gn::all()
                .exec(db)
                .await?
                .into_iter()
                .map(|x| json!([x.id, x.p_id]))
                .collect(),
            // Reported as the parent's id, like every other key.
            "Kq" => Kq::all()
                .exec(db)
                .await?
                .into_iter()
                .map(|x| json!([x.id, x.p_code - 10]))
                .collect(),
            other => unreachable!("{other}"),
        };
        rows.sort_by_key(|r| r[0].as_i64());
        out.insert(ty.into(), Value::Array(rows));
    }
    Ok(Value::Object(out))
}

/// A remove whose lookup failed for another reason than an absent record
/// (after an engine panic took the connection, say).
fn lookup_failed(e: toasty::Error) -> String {
    format!("lookup failed: {}", outcome::<()>(Err(e)))
}

/// Removes child `id` of type `ty` from the parent it points at, through that
/// parent's `has_many`. `skip` when the child, its key or its parent is absent.
async fn remove(db: &mut toasty::Db, ty: &str, id: i64) -> String {
    macro_rules! go {
        ($Child:ident, $Parent:ident, $rel:ident, $pid:expr) => {{
            let child = match $Child::get_by_id(&mut *db, &id).await {
                Ok(child) => child,
                Err(e) if e.is_record_not_found() => return "skip".into(),
                Err(e) => return lookup_failed(e),
            };
            let Some(pid) = $pid(&child) else {
                return "skip".into();
            };
            let parent = match $Parent::get_by_id(&mut *db, &pid).await {
                Ok(parent) => parent,
                Err(e) if e.is_record_not_found() => return "skip".into(),
                Err(e) => return lookup_failed(e),
            };
            outcome(parent.$rel().remove(&child).exec(&mut *db).await)
        }};
    }
    let req = |p: i64| Some(p);
    match ty {
        "Kc" => go!(Kc, R, kcs, |c: &Kc| req(c.p_id)),
        "Kn" => go!(Kn, R, kns, |c: &Kn| c.p_id),
        "Kd" => go!(Kd, R, kds, |c: &Kd| req(c.p_id)),
        "Kr" => go!(Kr, R, krs, |c: &Kr| req(c.p_id)),
        "Kx" => go!(Kx, R, kxs, |c: &Kx| req(c.p_id)),
        "Vn" => go!(Vn, R, vns, |c: &Vn| c.p_id),
        "Kq" => go!(Kq, R, kqs, |c: &Kq| req(c.p_code - 10)),
        "Gc" => go!(Gc, Kc, gcs, |c: &Gc| req(c.p_id)),
        "Gn" => go!(Gn, Kc, gns, |c: &Gn| c.p_id),
        "Gr" => go!(Gr, Kc, grs, |c: &Gr| req(c.p_id)),
        "Gd" => go!(Gd, Kc, gds, |c: &Gd| req(c.p_id)),
        "Gk" => go!(Gk, Kn, gks, |c: &Gk| req(c.p_id)),
        "Hc" => go!(Hc, Gc, hcs, |c: &Hc| req(c.p_id)),
        "Hr" => go!(Hr, Gc, hrs, |c: &Hr| req(c.p_id)),
        other => panic!("cannot remove {other}"),
    }
}

async fn connect(url: &str) -> toasty::Result<toasty::Db> {
    toasty::Db::builder()
        .models(toasty::models!(
            R, Kc, Kn, Kd, Kr, Kx, Vn, Ku, Kq, Kz, Gc, Gn, Gr, Gd, Gk, Hc, Hr
        ))
        .connect(url)
        .await
}

/// A PostgreSQL database of this process's own, so that harnesses running at
/// once do not share rows. Emptied with `TRUNCATE` before each request.
struct Pg {
    db: toasty::Db,
    client: tokio_postgres::Client,
    tables: String,
}

async fn pg(admin_url: &str) -> Pg {
    let name = format!("toasty_oracle_{}", std::process::id());
    let (admin, conn) = tokio_postgres::connect(admin_url, tokio_postgres::NoTls)
        .await
        .expect("admin connection");
    tokio::spawn(conn);
    for sql in [
        format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"),
        format!("CREATE DATABASE {name}"),
    ] {
        admin.batch_execute(&sql).await.unwrap();
    }
    let url = replace_db(admin_url, &name);
    let db = connect(&url).await.unwrap();
    db.push_schema().await.unwrap();
    let (client, conn) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
        .await
        .unwrap();
    tokio::spawn(conn);
    let row = client
        .query_one("SELECT string_agg(quote_ident(tablename), ', ') FROM pg_tables WHERE schemaname = 'public'", &[])
        .await
        .unwrap();
    Pg {
        db,
        client,
        tables: row.get(0),
    }
}

fn replace_db(url: &str, name: &str) -> String {
    let base = url.rsplit_once('/').map(|(b, _)| b).unwrap_or(url);
    format!("{base}/{name}")
}

async fn run(db: &mut toasty::Db, req: &Request) -> Value {
    for (ty, id, p) in &req.rows {
        if let Err(e) = create(db, ty, *id, *p).await {
            return json!({ "setup": format!("{ty} {id}: {e}") });
        }
    }
    let mut steps = vec![];
    for action in &req.actions {
        // An engine panic takes the connection; what the pool does next depends
        // on timing, so the steps after it are recorded, not run.
        if steps
            .iter()
            .any(|s: &Value| s["result"] == "error: connection lost")
        {
            steps
                .push(json!({ "result": "not run: connection lost before", "rows": "unreadable" }));
            continue;
        }
        let result = match action {
            Action::Delete { ty, id } => by_type!(ty.as_str(), |T| outcome(
                T::filter_by_id(*id).delete().exec(&mut *db).await
            )),
            Action::DeleteAll { ty } => by_type!(ty.as_str(), |T| outcome(
                T::all().delete().exec(&mut *db).await
            )),
            Action::Remove { ty, id } => remove(db, ty, *id).await,
        };
        // After an engine panic the connection is gone, and what a read then
        // gets depends on timing (an error, a new empty in-memory database, or
        // a reconnected pool), so the rows are not read.
        let rows = match (result.as_str(), dump(db).await) {
            ("error: connection lost", _) | (_, Err(_)) => json!("unreadable"),
            (_, Ok(rows)) => rows,
        };
        steps.push(json!({ "result": result, "rows": rows }));
    }
    json!({ "setup": "ok", "steps": steps })
}

#[cfg(feature = "schemata")]
fn schemata_start() {
    let env = |k: &str| std::env::var(k).ok().and_then(|s| s.parse().ok());
    if let Some(id) = env("SCHEMATA_ACTIVE") {
        schemata::set_active(id);
    }
    if let Some(n) = env("SCHEMATA_BUDGET") {
        schemata::set_budget(n);
    }
}

#[cfg(feature = "schemata")]
fn schemata_finish() {
    let Ok(path) = std::env::var("SCHEMATA_RECORD") else {
        return;
    };
    let sites: Vec<Value> = schemata::record()
        .into_iter()
        .map(|(id, r, i)| json!([id, r, i]))
        .collect();
    let line = format!(
        "{}\n",
        json!({ "sites": sites, "maxHits": schemata::max_hits(), "exceeded": schemata::exceeded() })
    );
    use std::io::Write;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut f| f.write_all(line.as_bytes()))
        .expect("append the schemata record");
}

#[tokio::main]
async fn main() {
    #[cfg(feature = "schemata")]
    schemata_start();
    let pg_url = std::env::var("TOASTY_ORACLE_PG").ok();
    let mut pg = match &pg_url {
        Some(url) => Some(pg(url).await),
        None => None,
    };
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut stdout = tokio::io::stdout();
    while let Some(line) = lines.next_line().await.unwrap() {
        let req: Request = serde_json::from_str(&line).expect("a request");
        #[cfg(feature = "schemata")]
        schemata::begin_call();
        #[allow(unused_mut)]
        let mut answer = match req.backend.as_str() {
            "sqlite" => {
                // A fresh in-memory database per request. An engine panic takes
                // the connection, and with it the database, so nothing leaks into
                // the next request.
                let mut db = connect("sqlite::memory:").await.unwrap();
                db.push_schema().await.unwrap();
                run(&mut db, &req).await
            }
            "postgresql" => {
                let pg = pg.as_mut().expect("TOASTY_ORACLE_PG is not set");
                pg.client
                    .batch_execute(&format!("TRUNCATE {}", pg.tables))
                    .await
                    .unwrap();
                run(&mut pg.db, &req).await
            }
            other => panic!("unknown backend {other}"),
        };
        #[cfg(feature = "schemata")]
        {
            schemata::end_call();
            if schemata::exceeded() {
                answer["budget"] = json!(true);
            }
        }
        stdout
            .write_all(format!("{answer}\n").as_bytes())
            .await
            .unwrap();
        stdout.flush().await.unwrap();
    }
    #[cfg(feature = "schemata")]
    schemata_finish();
    if let (Some(url), Some(pg)) = (&pg_url, pg) {
        drop(pg);
        let (admin, conn) = tokio_postgres::connect(url, tokio_postgres::NoTls)
            .await
            .unwrap();
        tokio::spawn(conn);
        let name = format!("toasty_oracle_{}", std::process::id());
        admin
            .batch_execute(&format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"))
            .await
            .ok();
    }
}
