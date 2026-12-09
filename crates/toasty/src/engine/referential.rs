//! What happens to referencing rows when a row is deleted.
//!
//! Each `#[belongs_to]` declares, with `foreign_key(on_delete = ..)`, what
//! deleting its target does to the rows that reference it: `restrict` (the
//! default), `no_action`, `cascade`, `set_null` or `set_default`. Where the
//! database has the `FOREIGN KEY` constraint and can carry the action out
//! exactly as declared, the engine leaves it to the database and issues only
//! the parent's `DELETE`. Everywhere else (databases without foreign key
//! constraints, relations without one) the engine performs the action
//! itself, before the parent's `DELETE`.
//!
//! `foreign_key(disabled)` opts out of both: no constraint, and nothing done
//! by the engine. The application manages those rows.

use std::collections::{HashMap, HashSet};

use toasty_core::{
    Schema,
    driver::Capability,
    schema::{
        app::{self, Field, FieldId, FieldTy, ModelId},
        db::{self, ReferentialAction},
        mapping,
    },
};

/// The `on_delete` handling of every `belongs_to` in a schema.
#[derive(Debug, Default)]
pub(crate) struct Referential {
    /// The `belongs_to` fields (on root models, not disabled) that reference
    /// each model, in schema order.
    incoming: HashMap<ModelId, Vec<FieldId>>,

    /// The `belongs_to` fields whose `on_delete` the database performs.
    database: HashSet<FieldId>,
}

impl Referential {
    #[cfg_attr(feature = "schemata", schemata_macro::mutate("Referential::new"))]
    pub(crate) fn new(schema: &Schema, capability: &Capability) -> Referential {
        let mut referential = Referential::default();

        for model in schema.app.models() {
            let app::Model::Root(model) = model else {
                continue;
            };
            for field in &model.fields {
                if let FieldTy::BelongsTo(belongs_to) = &field.ty
                    && belongs_to.foreign_key.constraint.is_some()
                    && !belongs_to.foreign_key.fields.is_empty()
                {
                    referential
                        .incoming
                        .entry(belongs_to.target)
                        .or_default()
                        .push(field.id);
                }
            }
        }

        if capability.foreign_keys {
            let check = Check {
                schema,
                incoming: &referential.incoming,
            };
            let mut database = HashSet::new();
            for fields in referential.incoming.values() {
                for &field in fields {
                    if check.database_performs(field, &mut vec![]) {
                        database.insert(field);
                    }
                }
            }
            referential.database = database;
        }

        referential
    }

    /// The `belongs_to` fields that reference `model` and declare an
    /// `on_delete` action (that is, are not `foreign_key(disabled)`).
    #[cfg_attr(feature = "schemata", schemata_macro::mutate("Referential::incoming"))]
    pub(crate) fn incoming(&self, model: ModelId) -> &[FieldId] {
        self.incoming.get(&model).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Whether the database performs the `on_delete` action of `belongs_to`,
    /// so the engine issues nothing for it.
    #[cfg_attr(
        feature = "schemata",
        schemata_macro::mutate("Referential::is_database")
    )]
    pub(crate) fn is_database(&self, belongs_to: FieldId) -> bool {
        self.database.contains(&belongs_to)
    }
}

struct Check<'a> {
    schema: &'a Schema,
    incoming: &'a HashMap<ModelId, Vec<FieldId>>,
}

impl Check<'_> {
    /// Whether the database, on its own, leaves the same rows behind as the
    /// engine would when a target row of `field` (a `belongs_to`) is deleted.
    ///
    /// `visiting` holds the relations being checked further up. Reaching one
    /// again closes a cycle (e.g. a self-referential tree); each edge of the
    /// cycle is judged on its own when first reached.
    #[cfg_attr(
        feature = "schemata",
        schemata_macro::mutate("Check::database_performs")
    )]
    fn database_performs(&self, field: FieldId, visiting: &mut Vec<FieldId>) -> bool {
        if visiting.contains(&field) {
            return true;
        }

        let field = self.schema.app.field(field);
        let FieldTy::BelongsTo(belongs_to) = &field.ty else {
            return false;
        };
        let Some(actions) = belongs_to.foreign_key.constraint else {
            return false;
        };
        if self.constraint(field).is_none() {
            // The relation gets no database constraint (e.g. it references
            // a non-unique key), so the database does nothing.
            return false;
        }

        match actions.on_delete {
            ReferentialAction::Restrict | ReferentialAction::NoAction => true,
            // The database's UPDATE does not advance a `#[version]` field;
            // the engine's does.
            ReferentialAction::SetNull => self
                .schema
                .app
                .model(field.id.model)
                .as_root()
                .is_some_and(|child| child.version_field().is_none()),
            // Toasty does not emit column defaults, so the database would
            // set the key to NULL instead of the `#[default]` value.
            ReferentialAction::SetDefault => false,
            ReferentialAction::Cascade => {
                visiting.push(field.id);
                let ok = self.deleted_model(field, visiting);
                visiting.pop();
                ok
            }
        }
    }

    /// Whether deleting rows of `via`'s model through a database cascade
    /// leaves the same rows behind as the engine deleting them would.
    #[cfg_attr(feature = "schemata", schemata_macro::mutate("Check::deleted_model"))]
    fn deleted_model(&self, via: &Field, visiting: &mut Vec<FieldId>) -> bool {
        let Some(model) = self.schema.app.model(via.id.model).as_root() else {
            return false;
        };

        // Rows referencing the deleted children: every declared action below
        // must be one the database performs too.
        let below = self
            .incoming
            .get(&model.id)
            .into_iter()
            .flatten()
            .all(|&field| self.database_performs(field, visiting));

        // Deleting a row whose `belongs_to` pairs with a required `has_one`
        // makes the engine delete that owner, which no foreign key does.
        let owners = model.fields.iter().all(|field| match &field.ty {
            FieldTy::BelongsTo(belongs_to) if field.id != via.id => {
                belongs_to.pair.is_none_or(|pair| {
                    let pair = self.schema.app.field(pair);
                    !(pair.ty.is_has_one() && !pair.nullable)
                })
            }
            _ => true,
        });

        below && owners
    }

    /// The database constraint created for `field` (a `belongs_to`), if any.
    #[cfg_attr(feature = "schemata", schemata_macro::mutate("Check::constraint"))]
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
#[cfg_attr(feature = "schemata", schemata_macro::mutate("single_column"))]
fn single_column(mut field: &mapping::Field) -> Option<db::ColumnId> {
    loop {
        match field {
            mapping::Field::Primitive(p) => return Some(p.column),
            mapping::Field::Struct(s) if s.fields.len() == 1 => field = &s.fields[0],
            _ => return None,
        }
    }
}
