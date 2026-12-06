//! Relations whose delete cascade can be left to database foreign keys.
//!
//! When a row is deleted, Toasty deletes (or detaches) the rows that its
//! `has_one` / `has_many` relations point at, one statement per relation,
//! before it deletes the row itself. If the database already has a
//! `FOREIGN KEY` constraint that does the same thing, those statements are
//! redundant. With
//! [`Builder::rely_on_database_foreign_keys`](crate::db::Builder::rely_on_database_foreign_keys)
//! enabled, the engine skips them for the relations computed here.

use std::collections::HashSet;

use toasty_core::{
    Schema,
    driver::Capability,
    schema::{
        app::{self, Field, FieldId, FieldTy},
        db::{self, ReferentialAction},
        mapping,
    },
};

/// Returns the `has_one` / `has_many` fields whose delete cascade the
/// database performs exactly as Toasty would.
///
/// A field qualifies only when all of the following hold:
///
/// * The driver creates foreign keys ([`Capability::foreign_keys`]).
/// * The paired `belongs_to` has a database constraint (it is not
///   `foreign_key(disabled)`, and it references a unique key).
/// * The constraint's `ON DELETE` matches what Toasty does: `CASCADE` when the
///   `belongs_to` is required (Toasty deletes the children), `SET NULL` when
///   it is optional (Toasty clears the key).
/// * For `SET NULL`, the child model has no `#[version]` field, since Toasty's
///   own `UPDATE` would advance it and the database's does not.
/// * For `CASCADE`, the whole subtree below the children qualifies too: every
///   `has_one` / `has_many` on the child model qualifies by these same rules,
///   and no `belongs_to` on it (other than the one being followed) pairs with
///   a required `has_one`, because deleting the child would make Toasty delete
///   that owner, which no foreign key does.
pub(crate) fn database_cascades(schema: &Schema, capability: &Capability) -> HashSet<FieldId> {
    let mut fields = HashSet::new();

    if !capability.foreign_keys {
        return fields;
    }

    let check = Check { schema };
    for model in schema.app.models() {
        let app::Model::Root(model) = model else {
            continue;
        };
        for field in &model.fields {
            if field.ty.is_has_one() || field.ty.is_has_many() {
                let mut visiting = vec![];
                if check.has_n(field, &mut visiting) {
                    fields.insert(field.id);
                }
            }
        }
    }

    fields
}

struct Check<'a> {
    schema: &'a Schema,
}

impl Check<'_> {
    /// Whether deleting the source rows of `field` (a `has_one` /
    /// `has_many`) needs no statement from Toasty for this relation.
    ///
    /// `visiting` holds the relations being checked further up. A relation
    /// reached again closes a cycle (e.g. a self-referential tree); it is
    /// taken as qualifying, since each edge of the cycle is checked on its
    /// own when first reached.
    fn has_n(&self, field: &Field, visiting: &mut Vec<FieldId>) -> bool {
        if visiting.contains(&field.id) {
            return true;
        }

        let FieldTy::Has(has) = &field.ty else {
            return false;
        };
        let pair = self.schema.app.field(has.pair_id);
        let Some(constraint) = self.constraint(pair) else {
            return false;
        };

        if pair.nullable {
            // Toasty sets the key to NULL; the children stay.
            constraint.on_delete == ReferentialAction::SetNull
                && self
                    .schema
                    .app
                    .model(pair.id.model)
                    .as_root()
                    .is_some_and(|child| child.version_field().is_none())
        } else {
            // Toasty deletes the children, which in turn runs their own
            // delete relations.
            if constraint.on_delete != ReferentialAction::Cascade {
                return false;
            }
            visiting.push(field.id);
            let ok = self.deleted_model(pair, visiting);
            visiting.pop();
            ok
        }
    }

    /// Whether deleting rows of `via`'s model, reached through `via` (a
    /// `belongs_to`), needs no statement from Toasty.
    fn deleted_model(&self, via: &Field, visiting: &mut Vec<FieldId>) -> bool {
        let Some(model) = self.schema.app.model(via.id.model).as_root() else {
            return false;
        };

        model.fields.iter().all(|field| match &field.ty {
            FieldTy::Has(_) => self.has_n(field, visiting),
            // Deleting a row whose required `has_one` owner loses it makes
            // Toasty delete the owner. The relation being followed is
            // skipped, as the lowering does.
            FieldTy::BelongsTo(belongs_to) if field.id != via.id => {
                belongs_to.pair.is_none_or(|pair| {
                    let pair = self.schema.app.field(pair);
                    !(pair.ty.is_has_one() && !pair.nullable)
                })
            }
            _ => true,
        })
    }

    /// The database constraint created for `belongs_to`, if any.
    fn constraint(&self, field: &Field) -> Option<&db::ForeignKeyConstraint> {
        let FieldTy::BelongsTo(belongs_to) = &field.ty else {
            return None;
        };
        belongs_to.foreign_key.constraint?;

        let source = self.schema.mapping.model(field.id.model);
        let target = self.schema.mapping.models.get(&belongs_to.target)?;

        let mut columns = vec![];
        for fk_field in &belongs_to.foreign_key.fields {
            columns.push(single_column(source.fields.get(fk_field.source.index)?)?);
        }

        self.schema
            .db
            .table(source.table)
            .foreign_keys
            .iter()
            .find(|fk| fk.references_table == target.table && fk.columns == columns)
    }
}

/// The single column storing a mapped field, looking through newtype
/// embedded structs.
fn single_column(mut field: &mapping::Field) -> Option<db::ColumnId> {
    loop {
        match field {
            mapping::Field::Primitive(p) => return Some(p.column),
            mapping::Field::Struct(s) if s.fields.len() == 1 => field = &s.fields[0],
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::database_cascades;
    use crate::engine::test_util::{test_schema_postgresql, test_schema_with};
    use crate::schema::Model;
    use toasty_core::{
        driver::Capability,
        schema::app::{FieldId, ModelId},
    };

    fn field(schema: &toasty_core::Schema, model: ModelId, name: &str) -> FieldId {
        schema
            .app
            .model(model)
            .as_root_unwrap()
            .field_by_name(name)
            .unwrap()
            .id
    }

    /// Parent -> Child (CASCADE) -> Grandchild (CASCADE), Parent -> Note
    /// (SET NULL).
    mod all_cascade {
        use crate as toasty;

        #[allow(dead_code)]
        #[derive(toasty::Model)]
        pub(super) struct Parent {
            #[key]
            pub(super) id: i64,
            #[has_many]
            pub(super) children: toasty::Deferred<Vec<Child>>,
            #[has_many]
            pub(super) notes: toasty::Deferred<Vec<Note>>,
        }

        #[allow(dead_code)]
        #[derive(toasty::Model)]
        pub(super) struct Child {
            #[key]
            pub(super) id: i64,
            #[index]
            pub(super) parent_id: i64,
            #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = cascade))]
            pub(super) parent: toasty::Deferred<Parent>,
            #[has_many]
            pub(super) grandchildren: toasty::Deferred<Vec<Grandchild>>,
        }

        #[allow(dead_code)]
        #[derive(toasty::Model)]
        pub(super) struct Grandchild {
            #[key]
            pub(super) id: i64,
            #[index]
            pub(super) child_id: i64,
            #[belongs_to(key = child_id, references = id, foreign_key(on_delete = cascade))]
            pub(super) child: toasty::Deferred<Child>,
        }

        #[allow(dead_code)]
        #[derive(toasty::Model)]
        pub(super) struct Note {
            #[key]
            pub(super) id: i64,
            #[index]
            pub(super) parent_id: Option<i64>,
            #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = set_null))]
            pub(super) parent: toasty::Deferred<Option<Parent>>,
        }
    }

    fn all_cascade_models() -> Vec<toasty_core::schema::app::Model> {
        use all_cascade::*;
        vec![
            Parent::schema(),
            Child::schema(),
            Grandchild::schema(),
            Note::schema(),
        ]
    }

    #[test]
    fn matching_actions_are_left_to_the_database() {
        use all_cascade::*;
        let schema = test_schema_postgresql(&all_cascade_models());
        let set = database_cascades(&schema, &Capability::POSTGRESQL);

        assert!(set.contains(&field(&schema, Parent::id(), "children")));
        assert!(set.contains(&field(&schema, Parent::id(), "notes")));
        assert!(set.contains(&field(&schema, Child::id(), "grandchildren")));
        assert_eq!(set.len(), 3);
    }

    #[test]
    fn nothing_without_foreign_key_support() {
        let schema = test_schema_with(&all_cascade_models());
        assert!(database_cascades(&schema, &Capability::SQLITE).is_empty());
    }

    /// The grandchild keeps the default RESTRICT: the database would reject
    /// deleting a child that still has grandchildren, so neither the child
    /// nor the grandchild relation may be skipped.
    mod restrict_below {
        use crate as toasty;

        #[allow(dead_code)]
        #[derive(toasty::Model)]
        pub(super) struct Parent {
            #[key]
            pub(super) id: i64,
            #[has_many]
            pub(super) children: toasty::Deferred<Vec<Child>>,
        }

        #[allow(dead_code)]
        #[derive(toasty::Model)]
        pub(super) struct Child {
            #[key]
            pub(super) id: i64,
            #[index]
            pub(super) parent_id: i64,
            #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = cascade))]
            pub(super) parent: toasty::Deferred<Parent>,
            #[has_many]
            pub(super) grandchildren: toasty::Deferred<Vec<Grandchild>>,
            #[has_many]
            pub(super) loose: toasty::Deferred<Vec<Loose>>,
        }

        #[allow(dead_code)]
        #[derive(toasty::Model)]
        pub(super) struct Grandchild {
            #[key]
            pub(super) id: i64,
            #[index]
            pub(super) child_id: i64,
            #[belongs_to(key = child_id, references = id)]
            pub(super) child: toasty::Deferred<Child>,
        }

        /// No constraint at all: the database would orphan these rows.
        #[allow(dead_code)]
        #[derive(toasty::Model)]
        pub(super) struct Loose {
            #[key]
            pub(super) id: i64,
            #[index]
            pub(super) child_id: i64,
            #[belongs_to(key = child_id, references = id, foreign_key(disabled))]
            pub(super) child: toasty::Deferred<Child>,
        }
    }

    #[test]
    fn restrict_or_missing_constraint_in_subtree_keeps_app_cascade() {
        use restrict_below::*;
        let schema = test_schema_postgresql(&[
            Parent::schema(),
            Child::schema(),
            Grandchild::schema(),
            Loose::schema(),
        ]);
        assert!(database_cascades(&schema, &Capability::POSTGRESQL).is_empty());
    }

    /// Mismatched actions: CASCADE on an optional key (Toasty would set it to
    /// NULL), and SET NULL on a model with a `#[version]` field.
    mod mismatched {
        use crate as toasty;

        #[allow(dead_code)]
        #[derive(toasty::Model)]
        pub(super) struct Parent {
            #[key]
            pub(super) id: i64,
            #[has_many]
            pub(super) optional_cascade: toasty::Deferred<Vec<OptionalCascade>>,
            #[has_many]
            pub(super) versioned: toasty::Deferred<Vec<Versioned>>,
        }

        #[allow(dead_code)]
        #[derive(toasty::Model)]
        pub(super) struct OptionalCascade {
            #[key]
            pub(super) id: i64,
            #[index]
            pub(super) parent_id: Option<i64>,
            #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = cascade))]
            pub(super) parent: toasty::Deferred<Option<Parent>>,
        }

        #[allow(dead_code)]
        #[derive(toasty::Model)]
        pub(super) struct Versioned {
            #[key]
            pub(super) id: i64,
            #[version]
            pub(super) version: u64,
            #[index]
            pub(super) parent_id: Option<i64>,
            #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = set_null))]
            pub(super) parent: toasty::Deferred<Option<Parent>>,
        }
    }

    #[test]
    fn mismatched_actions_keep_app_cascade() {
        use mismatched::*;
        let schema = test_schema_postgresql(&[
            Parent::schema(),
            OptionalCascade::schema(),
            Versioned::schema(),
        ]);
        assert!(database_cascades(&schema, &Capability::POSTGRESQL).is_empty());
    }

    /// A self-referential tree with CASCADE is left to the database.
    mod tree {
        use crate as toasty;

        #[allow(dead_code)]
        #[derive(toasty::Model)]
        pub(super) struct Node {
            #[key]
            pub(super) id: i64,
            #[index]
            pub(super) parent_id: Option<i64>,
            #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = cascade))]
            pub(super) parent: toasty::Deferred<Option<Node>>,
            #[has_many(pair = parent)]
            pub(super) children: toasty::Deferred<Vec<Node>>,
        }
    }

    #[test]
    fn optional_self_reference_needs_set_null() {
        // The key is optional, so Toasty sets it to NULL rather than
        // deleting; CASCADE does not match.
        let schema = test_schema_postgresql(&[tree::Node::schema()]);
        assert!(database_cascades(&schema, &Capability::POSTGRESQL).is_empty());
    }

    /// A required `has_one` owner of the child would be deleted by Toasty.
    mod has_one_owner {
        use crate as toasty;

        #[allow(dead_code)]
        #[derive(toasty::Model)]
        pub(super) struct Parent {
            #[key]
            pub(super) id: i64,
            #[has_many]
            pub(super) children: toasty::Deferred<Vec<Child>>,
        }

        #[allow(dead_code)]
        #[derive(toasty::Model)]
        pub(super) struct Child {
            #[key]
            pub(super) id: i64,
            #[index]
            pub(super) parent_id: i64,
            #[belongs_to(key = parent_id, references = id, foreign_key(on_delete = cascade))]
            pub(super) parent: toasty::Deferred<Parent>,
            #[unique]
            pub(super) owner_id: i64,
            #[belongs_to(key = owner_id, references = id, foreign_key(on_delete = cascade))]
            pub(super) owner: toasty::Deferred<Owner>,
        }

        #[allow(dead_code)]
        #[derive(toasty::Model)]
        pub(super) struct Owner {
            #[key]
            pub(super) id: i64,
            #[has_one]
            pub(super) child: toasty::Deferred<Child>,
        }
    }

    #[test]
    fn required_has_one_owner_keeps_app_cascade() {
        use has_one_owner::*;
        let schema = test_schema_postgresql(&[Parent::schema(), Child::schema(), Owner::schema()]);
        let set = database_cascades(&schema, &Capability::POSTGRESQL);
        assert!(!set.contains(&field(&schema, Parent::id(), "children")));
        // Deleting an owner deletes its child, which has nothing below it.
        assert!(set.contains(&field(&schema, Owner::id(), "child")));
    }
}
