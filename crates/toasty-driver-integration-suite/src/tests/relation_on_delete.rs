//! What deleting a parent does to the rows that reference it, as declared by
//! `#[belongs_to(.., foreign_key(on_delete = ..))]`.
//!
//! Every test here runs on every driver and checks the rows left behind, so
//! the database path (PostgreSQL, where the `FOREIGN KEY` constraint carries
//! out the action) and the engine path (drivers without foreign key
//! constraints, where Toasty carries it out) must agree. Tests gated on
//! `foreign_keys` additionally check which statements reach the driver.

use crate::prelude::*;

use toasty_core::{driver::Operation, stmt::Statement};

/// The kinds of the SQL statements sent to the driver, in order:
/// `"select"`, `"insert"`, `"update"` or `"delete"`.
fn sql_statements(t: &Test) -> Vec<&'static str> {
    let log = t.log();
    let mut kinds = vec![];
    while !log.is_empty() {
        let Operation::QuerySql(op) = log.pop_op() else {
            continue;
        };
        kinds.push(match op.stmt {
            Statement::Query(_) => "select",
            Statement::Insert(_) => "insert",
            Statement::Update(_) => "update",
            Statement::Delete(_) => "delete",
        });
    }
    kinds
}

/// One parent, and one kind of child per `on_delete` action.
mod actions {
    #[derive(Debug, toasty::Model)]
    pub struct Parent {
        #[key]
        pub id: i64,

        #[has_many]
        pub cascaded: toasty::Deferred<Vec<Cascaded>>,

        #[has_many]
        pub nulled: toasty::Deferred<Vec<Nulled>>,

        #[has_many]
        pub defaulted: toasty::Deferred<Vec<Defaulted>>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Cascaded {
        #[key]
        pub id: i64,

        #[index]
        pub parent_id: i64,

        #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = cascade))]
        pub parent: toasty::Deferred<Parent>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Nulled {
        #[key]
        pub id: i64,

        #[index]
        pub parent_id: Option<i64>,

        #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = set_null))]
        pub parent: toasty::Deferred<Option<Parent>>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Defaulted {
        #[key]
        pub id: i64,

        /// Parent `0` collects the children of deleted parents.
        #[index]
        #[default(0)]
        pub parent_id: i64,

        #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = set_default))]
        pub parent: toasty::Deferred<Parent>,
    }
}

/// `cascade` deletes the children, `set_null` clears their key and
/// `set_default` assigns the key field's `#[default]`; children of other
/// parents are untouched.
#[driver_test]
pub async fn each_action_leaves_the_declared_rows(t: &mut Test) -> Result<()> {
    use actions::*;

    let mut db = t
        .setup_db(models!(Parent, Cascaded, Nulled, Defaulted))
        .await;

    for id in 0..3 {
        Parent::create().id(id).exec(&mut db).await?;
    }
    for (id, parent_id) in [(1, 1), (2, 1), (3, 2)] {
        Cascaded::create()
            .id(id)
            .parent_id(parent_id)
            .exec(&mut db)
            .await?;
        Nulled::create()
            .id(id)
            .parent_id(parent_id)
            .exec(&mut db)
            .await?;
        Defaulted::create()
            .id(id)
            .parent_id(parent_id)
            .exec(&mut db)
            .await?;
    }

    Parent::filter_by_id(1).delete().exec(&mut db).await?;

    let mut cascaded: Vec<_> = Cascaded::all()
        .exec(&mut db)
        .await?
        .into_iter()
        .map(|c| (c.id, c.parent_id))
        .collect();
    cascaded.sort();
    assert_eq!(cascaded, [(3, 2)]);

    let mut nulled: Vec<_> = Nulled::all()
        .exec(&mut db)
        .await?
        .into_iter()
        .map(|c| (c.id, c.parent_id))
        .collect();
    nulled.sort();
    assert_eq!(nulled, [(1, None), (2, None), (3, Some(2))]);

    let mut defaulted: Vec<_> = Defaulted::all()
        .exec(&mut db)
        .await?
        .into_iter()
        .map(|c| (c.id, c.parent_id))
        .collect();
    defaulted.sort();
    assert_eq!(defaulted, [(1, 0), (2, 0), (3, 2)]);
    Ok(())
}

mod restrict {
    #[derive(Debug, toasty::Model)]
    pub struct Parent {
        #[key]
        pub id: i64,

        #[has_many]
        pub restricted: toasty::Deferred<Vec<Restricted>>,

        #[has_many]
        pub unchecked: toasty::Deferred<Vec<Unchecked>>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Restricted {
        #[key]
        pub id: i64,

        #[index]
        pub parent_id: i64,

        /// No `on_delete`: the default `restrict`.
        #[belongs_to(key = parent_id, references = id)]
        pub parent: toasty::Deferred<Parent>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Unchecked {
        #[key]
        pub id: i64,

        #[index]
        pub parent_id: i64,

        #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = no_action))]
        pub parent: toasty::Deferred<Parent>,
    }
}

/// `restrict` (the default) and `no_action` fail the delete with a foreign
/// key violation while children reference the parent, and leave everything
/// in place.
#[driver_test]
pub async fn restrict_and_no_action_fail_with_foreign_key_violation(t: &mut Test) -> Result<()> {
    use restrict::*;

    let mut db = t.setup_db(models!(Parent, Restricted, Unchecked)).await;

    for id in 1..=2 {
        Parent::create().id(id).exec(&mut db).await?;
    }
    Restricted::create()
        .id(1)
        .parent_id(1)
        .exec(&mut db)
        .await?;
    Unchecked::create().id(1).parent_id(2).exec(&mut db).await?;

    for parent in [1, 2] {
        let err = Parent::filter_by_id(parent)
            .delete()
            .exec(&mut db)
            .await
            .unwrap_err();
        assert!(err.is_foreign_key_violation(), "parent={parent}; {err}");
        Parent::get_by_id(&mut db, parent).await?;
    }
    assert_eq!(Restricted::all().exec(&mut db).await?.len(), 1);
    assert_eq!(Unchecked::all().exec(&mut db).await?.len(), 1);

    // A delete matching a blocked and an unblocked parent fails as a whole.
    Parent::create().id(3).exec(&mut db).await?;
    let err = Parent::filter(Parent::fields().id().in_list([1, 3]))
        .delete()
        .exec(&mut db)
        .await
        .unwrap_err();
    assert!(err.is_foreign_key_violation(), "{err}");
    Parent::get_by_id(&mut db, 3).await?;

    // Without children, the delete goes through.
    Restricted::filter_by_id(1).delete().exec(&mut db).await?;
    Unchecked::filter_by_id(1).delete().exec(&mut db).await?;
    Parent::all().delete().exec(&mut db).await?;
    assert!(Parent::all().exec(&mut db).await?.is_empty());
    Ok(())
}

/// Parent → Child (`cascade`) → { Grandchild (`set_null`), Toy (`cascade`) },
/// and Child → Chore (`restrict`).
mod chain {
    #[derive(Debug, toasty::Model)]
    pub struct Parent {
        #[key]
        pub id: i64,

        #[has_many]
        pub children: toasty::Deferred<Vec<Child>>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Child {
        #[key]
        pub id: i64,

        #[index]
        pub parent_id: i64,

        #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = cascade))]
        pub parent: toasty::Deferred<Parent>,

        #[has_many]
        pub grandchildren: toasty::Deferred<Vec<Grandchild>>,

        #[has_many]
        pub toys: toasty::Deferred<Vec<Toy>>,

        #[has_many]
        pub chores: toasty::Deferred<Vec<Chore>>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Grandchild {
        #[key]
        pub id: i64,

        #[index]
        pub child_id: Option<i64>,

        #[belongs_to(key = child_id, references = id, foreign_key(on_delete = set_null))]
        pub child: toasty::Deferred<Option<Child>>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Toy {
        #[key]
        pub id: i64,

        #[index]
        pub child_id: i64,

        #[belongs_to(key = child_id, references = id, foreign_key(on_delete = cascade))]
        pub child: toasty::Deferred<Child>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Chore {
        #[key]
        pub id: i64,

        #[index]
        pub child_id: i64,

        #[belongs_to(key = child_id, references = id)]
        pub child: toasty::Deferred<Child>,
    }
}

/// Each level follows its own declaration: the cascade from the parent
/// reaches the grandchildren and toys, and a chore further down blocks the
/// whole delete.
#[driver_test]
pub async fn chain_follows_each_declaration(t: &mut Test) -> Result<()> {
    use chain::*;

    let mut db = t
        .setup_db(models!(Parent, Child, Grandchild, Toy, Chore))
        .await;

    for id in 1..=2 {
        Parent::create().id(id).exec(&mut db).await?;
        Child::create().id(id).parent_id(id).exec(&mut db).await?;
        Grandchild::create()
            .id(id)
            .child_id(id)
            .exec(&mut db)
            .await?;
        Toy::create().id(id).child_id(id).exec(&mut db).await?;
    }
    Chore::create().id(1).child_id(2).exec(&mut db).await?;

    Parent::filter_by_id(1).delete().exec(&mut db).await?;

    let ids = |rows: Vec<i64>| {
        let mut rows = rows;
        rows.sort();
        rows
    };
    assert_eq!(
        ids(Child::all()
            .exec(&mut db)
            .await?
            .iter()
            .map(|c| c.id)
            .collect()),
        [2]
    );
    assert_eq!(
        ids(Toy::all()
            .exec(&mut db)
            .await?
            .iter()
            .map(|c| c.id)
            .collect()),
        [2]
    );
    let mut grandchildren: Vec<_> = Grandchild::all()
        .exec(&mut db)
        .await?
        .into_iter()
        .map(|g| (g.id, g.child_id))
        .collect();
    grandchildren.sort();
    assert_eq!(grandchildren, [(1, None), (2, Some(2))]);

    // Child 2 has a chore: the cascade from parent 2 stops there, and
    // nothing is deleted or detached.
    let err = Parent::filter_by_id(2)
        .delete()
        .exec(&mut db)
        .await
        .unwrap_err();
    assert!(err.is_foreign_key_violation(), "{err}");
    Parent::get_by_id(&mut db, 2).await?;
    Child::get_by_id(&mut db, 2).await?;
    Toy::get_by_id(&mut db, 2).await?;
    assert_eq!(Grandchild::get_by_id(&mut db, 2).await?.child_id, Some(2));
    Ok(())
}

/// On a database with foreign key constraints, deleting a parent sends that
/// one `DELETE`: the cascade, the `SET NULL` two levels down and the
/// `restrict` check are the database's.
#[driver_test(requires(foreign_keys))]
pub async fn database_performs_the_actions(t: &mut Test) -> Result<()> {
    use chain::*;

    let mut db = t
        .setup_db(models!(Parent, Child, Grandchild, Toy, Chore))
        .await;

    Parent::create().id(1).exec(&mut db).await?;
    Child::create().id(1).parent_id(1).exec(&mut db).await?;
    Grandchild::create().id(1).child_id(1).exec(&mut db).await?;
    Toy::create().id(1).child_id(1).exec(&mut db).await?;

    t.log().clear();
    Parent::filter_by_id(1).delete().exec(&mut db).await?;
    assert_eq!(sql_statements(t), ["delete"]);

    assert!(Child::all().exec(&mut db).await?.is_empty());
    assert!(Toy::all().exec(&mut db).await?.is_empty());
    assert_eq!(Grandchild::get_by_id(&mut db, 1).await?.child_id, None);
    Ok(())
}

/// On a database without foreign key constraints, the engine runs each
/// action before deleting the parent.
#[driver_test(requires(and(sql, not(foreign_keys))))]
pub async fn engine_performs_the_actions(t: &mut Test) -> Result<()> {
    use chain::*;

    let mut db = t
        .setup_db(models!(Parent, Child, Grandchild, Toy, Chore))
        .await;

    Parent::create().id(1).exec(&mut db).await?;
    Child::create().id(1).parent_id(1).exec(&mut db).await?;

    t.log().clear();
    Parent::filter_by_id(1).delete().exec(&mut db).await?;
    let statements = sql_statements(t);
    // Child: SET NULL on grandchildren, DELETE toys, check chores, DELETE
    // children; then the parent.
    assert_eq!(statements.last(), Some(&"delete"));
    assert_eq!(statements.iter().filter(|&&s| s == "delete").count(), 3);
    assert_eq!(statements.iter().filter(|&&s| s == "update").count(), 1);
    assert_eq!(statements.iter().filter(|&&s| s == "select").count(), 1);
    Ok(())
}

mod disabled {
    #[derive(Debug, toasty::Model)]
    pub struct Parent {
        #[key]
        pub id: i64,

        #[has_many]
        pub children: toasty::Deferred<Vec<Child>>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Child {
        #[key]
        pub id: i64,

        #[index]
        pub parent_id: i64,

        #[belongs_to(key = parent_id, references = id, foreign_key(disabled))]
        pub parent: toasty::Deferred<Parent>,
    }
}

/// `foreign_key(disabled)`: neither the database nor the engine does
/// anything. The children stay, pointing at the deleted parent.
#[driver_test]
pub async fn disabled_leaves_children_alone(t: &mut Test) -> Result<()> {
    use disabled::*;

    let mut db = t.setup_db(models!(Parent, Child)).await;

    Parent::create().id(1).exec(&mut db).await?;
    Child::create().id(1).parent_id(1).exec(&mut db).await?;

    Parent::filter_by_id(1).delete().exec(&mut db).await?;

    let child = Child::get_by_id(&mut db, 1).await?;
    assert_eq!(child.parent_id, 1);
    assert_err!(child.parent().exec(&mut db).await);
    Ok(())
}

mod versioned {
    #[derive(Debug, toasty::Model)]
    pub struct Parent {
        #[key]
        pub id: i64,

        #[has_many]
        pub notes: toasty::Deferred<Vec<Note>>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Note {
        #[key]
        pub id: i64,

        #[index]
        pub parent_id: Option<i64>,

        #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = set_null))]
        pub parent: toasty::Deferred<Option<Parent>>,

        #[version]
        pub version: u64,
    }
}

/// `set_null` on a model with a `#[version]` advances the version, as any
/// other update does. The database's `SET NULL` would not, so the engine
/// performs this one itself even where the constraint exists.
#[driver_test]
pub async fn set_null_advances_version(t: &mut Test) -> Result<()> {
    use versioned::*;

    let mut db = t.setup_db(models!(Parent, Note)).await;

    Parent::create().id(1).exec(&mut db).await?;
    let note = Note::create().id(1).parent_id(1).exec(&mut db).await?;

    Parent::filter_by_id(1).delete().exec(&mut db).await?;

    let reloaded = Note::get_by_id(&mut db, 1).await?;
    assert_eq!(reloaded.parent_id, None);
    assert!(reloaded.version > note.version, "{reloaded:?}");
    Ok(())
}

mod tree {
    #[derive(Debug, toasty::Model)]
    pub struct Node {
        #[key]
        pub id: i64,

        #[index]
        pub parent_id: Option<i64>,

        #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = cascade))]
        pub parent: toasty::Deferred<Option<Node>>,

        #[has_many(pair = parent)]
        pub children: toasty::Deferred<Vec<Node>>,
    }
}

/// A self-referential `cascade` deletes the whole subtree on a database with
/// foreign keys.
#[driver_test(requires(foreign_keys))]
pub async fn self_referential_cascade_in_database(t: &mut Test) -> Result<()> {
    use tree::*;

    let mut db = t.setup_db(models!(Node)).await;

    Node::create().id(1).exec(&mut db).await?;
    Node::create().id(2).parent_id(1).exec(&mut db).await?;
    Node::create().id(3).parent_id(2).exec(&mut db).await?;
    Node::create().id(4).exec(&mut db).await?;

    Node::filter_by_id(1).delete().exec(&mut db).await?;

    let ids: Vec<_> = Node::all()
        .exec(&mut db)
        .await?
        .into_iter()
        .map(|n| n.id)
        .collect();
    assert_eq!(ids, [4]);
    Ok(())
}

/// The engine cannot follow a self-referential `cascade` to an unknown depth
/// and rejects the delete before writing anything.
#[driver_test(requires(not(foreign_keys)))]
pub async fn self_referential_cascade_needs_database(t: &mut Test) -> Result<()> {
    use tree::*;

    let mut db = t.setup_db(models!(Node)).await;

    Node::create().id(1).exec(&mut db).await?;
    Node::create().id(2).parent_id(1).exec(&mut db).await?;

    let err = Node::filter_by_id(1)
        .delete()
        .exec(&mut db)
        .await
        .unwrap_err();
    assert!(err.is_unsupported_feature(), "{err}");
    assert_eq!(Node::all().exec(&mut db).await?.len(), 2);
    Ok(())
}

/// A badge belongs to a parent (`cascade`) and to an owner whose `has_one`
/// badge is required.
mod required_owner {
    #[derive(Debug, toasty::Model)]
    pub struct Parent {
        #[key]
        pub id: i64,

        #[has_many]
        pub badges: toasty::Deferred<Vec<Badge>>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Owner {
        #[key]
        pub id: i64,

        #[has_one]
        pub badge: toasty::Deferred<Badge>,
    }

    #[derive(Debug, toasty::Model)]
    pub struct Badge {
        #[key]
        pub id: i64,

        #[index]
        pub parent_id: i64,

        #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = cascade))]
        pub parent: toasty::Deferred<Parent>,

        #[unique]
        pub owner_id: Option<i64>,

        #[belongs_to(key = owner_id, references = id)]
        pub owner: toasty::Deferred<Option<Owner>>,
    }
}

/// Deleting a row whose owner requires it deletes the owner too, also when
/// the row goes by a cascade. A database cascade would not, so the engine
/// performs this cascade itself even where the constraint exists.
#[driver_test]
pub async fn cascade_deletes_owner_of_required_has_one(t: &mut Test) -> Result<()> {
    use required_owner::*;

    let mut db = t.setup_db(models!(Parent, Owner, Badge)).await;

    Parent::create().id(1).exec(&mut db).await?;
    Owner::create()
        .id(1)
        .badge(Badge::create().id(1).parent_id(1))
        .exec(&mut db)
        .await?;

    Parent::filter_by_id(1).delete().exec(&mut db).await?;

    assert!(Badge::all().exec(&mut db).await?.is_empty());
    assert!(Owner::all().exec(&mut db).await?.is_empty());
    Ok(())
}
