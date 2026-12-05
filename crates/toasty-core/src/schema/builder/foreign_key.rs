use super::{BuildSchema, table::truncate_identifier};
use crate::schema::{app, db, mapping};

impl BuildSchema<'_> {
    /// Derives `FOREIGN KEY` constraints from `#[belongs_to]` relations.
    ///
    /// Runs after every table and model mapping is built, since a constraint
    /// needs the columns of both the owning and the referenced table.
    ///
    /// Only relations declared directly on a root model are considered.
    /// A `belongs_to` inside an embedded enum variant gets no constraint.
    // TODO: embedded `belongs_to` (the key columns are variant-scoped).
    pub(super) fn build_foreign_keys(&mut self, app: &app::Schema) {
        if !self.db.foreign_keys {
            return;
        }

        let mut used_names = std::collections::HashSet::new();

        for model in app.models() {
            let app::Model::Root(model) = model else {
                continue;
            };

            for field in &model.fields {
                let app::FieldTy::BelongsTo(rel) = &field.ty else {
                    continue;
                };

                let Some(actions) = rel.foreign_key.constraint else {
                    continue;
                };

                let Some(mut fk) = self.foreign_key_for(model, rel, actions) else {
                    continue;
                };

                // Two relations on the same columns would collide; keep the
                // name unique within the schema.
                let base = fk.name.clone();
                let mut n = 1;
                while !used_names.insert(fk.name.clone()) {
                    n += 1;
                    fk.name = self.limit_identifier(format!("{base}_{n}"));
                }

                let table = self.mapping.model(model.id).table;
                self.tables[table.0].foreign_keys.push(fk);
            }
        }
    }

    fn foreign_key_for(
        &self,
        model: &app::ModelRoot,
        rel: &app::BelongsTo,
        actions: app::ForeignKeyActions,
    ) -> Option<db::ForeignKeyConstraint> {
        let source = self.mapping.model(model.id);
        let target = self.mapping.models.get(&rel.target)?;

        let mut columns = vec![];
        let mut references_columns = vec![];

        for fk_field in &rel.foreign_key.fields {
            if fk_field.source.model != model.id || fk_field.target.model != rel.target {
                return None;
            }
            columns.push(single_column(source.fields.get(fk_field.source.index)?)?);
            references_columns.push(single_column(target.fields.get(fk_field.target.index)?)?);
        }

        if columns.is_empty() {
            return None;
        }

        // The database only accepts a foreign key that references a primary
        // key or a unique constraint. A relation that references anything
        // else still works at the application level; it just gets no
        // database constraint.
        let target_table = &self.tables[target.table.0];
        let covers = |cols: &[db::ColumnId]| {
            cols.len() == references_columns.len()
                && cols.iter().all(|c| references_columns.contains(c))
        };
        let referenced_is_unique = covers(&target_table.primary_key.columns)
            || target_table.indices.iter().any(|index| {
                index.unique && covers(&index.columns.iter().map(|c| c.column).collect::<Vec<_>>())
            });
        if !referenced_is_unique {
            return None;
        }

        let table = &self.tables[source.table.0];
        let mut name = format!("fk_{}", table.name);
        for column in &columns {
            name.push('_');
            name.push_str(&table.columns[column.index].name);
        }

        Some(db::ForeignKeyConstraint {
            name: self.limit_identifier(name),
            columns,
            references_table: target.table,
            references_columns,
            on_delete: actions.on_delete,
            on_update: actions.on_update,
        })
    }

    fn limit_identifier(&self, name: String) -> String {
        match self.db.max_identifier_length {
            Some(limit) => truncate_identifier(name, limit),
            None => name,
        }
    }
}

/// Resolves a mapped field to the single column that stores it, looking
/// through newtype embedded structs. Returns `None` for anything spanning
/// zero or several columns.
fn single_column(mut field: &mapping::Field) -> Option<db::ColumnId> {
    loop {
        match field {
            mapping::Field::Primitive(p) => return Some(p.column),
            mapping::Field::Struct(s) if s.fields.len() == 1 => field = &s.fields[0],
            _ => return None,
        }
    }
}
