use super::Context;
use crate::schema::db;

/// A single foreign-key-level change between two table versions.
///
/// Computed by [`ForeignKey::diff`].
pub enum ForeignKey<'a> {
    /// A new constraint was added.
    Create(&'a db::ForeignKeyConstraint),
    /// An existing constraint was dropped.
    Drop(&'a db::ForeignKeyConstraint),
    /// A constraint was modified (columns, referenced table, or referential
    /// actions changed). Databases cannot alter a constraint in place, so
    /// this is applied as a drop followed by an add.
    Alter {
        /// The constraint definition before the change.
        previous: &'a db::ForeignKeyConstraint,
        /// The constraint definition after the change.
        next: &'a db::ForeignKeyConstraint,
    },
}

impl<'a> ForeignKey<'a> {
    /// Computes the diff between two foreign key slices.
    ///
    /// Constraints are matched by name. A matched pair is reported as
    /// [`Alter`](Self::Alter) when its columns, referenced table, referenced
    /// columns, or referential actions differ; renamed columns and tables
    /// are followed through the context's rename hints.
    ///
    /// # Examples
    ///
    /// ```ignore
    /// use toasty_core::schema::{db, diff};
    ///
    /// let previous = db::Schema::default();
    /// let next = db::Schema::default();
    /// let hints = diff::RenameHints::new();
    /// let cx = diff::Context::new(&previous, &next, &hints);
    /// assert!(diff::ForeignKey::diff(&cx, &[], &[]).is_empty());
    /// ```
    pub fn diff(
        cx: &Context<'a>,
        previous: &'a [db::ForeignKeyConstraint],
        next: &'a [db::ForeignKeyConstraint],
    ) -> Vec<Self> {
        let mut changes = vec![];
        let mut matched = vec![false; next.len()];

        for previous in previous {
            let Some(i) = next.iter().position(|next| next.name == previous.name) else {
                changes.push(Self::Drop(previous));
                continue;
            };

            matched[i] = true;
            let next = &next[i];

            if has_diff(cx, previous, next) {
                changes.push(Self::Alter { previous, next });
            }
        }

        for (next, matched) in next.iter().zip(matched) {
            if !matched {
                changes.push(Self::Create(next));
            }
        }

        changes
    }
}

fn has_diff(
    cx: &Context<'_>,
    previous: &db::ForeignKeyConstraint,
    next: &db::ForeignKeyConstraint,
) -> bool {
    if previous.on_delete != next.on_delete
        || previous.on_update != next.on_update
        || previous.columns.len() != next.columns.len()
        || previous.references_columns.len() != next.references_columns.len()
    {
        return true;
    }

    let table_matches = match cx.rename_hints().get_table(previous.references_table) {
        Some(renamed_to) => renamed_to == next.references_table,
        None => {
            cx.previous().table(previous.references_table).name
                == cx.next().table(next.references_table).name
        }
    };

    if !table_matches {
        return true;
    }

    let column_matches =
        |previous: db::ColumnId, next: db::ColumnId| match cx.rename_hints().get_column(previous) {
            Some(renamed_to) => renamed_to == next,
            None => cx.previous().column(previous).name == cx.next().column(next).name,
        };

    let columns = previous.columns.iter().zip(&next.columns);
    let references = previous
        .references_columns
        .iter()
        .zip(&next.references_columns);

    !columns
        .chain(references)
        .all(|(previous, next)| column_matches(*previous, *next))
}
