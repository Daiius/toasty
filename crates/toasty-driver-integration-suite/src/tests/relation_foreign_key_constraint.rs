//! Database `FOREIGN KEY` constraints created from `#[belongs_to]`.
//!
//! Most of these run only where the driver creates constraints
//! (`Capability::foreign_keys`); elsewhere `foreign_key(...)` is ignored.
//! The write-order test runs on every SQL driver, so a regression shows up
//! even where nothing enforces the constraint.

use crate::prelude::*;

use toasty_core::{
    driver::Operation,
    schema::db::TableId,
    stmt::{InsertTarget, Statement, UpdateTarget},
};

/// The tables written by the INSERTs and UPDATEs sent to the driver, in
/// execution order, tagged with `"insert"` / `"update"`.
fn write_order(t: &Test) -> Vec<(&'static str, TableId)> {
    let log = t.log();
    let mut writes = vec![];
    while !log.is_empty() {
        let stmt = match log.pop_op() {
            Operation::Insert(op) => op.stmt,
            Operation::QuerySql(op) => op.stmt,
            _ => continue,
        };
        match stmt {
            Statement::Insert(insert) => {
                if let InsertTarget::Table(target) = insert.target {
                    writes.push(("insert", target.table));
                }
            }
            Statement::Update(update) => {
                if let UpdateTarget::Table(table) = update.target {
                    writes.push(("update", table));
                }
            }
            _ => {}
        }
    }
    writes
}

fn position(writes: &[(&str, TableId)], kind: &str, table: TableId) -> usize {
    writes
        .iter()
        .position(|&(k, t)| k == kind && t == table)
        .unwrap_or_else(|| panic!("no {kind} of {table:?}; writes={writes:?}"))
}

/// With the default `restrict`, deleting a parent that still has children
/// fails, whether or not the parent declares a `has_many`.
#[driver_test]
pub async fn restrict_blocks_parent_delete_without_has_many(t: &mut Test) -> Result<()> {
    #[derive(Debug, toasty::Model)]
    struct Parent {
        #[key]
        #[auto]
        id: uuid::Uuid,
    }

    #[derive(Debug, toasty::Model)]
    struct Child {
        #[key]
        #[auto]
        id: uuid::Uuid,

        #[index]
        parent_id: uuid::Uuid,

        #[belongs_to(key = parent_id, references = id)]
        parent: toasty::Deferred<Parent>,
    }

    let mut db = t.setup_db(models!(Parent, Child)).await;

    let parent = toasty::create!(Parent {}).exec(&mut db).await?;
    let child = toasty::create!(Child {
        parent_id: parent.id
    })
    .exec(&mut db)
    .await?;

    let err = Parent::filter_by_id(parent.id)
        .delete()
        .exec(&mut db)
        .await
        .unwrap_err();
    assert!(err.is_foreign_key_violation(), "{err}");
    Child::filter_by_id(child.id).get(&mut db).await?;
    Parent::filter_by_id(parent.id).get(&mut db).await?;

    // Removing the child first makes the delete succeed.
    Child::filter_by_id(child.id).delete().exec(&mut db).await?;
    Parent::filter_by_id(parent.id)
        .delete()
        .exec(&mut db)
        .await?;
    Ok(())
}

/// A child row must reference an existing parent.
#[driver_test(requires(foreign_keys))]
pub async fn rejects_dangling_reference(t: &mut Test) -> Result<()> {
    #[derive(Debug, toasty::Model)]
    struct Parent {
        #[key]
        #[auto]
        id: uuid::Uuid,
    }

    #[derive(Debug, toasty::Model)]
    struct Child {
        #[key]
        #[auto]
        id: uuid::Uuid,

        #[index]
        parent_id: uuid::Uuid,

        #[belongs_to(key = parent_id, references = id)]
        parent: toasty::Deferred<Parent>,
    }

    let mut db = t.setup_db(models!(Parent, Child)).await;

    let result = toasty::create!(Child {
        parent_id: uuid::Uuid::new_v4()
    })
    .exec(&mut db)
    .await;
    let err = result.unwrap_err();
    assert!(err.is_foreign_key_violation(), "{err}");
    Ok(())
}

/// `foreign_key(disabled)` creates no constraint, as before.
#[driver_test(requires(foreign_keys))]
pub async fn disabled_allows_dangling_reference(t: &mut Test) -> Result<()> {
    #[derive(Debug, toasty::Model)]
    struct Parent {
        #[key]
        #[auto]
        id: uuid::Uuid,
    }

    #[derive(Debug, toasty::Model)]
    struct Child {
        #[key]
        #[auto]
        id: uuid::Uuid,

        #[index]
        parent_id: uuid::Uuid,

        #[belongs_to(key = parent_id, references = id, foreign_key(disabled))]
        parent: toasty::Deferred<Parent>,
    }

    let mut db = t.setup_db(models!(Parent, Child)).await;

    toasty::create!(Child {
        parent_id: uuid::Uuid::new_v4()
    })
    .exec(&mut db)
    .await?;
    Ok(())
}

/// `on_delete = cascade` lets the database delete children Toasty does not
/// know about (no `has_many` on the parent).
#[driver_test(requires(foreign_keys))]
pub async fn cascade_deletes_children_in_database(t: &mut Test) -> Result<()> {
    #[derive(Debug, toasty::Model)]
    struct Parent {
        #[key]
        #[auto]
        id: uuid::Uuid,
    }

    #[derive(Debug, toasty::Model)]
    struct Child {
        #[key]
        #[auto]
        id: uuid::Uuid,

        #[index]
        parent_id: uuid::Uuid,

        #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = cascade))]
        parent: toasty::Deferred<Parent>,
    }

    let mut db = t.setup_db(models!(Parent, Child)).await;

    let parent = toasty::create!(Parent {}).exec(&mut db).await?;
    let child = toasty::create!(Child {
        parent_id: parent.id
    })
    .exec(&mut db)
    .await?;

    Parent::filter_by_id(parent.id)
        .delete()
        .exec(&mut db)
        .await?;
    assert!(Child::filter_by_id(child.id).get(&mut db).await.is_err());
    Ok(())
}

/// `on_delete = set_null` clears an optional key in the database.
#[driver_test(requires(foreign_keys))]
pub async fn set_null_clears_optional_key(t: &mut Test) -> Result<()> {
    #[derive(Debug, toasty::Model)]
    struct Parent {
        #[key]
        #[auto]
        id: uuid::Uuid,
    }

    #[derive(Debug, toasty::Model)]
    struct Child {
        #[key]
        #[auto]
        id: uuid::Uuid,

        #[index]
        parent_id: Option<uuid::Uuid>,

        #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = set_null))]
        parent: toasty::Deferred<Option<Parent>>,
    }

    let mut db = t.setup_db(models!(Parent, Child)).await;

    let parent = toasty::create!(Parent {}).exec(&mut db).await?;
    let child = toasty::create!(Child {
        parent_id: parent.id
    })
    .exec(&mut db)
    .await?;

    Parent::filter_by_id(parent.id)
        .delete()
        .exec(&mut db)
        .await?;
    let child = Child::filter_by_id(child.id).get(&mut db).await?;
    assert!(child.parent_id.is_none());
    Ok(())
}

/// A `has_many` on the parent does not imply a cascade: without
/// `on_delete`, the default `restrict` blocks deleting a parent with
/// children, enforced by the database or by the engine.
#[driver_test]
pub async fn has_many_does_not_imply_cascade(t: &mut Test) -> Result<()> {
    #[derive(Debug, toasty::Model)]
    struct Parent {
        #[key]
        #[auto]
        id: uuid::Uuid,

        #[has_many]
        children: toasty::Deferred<Vec<Child>>,
    }

    #[derive(Debug, toasty::Model)]
    struct Child {
        #[key]
        #[auto]
        id: uuid::Uuid,

        #[index]
        parent_id: uuid::Uuid,

        #[belongs_to(key = parent_id, references = id)]
        parent: toasty::Deferred<Parent>,
    }

    let mut db = t.setup_db(models!(Parent, Child)).await;

    let parent = toasty::create!(Parent { children: [{}, {}] })
        .exec(&mut db)
        .await?;
    assert_eq!(parent.children().exec(&mut db).await?.len(), 2);

    let err = Parent::filter_by_id(parent.id)
        .delete()
        .exec(&mut db)
        .await
        .unwrap_err();
    assert!(err.is_foreign_key_violation(), "{err}");
    assert_eq!(Child::all().exec(&mut db).await?.len(), 2);

    parent.children().delete().exec(&mut db).await?;
    parent.delete().exec(&mut db).await?;
    Ok(())
}

/// A composite key referencing a unique pair that is not the primary key,
/// with `ON UPDATE CASCADE` / `ON DELETE CASCADE`.
#[driver_test(requires(foreign_keys))]
pub async fn composite_unique_reference_cascades(t: &mut Test) -> Result<()> {
    #[derive(Debug, toasty::Model)]
    #[unique(owner_id, id)]
    struct Folder {
        #[key]
        #[auto]
        id: uuid::Uuid,

        owner_id: uuid::Uuid,
    }

    #[derive(Debug, toasty::Model)]
    #[index(owner_id, folder_id)]
    struct Item {
        #[key]
        #[auto]
        id: uuid::Uuid,

        owner_id: uuid::Uuid,

        folder_id: uuid::Uuid,

        #[belongs_to(
            key = [owner_id, folder_id],
            references = [owner_id, id],
            foreign_key(on_action = cascade),
        )]
        folder: toasty::Deferred<Folder>,
    }

    let mut db = t.setup_db(models!(Folder, Item)).await;

    let owner = uuid::Uuid::new_v4();
    let folder = toasty::create!(Folder { owner_id: owner })
        .exec(&mut db)
        .await?;
    let item = toasty::create!(Item {
        owner_id: owner,
        folder_id: folder.id,
    })
    .exec(&mut db)
    .await?;

    // The pair must match: same folder, other owner is rejected.
    let wrong_owner = toasty::create!(Item {
        owner_id: uuid::Uuid::new_v4(),
        folder_id: folder.id,
    })
    .exec(&mut db)
    .await;
    assert!(wrong_owner.is_err());

    // ON UPDATE CASCADE moves the child with its parent.
    let new_owner = uuid::Uuid::new_v4();
    Folder::filter_by_id(folder.id)
        .update()
        .owner_id(new_owner)
        .exec(&mut db)
        .await?;
    let item = Item::filter_by_id(item.id).get(&mut db).await?;
    assert_eq!(item.owner_id, new_owner);

    // ON DELETE CASCADE removes it.
    Folder::filter_by_id(folder.id)
        .delete()
        .exec(&mut db)
        .await?;
    assert!(Item::filter_by_id(item.id).get(&mut db).await.is_err());
    Ok(())
}

/// A nested create writes the parent before anything that references it, for
/// every key type: new children (`has_many` / `has_one`, nested further), and
/// existing rows re-pointed at the new parent. A client-generated key (UUID)
/// is known before the parent's INSERT runs, so nothing but this ordering
/// keeps the referencing writes from going first, which a `FOREIGN KEY`
/// constraint rejects.
#[driver_test(id(ID), requires(sql))]
pub async fn nested_create_writes_parent_first(t: &mut Test) -> Result<()> {
    #[derive(Debug, toasty::Model)]
    struct Parent {
        #[key]
        #[auto]
        id: ID,

        #[has_many]
        children: toasty::Deferred<Vec<Child>>,

        #[has_one]
        profile: toasty::Deferred<Option<Profile>>,
    }

    #[derive(Debug, toasty::Model)]
    struct Child {
        #[key]
        #[auto]
        id: ID,

        #[index]
        parent_id: Option<ID>,

        #[belongs_to(key = parent_id, references = id)]
        parent: toasty::Deferred<Option<Parent>>,

        #[has_many]
        grandchildren: toasty::Deferred<Vec<Grandchild>>,
    }

    #[derive(Debug, toasty::Model)]
    struct Grandchild {
        #[key]
        #[auto]
        id: ID,

        #[index]
        child_id: ID,

        #[belongs_to(key = child_id, references = id)]
        child: toasty::Deferred<Child>,
    }

    #[derive(Debug, toasty::Model)]
    struct Profile {
        #[key]
        #[auto]
        id: ID,

        #[unique]
        parent_id: ID,

        #[belongs_to(key = parent_id, references = id)]
        parent: toasty::Deferred<Parent>,
    }

    let mut db = t
        .setup_db(models!(Parent, Child, Grandchild, Profile))
        .await;
    let parents = table_id(&db, "parents");
    let children = table_id(&db, "children");
    let grandchildren = table_id(&db, "grandchildren");
    let profiles = table_id(&db, "profiles");

    // New children, nested two levels deep.
    t.log().clear();
    let parent = toasty::create!(Parent {
        children: [{ grandchildren: [{}, {}] }, {}],
        profile: {},
    })
    .exec(&mut db)
    .await?;

    let writes = write_order(t);
    let parent_insert = position(&writes, "insert", parents);
    assert!(
        parent_insert < position(&writes, "insert", children),
        "{writes:?}"
    );
    assert!(
        parent_insert < position(&writes, "insert", profiles),
        "{writes:?}"
    );
    assert!(
        position(&writes, "insert", children) < position(&writes, "insert", grandchildren),
        "{writes:?}"
    );
    assert_eq!(parent.children().exec(&mut db).await?.len(), 2);
    assert!(parent.profile().exec(&mut db).await?.is_some());

    // An existing child re-pointed at a new parent.
    let orphan = toasty::create!(Child {}).exec(&mut db).await?;
    t.log().clear();
    let adopter = Parent::create().children([&orphan]).exec(&mut db).await?;

    let writes = write_order(t);
    assert!(
        position(&writes, "insert", parents) < position(&writes, "update", children),
        "{writes:?}"
    );
    let orphan = Child::get_by_id(&mut db, &orphan.id).await?;
    assert_eq!(orphan.parent_id, Some(adopter.id));
    Ok(())
}

/// The shape of a sign-up: create a user together with its first login
/// account in one nested create, with a cascading constraint on the account.
#[driver_test(id(ID), requires(foreign_keys))]
pub async fn nested_create_user_with_account(t: &mut Test) -> Result<()> {
    #[derive(Debug, toasty::Model)]
    struct User {
        #[key]
        #[auto]
        id: ID,

        name: String,

        image: Option<String>,

        #[has_many]
        accounts: toasty::Deferred<Vec<Account>>,
    }

    #[derive(Debug, toasty::Model)]
    #[unique(provider, provider_account_id)]
    struct Account {
        #[key]
        #[auto]
        id: ID,

        #[index]
        user_id: ID,

        #[belongs_to(key = user_id, references = id, foreign_key(on_delete = cascade))]
        user: toasty::Deferred<User>,

        provider: String,

        provider_account_id: String,
    }

    let mut db = t.setup_db(models!(User, Account)).await;

    let name = "Alice".to_string();
    let image: Option<String> = None;
    let provider = "github".to_string();
    let provider_account_id = "12345".to_string();
    let user = toasty::create!(User {
        name,
        image,
        accounts: [{ provider, provider_account_id }],
    })
    .exec(&mut db)
    .await?;

    let account = Account::filter_by_provider_and_provider_account_id("github", "12345")
        .get(&mut db)
        .await?;
    assert_eq!(account.user_id, user.id);
    assert_eq!(user.accounts().exec(&mut db).await?.len(), 1);

    user.delete().exec(&mut db).await?;
    assert!(Account::all().exec(&mut db).await?.is_empty());
    Ok(())
}

/// Re-pointing a `belongs_to` whose pair is a required `has_one` deletes the
/// previous owner (it lost its required pair), and only that one: the new
/// owner's current pair is detached, but the new owner keeps existing. The
/// previous owner is read before the re-point and deleted after it, so the
/// default `RESTRICT` constraint never sees it deleted while still
/// referenced.
#[driver_test]
pub async fn repoint_required_has_one_deletes_only_previous_owner(t: &mut Test) -> Result<()> {
    #[derive(Debug, toasty::Model)]
    struct User {
        #[key]
        #[auto]
        id: uuid::Uuid,

        #[has_one]
        profile: toasty::Deferred<Profile>,
    }

    #[derive(Debug, toasty::Model)]
    struct Profile {
        #[key]
        #[auto]
        id: uuid::Uuid,

        #[unique]
        user_id: Option<uuid::Uuid>,

        #[belongs_to(key = user_id, references = id)]
        user: toasty::Deferred<Option<User>>,
    }

    let mut db = t.setup_db(models!(User, Profile)).await;

    let previous = User::create()
        .profile(Profile::create())
        .exec(&mut db)
        .await?;
    let next = User::create()
        .profile(Profile::create())
        .exec(&mut db)
        .await?;
    let mut moving = previous.profile().exec(&mut db).await?;
    let detached = next.profile().exec(&mut db).await?;

    moving.update().user(&next).exec(&mut db).await?;

    assert!(User::get_by_id(&mut db, &previous.id).await.is_err());
    User::get_by_id(&mut db, &next.id).await?;
    let moving = Profile::get_by_id(&mut db, &moving.id).await?;
    assert_eq!(moving.user_id, Some(next.id));
    let detached = Profile::get_by_id(&mut db, &detached.id).await?;
    assert_eq!(detached.user_id, None);
    Ok(())
}
