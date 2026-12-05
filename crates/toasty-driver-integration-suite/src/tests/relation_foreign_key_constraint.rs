//! Database `FOREIGN KEY` constraints created from `#[belongs_to]`.
//!
//! These run only where the driver creates constraints
//! (`Capability::foreign_keys`); elsewhere `foreign_key(...)` is ignored.

use crate::prelude::*;

/// With the default `RESTRICT`, the database rejects deleting a parent that
/// still has children when Toasty has no `has_many` to cascade through.
#[driver_test(requires(foreign_keys))]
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

    assert!(
        Parent::filter_by_id(parent.id)
            .delete()
            .exec(&mut db)
            .await
            .is_err(),
        "RESTRICT should reject deleting a referenced parent"
    );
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
    assert!(result.is_err(), "a dangling key should be rejected");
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

/// With a `has_many`, Toasty deletes the children before the parent, so the
/// default `RESTRICT` constraint never fires.
#[driver_test(requires(foreign_keys))]
pub async fn app_cascade_runs_before_restrict(t: &mut Test) -> Result<()> {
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

    parent.delete().exec(&mut db).await?;
    assert!(Child::all().exec(&mut db).await?.is_empty());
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
