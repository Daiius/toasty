//! `Builder::rely_on_database_foreign_keys`: leaving delete cascades to the
//! database's `FOREIGN KEY` constraints.
//!
//! Each scenario runs the same delete against two databases, one with the
//! option and one without, and compares the operations sent to the driver
//! and the rows left behind.

use crate::prelude::*;

use toasty_core::{driver::Operation, stmt::Statement};

/// Parent -> Child (`CASCADE`) -> Grandchild (`CASCADE`), and Parent -> Note
/// (`SET NULL`). The database can do the whole cascade.
mod cascading {
    #[derive(Debug, toasty::Model)]
    pub struct Parent {
        #[key]
        #[auto]
        pub id: uuid::Uuid,

        #[has_many]
        pub children: toasty::Deferred<Vec<Child>>,

        #[has_many]
        pub notes: toasty::Deferred<Vec<Note>>,

        #[has_one]
        pub profile: toasty::Deferred<Option<Profile>>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Child {
        #[key]
        #[auto]
        pub id: uuid::Uuid,

        #[index]
        pub parent_id: uuid::Uuid,

        #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = cascade))]
        pub parent: toasty::Deferred<Parent>,

        #[has_many]
        pub grandchildren: toasty::Deferred<Vec<Grandchild>>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Grandchild {
        #[key]
        #[auto]
        pub id: uuid::Uuid,

        #[index]
        pub child_id: uuid::Uuid,

        #[belongs_to(key = child_id, references = id, foreign_key(on_delete = cascade))]
        pub child: toasty::Deferred<Child>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Note {
        #[key]
        #[auto]
        pub id: uuid::Uuid,

        #[index]
        pub parent_id: Option<uuid::Uuid>,

        #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = set_null))]
        pub parent: toasty::Deferred<Option<Parent>>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Profile {
        #[key]
        #[auto]
        pub id: uuid::Uuid,

        #[unique]
        pub parent_id: uuid::Uuid,

        #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = cascade))]
        pub parent: toasty::Deferred<Parent>,
    }
}

/// Like [`cascading`], but the grandchildren keep the default `RESTRICT`.
mod restricted {
    #[derive(Debug, toasty::Model)]
    pub struct Parent {
        #[key]
        #[auto]
        pub id: uuid::Uuid,

        #[has_many]
        pub children: toasty::Deferred<Vec<Child>>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Child {
        #[key]
        #[auto]
        pub id: uuid::Uuid,

        #[index]
        pub parent_id: uuid::Uuid,

        #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = cascade))]
        pub parent: toasty::Deferred<Parent>,

        #[has_many]
        pub grandchildren: toasty::Deferred<Vec<Grandchild>>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Grandchild {
        #[key]
        #[auto]
        pub id: uuid::Uuid,

        #[index]
        pub child_id: uuid::Uuid,

        #[belongs_to(key = child_id, references = id)]
        pub child: toasty::Deferred<Child>,
    }
}

/// A short tag per operation sent to the driver since the log was last
/// cleared: the SQL verb, or the operation kind for non-SQL drivers.
fn ops(t: &Test) -> Vec<&'static str> {
    let log = t.log();
    let mut ops = vec![];
    while !log.is_empty() {
        ops.push(match log.pop_op() {
            Operation::QuerySql(op) => match op.stmt {
                Statement::Delete(_) => "DELETE",
                Statement::Update(_) => "UPDATE",
                Statement::Insert(_) => "INSERT",
                Statement::Query(_) => "SELECT",
            },
            Operation::Transaction(_) => "TRANSACTION",
            Operation::DeleteByKey(_) => "delete_by_key",
            Operation::UpdateByKey(_) => "update_by_key",
            Operation::QueryPk(_) => "query_pk",
            Operation::GetByKey(_) => "get_by_key",
            Operation::FindPkByIndex(_) => "find_pk_by_index",
            _ => "other",
        });
    }
    ops
}

/// What is left after deleting the first of two parents:
/// (children, grandchildren, notes still pointing at a parent, all notes,
/// profiles).
async fn delete_first_of_two(
    t: &mut Test,
    db: &mut toasty::Db,
) -> Result<(Vec<&'static str>, [usize; 5])> {
    use cascading::*;

    let mut parents = vec![];
    for _ in 0..2 {
        let parent = toasty::create!(Parent {
            children: [{ grandchildren: [{}, {}] }, { grandchildren: [{}] }],
            notes: [{}, {}],
            profile: {},
        })
        .exec(db)
        .await?;
        parents.push(parent);
    }

    t.log().clear();
    Parent::filter_by_id(parents[0].id)
        .delete()
        .exec(db)
        .await?;
    let ops = ops(t);

    let notes = Note::all().exec(db).await?;
    let state = [
        Child::all().exec(db).await?.len(),
        Grandchild::all().exec(db).await?.len(),
        notes.iter().filter(|n| n.parent_id.is_some()).count(),
        notes.len(),
        Profile::all().exec(db).await?.len(),
    ];
    for note in &notes {
        assert!(note.parent_id.is_none() || note.parent_id == Some(parents[1].id));
    }
    Ok((ops, state))
}

/// With matching `ON DELETE` actions on the whole subtree, only the
/// parent's DELETE is sent; the database deletes the children and
/// grandchildren and clears the notes' keys, leaving the same rows as
/// Toasty's own cascade.
#[driver_test(requires(foreign_keys))]
pub async fn database_performs_matching_cascade(t: &mut Test) -> Result<()> {
    use cascading::*;
    let models = || models!(Parent, Child, Grandchild, Note, Profile);

    let mut db = t
        .setup_db_with(models(), |b| {
            b.rely_on_database_foreign_keys(true);
        })
        .await;
    let (rely_ops, rely_state) = delete_first_of_two(t, &mut db).await?;

    let mut app_db = t.setup_another_db_with("app", models(), |_| {}).await;
    let (app_ops, app_state) = delete_first_of_two(t, &mut app_db).await?;

    // The other parent's subtree survives: 2 children, 3 grandchildren,
    // 2 notes still attached, 4 notes in all, 1 profile.
    assert_eq!(rely_state, [2, 3, 2, 4, 1]);
    assert_eq!(rely_state, app_state);

    assert_eq!(rely_ops, ["DELETE"]);
    // Toasty's own cascade: children, grandchildren, notes, profile, parent,
    // inside a transaction.
    assert!(
        app_ops.len() > rely_ops.len(),
        "app={app_ops:?} rely={rely_ops:?}"
    );
    assert_eq!(
        app_ops.iter().filter(|op| **op == "DELETE").count(),
        4,
        "{app_ops:?}"
    );
    assert_eq!(
        app_ops.iter().filter(|op| **op == "UPDATE").count(),
        1,
        "{app_ops:?}"
    );
    Ok(())
}

/// A `RESTRICT` grandchild relation keeps Toasty's cascade for the whole
/// path down to it, so the delete still succeeds and sends the same
/// statements as without the option.
#[driver_test(requires(foreign_keys))]
pub async fn restrict_in_subtree_keeps_app_cascade(t: &mut Test) -> Result<()> {
    use restricted::*;
    let models = || models!(Parent, Child, Grandchild);

    async fn run(t: &mut Test, db: &mut toasty::Db) -> Result<(Vec<&'static str>, usize, usize)> {
        let parent = toasty::create!(Parent {
            children: [{ grandchildren: [{}, {}] }, { grandchildren: [{}] }],
        })
        .exec(db)
        .await?;

        t.log().clear();
        parent.delete().exec(db).await?;
        let ops = ops(t);
        Ok((
            ops,
            Child::all().exec(db).await?.len(),
            Grandchild::all().exec(db).await?.len(),
        ))
    }

    let mut db = t
        .setup_db_with(models(), |b| {
            b.rely_on_database_foreign_keys(true);
        })
        .await;
    let (rely_ops, children, grandchildren) = run(t, &mut db).await?;
    assert_eq!((children, grandchildren), (0, 0));

    let mut app_db = t.setup_another_db_with("app", models(), |_| {}).await;
    let (app_ops, ..) = run(t, &mut app_db).await?;

    assert_eq!(rely_ops, app_ops);
    assert_eq!(
        rely_ops.iter().filter(|op| **op == "DELETE").count(),
        3,
        "{rely_ops:?}"
    );
    Ok(())
}

/// Where the driver creates no foreign keys, the option changes nothing.
#[driver_test(requires(not(foreign_keys)))]
pub async fn no_effect_without_foreign_keys(t: &mut Test) -> Result<()> {
    use cascading::*;
    let models = || models!(Parent, Child, Grandchild, Note, Profile);

    let mut db = t
        .setup_db_with(models(), |b| {
            b.rely_on_database_foreign_keys(true);
        })
        .await;
    let (rely_ops, rely_state) = delete_first_of_two(t, &mut db).await?;

    let mut app_db = t.setup_another_db_with("app", models(), |_| {}).await;
    let (app_ops, app_state) = delete_first_of_two(t, &mut app_db).await?;

    assert_eq!(rely_state, [2, 3, 2, 4, 1]);
    assert_eq!(rely_state, app_state);
    assert_eq!(rely_ops, app_ops);
    assert!(rely_ops.len() > 1, "{rely_ops:?}");
    Ok(())
}

/// Detaching a relation in an update is not a delete; Toasty still clears
/// the key itself.
#[driver_test(requires(foreign_keys))]
pub async fn update_detach_is_unaffected(t: &mut Test) -> Result<()> {
    use cascading::*;

    let mut db = t
        .setup_db_with(models!(Parent, Child, Grandchild, Note, Profile), |b| {
            b.rely_on_database_foreign_keys(true);
        })
        .await;

    let parent = toasty::create!(Parent { notes: [{}] })
        .exec(&mut db)
        .await?;
    let note = parent.notes().exec(&mut db).await?.remove(0);

    parent.notes().remove(&note).exec(&mut db).await?;

    let note = Note::filter_by_id(note.id).get(&mut db).await?;
    assert!(note.parent_id.is_none());
    Ok(())
}

/// Models for [`measure_database_cascade`]: one relation (`K = 1`), three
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

/// Measures deleting one parent with and without the option: operations
/// sent to the driver, and the median time of the delete over `RUNS`
/// runs. Prints a table; runs only when `TOASTY_MEASURE_DB_CASCADE` is set
/// (use `--nocapture` to see it).
#[driver_test(requires(foreign_keys))]
pub async fn measure_database_cascade(t: &mut Test) -> Result<()> {
    use measured::*;
    use std::time::{Duration, Instant};

    const RUNS: usize = 21;

    if std::env::var_os("TOASTY_MEASURE_DB_CASCADE").is_none() {
        return Ok(());
    }

    let models = || models!(One, OneA, Three, ThreeA, ThreeB, ThreeC, Top, Mid, Leaf);

    let median = |mut times: Vec<Duration>| {
        times.sort();
        times[times.len() / 2]
    };

    let mut rows = vec![];

    for rely in [false, true] {
        let name = if rely { "rely" } else { "app" };
        let mut db = t
            .setup_another_db_with(name, models(), |b| {
                b.rely_on_database_foreign_keys(rely);
            })
            .await;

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
