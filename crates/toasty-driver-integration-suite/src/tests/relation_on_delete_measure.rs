//! Measurement of deleting a parent with cascading children (see
//! [`measure_on_delete_cascade`]). Does nothing unless
//! `TOASTY_MEASURE_ON_DELETE` is set.

use crate::prelude::*;

use toasty_core::{driver::Operation, stmt::Statement};

/// The operations sent to the driver, as `"SELECT"`, `"INSERT"`, `"UPDATE"`,
/// `"DELETE"` for SQL statements and the operation name otherwise.
fn ops(t: &Test) -> Vec<&'static str> {
    let log = t.log();
    let mut ops = vec![];
    while !log.is_empty() {
        ops.push(match log.pop_op() {
            Operation::QuerySql(op) => match op.stmt {
                Statement::Query(_) => "SELECT",
                Statement::Insert(_) => "INSERT",
                Statement::Update(_) => "UPDATE",
                Statement::Delete(_) => "DELETE",
            },
            Operation::Transaction(_) => "TRANSACTION",
            _ => "OTHER",
        });
    }
    ops
}

/// Models for [`measure_on_delete_cascade`]: one relation (`K = 1`), three
/// relations (`K = 3`), and two levels (`Top -> Mid -> Leaf`), all
/// `ON DELETE CASCADE`.
mod measured {
    macro_rules! child {
        ($name:ident, $parent:ident) => {
            #[derive(Debug, toasty::Model)]
            pub struct $name {
                #[key]
                #[auto]
                pub id: uuid::Uuid,

                #[index]
                pub parent_id: uuid::Uuid,

                #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = cascade))]
                pub parent: toasty::Deferred<$parent>,
            }
        };
    }

    #[derive(Debug, toasty::Model)]
    pub struct One {
        #[key]
        #[auto]
        pub id: uuid::Uuid,

        #[has_many(pair = parent)]
        pub a: toasty::Deferred<Vec<OneA>>,
    }
    child!(OneA, One);

    #[derive(Debug, toasty::Model)]
    pub struct Three {
        #[key]
        #[auto]
        pub id: uuid::Uuid,

        #[has_many(pair = parent)]
        pub a: toasty::Deferred<Vec<ThreeA>>,

        #[has_many(pair = parent)]
        pub b: toasty::Deferred<Vec<ThreeB>>,

        #[has_many(pair = parent)]
        pub c: toasty::Deferred<Vec<ThreeC>>,
    }
    child!(ThreeA, Three);
    child!(ThreeB, Three);
    child!(ThreeC, Three);

    #[derive(Debug, toasty::Model)]
    pub struct Top {
        #[key]
        #[auto]
        pub id: uuid::Uuid,

        #[has_many(pair = parent)]
        pub mids: toasty::Deferred<Vec<Mid>>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Mid {
        #[key]
        #[auto]
        pub id: uuid::Uuid,

        #[index]
        pub parent_id: uuid::Uuid,

        #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = cascade))]
        pub parent: toasty::Deferred<Top>,

        #[has_many(pair = parent)]
        pub leaves: toasty::Deferred<Vec<Leaf>>,
    }
    child!(Leaf, Mid);
}

/// Measures deleting one parent whose children cascade: operations sent to
/// the driver, and the median time of the delete over `RUNS` runs. Prints a
/// table labeled with `TOASTY_MEASURE_ON_DELETE` (use `--nocapture` to see
/// it); runs only when that variable is set. The models also compile on
/// earlier versions, so the same table can be produced there to compare.
#[driver_test(requires(foreign_keys))]
pub async fn measure_on_delete_cascade(t: &mut Test) -> Result<()> {
    use measured::*;
    use std::time::{Duration, Instant};

    const RUNS: usize = 21;

    let Ok(name) = std::env::var("TOASTY_MEASURE_ON_DELETE") else {
        return Ok(());
    };
    let name = name.as_str();

    let models = || models!(One, OneA, Three, ThreeA, ThreeB, ThreeC, Top, Mid, Leaf);

    let median = |mut times: Vec<Duration>| {
        times.sort();
        times[times.len() / 2]
    };

    let mut rows = vec![];

    {
        let mut db = t.setup_db(models()).await;

        for n in [1usize, 10, 100, 1000] {
            // K = 1
            let mut times = vec![];
            let mut last_ops = vec![];
            for _ in 0..RUNS {
                let parent = toasty::create!(One {}).exec(&mut db).await?;
                (0..n)
                    .fold(OneA::create_many(), |c, _| {
                        c.item(OneA::create().parent_id(parent.id))
                    })
                    .exec(&mut db)
                    .await?;

                t.log().clear();
                let start = Instant::now();
                One::filter_by_id(parent.id).delete().exec(&mut db).await?;
                times.push(start.elapsed());
                last_ops = ops(t);
                assert!(OneA::all().exec(&mut db).await?.is_empty());
            }
            rows.push((format!("N={n:<4} K=1"), name, last_ops, median(times)));

            // K = 3, N rows per relation
            let mut times = vec![];
            let mut last_ops = vec![];
            for _ in 0..RUNS {
                let parent = toasty::create!(Three {}).exec(&mut db).await?;
                (0..n)
                    .fold(ThreeA::create_many(), |c, _| {
                        c.item(ThreeA::create().parent_id(parent.id))
                    })
                    .exec(&mut db)
                    .await?;
                (0..n)
                    .fold(ThreeB::create_many(), |c, _| {
                        c.item(ThreeB::create().parent_id(parent.id))
                    })
                    .exec(&mut db)
                    .await?;
                (0..n)
                    .fold(ThreeC::create_many(), |c, _| {
                        c.item(ThreeC::create().parent_id(parent.id))
                    })
                    .exec(&mut db)
                    .await?;

                t.log().clear();
                let start = Instant::now();
                Three::filter_by_id(parent.id)
                    .delete()
                    .exec(&mut db)
                    .await?;
                times.push(start.elapsed());
                last_ops = ops(t);
                assert!(ThreeA::all().exec(&mut db).await?.is_empty());
                assert!(ThreeC::all().exec(&mut db).await?.is_empty());
            }
            rows.push((format!("N={n:<4} K=3"), name, last_ops, median(times)));
        }

        // Two levels: 10 mids, 100 leaves each.
        let mut times = vec![];
        let mut last_ops = vec![];
        for _ in 0..RUNS {
            let top = toasty::create!(Top {}).exec(&mut db).await?;
            for _ in 0..10 {
                let mid = toasty::create!(Mid { parent_id: top.id })
                    .exec(&mut db)
                    .await?;
                (0..100)
                    .fold(Leaf::create_many(), |c, _| {
                        c.item(Leaf::create().parent_id(mid.id))
                    })
                    .exec(&mut db)
                    .await?;
            }

            t.log().clear();
            let start = Instant::now();
            Top::filter_by_id(top.id).delete().exec(&mut db).await?;
            times.push(start.elapsed());
            last_ops = ops(t);
            assert!(Mid::all().exec(&mut db).await?.is_empty());
            assert!(Leaf::all().exec(&mut db).await?.is_empty());
        }
        rows.push((
            "Top>10 Mid>1000 Leaf".to_string(),
            name,
            last_ops,
            median(times),
        ));
    }

    rows.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(b.1)));
    eprintln!("| case | mode | ops | DELETE | median |");
    eprintln!("|---|---|---|---|---|");
    for (case, mode, ops, time) in rows {
        let deletes = ops.iter().filter(|op| **op == "DELETE").count();
        eprintln!(
            "| {case} | {mode} | {} | {deletes} | {:.3} ms |",
            ops.len(),
            time.as_secs_f64() * 1000.0
        );
    }
    Ok(())
}
