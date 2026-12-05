use super::{ColumnId, Table, TableId};

use std::fmt;

/// A database-level `FOREIGN KEY` constraint on a table.
///
/// Derived from a model's `#[belongs_to]` relation when the driver supports
/// foreign key constraints (see
/// [`Capability::foreign_keys`](crate::driver::Capability::foreign_keys)).
///
/// # Examples
///
/// ```
/// use toasty_core::schema::db::{ColumnId, ForeignKeyConstraint, ReferentialAction, TableId};
///
/// let fk = ForeignKeyConstraint {
///     name: "fk_todos_user_id".to_string(),
///     columns: vec![ColumnId { table: TableId(1), index: 1 }],
///     references_table: TableId(0),
///     references_columns: vec![ColumnId { table: TableId(0), index: 0 }],
///     on_delete: ReferentialAction::Restrict,
///     on_update: ReferentialAction::Restrict,
/// };
/// assert_eq!(fk.columns.len(), 1);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ForeignKeyConstraint {
    /// Constraint name. Unique within the schema.
    pub name: String,

    /// Columns on the owning (referencing) table, in key order.
    pub columns: Vec<ColumnId>,

    /// The referenced table.
    pub references_table: TableId,

    /// Columns on the referenced table, matched positionally with
    /// [`columns`](Self::columns).
    pub references_columns: Vec<ColumnId>,

    /// Action taken when a referenced row is deleted.
    #[cfg_attr(feature = "serde", serde(default))]
    pub on_delete: ReferentialAction,

    /// Action taken when a referenced key is updated.
    #[cfg_attr(feature = "serde", serde(default))]
    pub on_update: ReferentialAction,
}

/// The referential action of a foreign key constraint (`ON DELETE` /
/// `ON UPDATE`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum ReferentialAction {
    /// Reject the operation while referencing rows exist (`RESTRICT`).
    #[default]
    Restrict,
    /// Propagate the operation to referencing rows (`CASCADE`).
    Cascade,
    /// Set the referencing columns to `NULL` (`SET NULL`).
    SetNull,
    /// Set the referencing columns to their default value (`SET DEFAULT`).
    SetDefault,
    /// Like `RESTRICT`, but the check may be deferred (`NO ACTION`).
    NoAction,
}

impl ReferentialAction {
    /// Returns the SQL keyword(s) for this action.
    pub fn as_sql(self) -> &'static str {
        match self {
            Self::Restrict => "RESTRICT",
            Self::Cascade => "CASCADE",
            Self::SetNull => "SET NULL",
            Self::SetDefault => "SET DEFAULT",
            Self::NoAction => "NO ACTION",
        }
    }
}

impl fmt::Display for ReferentialAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_sql())
    }
}

/// The order in which a set of tables can be created so that every table is
/// created after the tables its foreign keys reference.
///
/// Computed by [`TableOrder::new`]. When foreign keys form a cycle, no such
/// order exists; the constraints that would point at a table not yet created
/// are listed in [`deferred`](Self::deferred) and must be added with
/// `ALTER TABLE ... ADD CONSTRAINT` after every table exists.
#[derive(Debug)]
pub struct TableOrder<'a> {
    /// Tables, referenced tables first.
    pub tables: Vec<&'a Table>,

    /// Foreign keys that cannot be declared inline in `CREATE TABLE`.
    pub deferred: Vec<(&'a Table, &'a ForeignKeyConstraint)>,
}

impl<'a> TableOrder<'a> {
    /// Orders `tables` for creation.
    ///
    /// Only dependencies among `tables` are considered: a foreign key that
    /// references a table outside the set (an existing table, in a
    /// migration) does not constrain the order. Self-references never
    /// constrain the order either, since a table may reference itself in its
    /// own `CREATE TABLE`.
    ///
    /// The result is deterministic: among tables whose dependencies are
    /// satisfied, the one that comes first in `tables` is picked first. A
    /// cycle is broken at its earliest table.
    ///
    /// Reverse [`tables`](Self::tables) to get a safe drop order.
    pub fn new(tables: impl IntoIterator<Item = &'a Table>) -> Self {
        let pending: Vec<&'a Table> = tables.into_iter().collect();
        let in_set = |id: TableId| pending.iter().any(|t| t.id == id);

        let mut placed: Vec<&'a Table> = Vec::with_capacity(pending.len());
        let mut deferred = vec![];
        let mut done = vec![false; pending.len()];

        let is_placed = |placed: &[&Table], id: TableId| placed.iter().any(|t| t.id == id);

        while placed.len() < pending.len() {
            let ready = pending.iter().enumerate().find(|(i, table)| {
                !done[*i]
                    && table.foreign_keys.iter().all(|fk| {
                        fk.references_table == table.id
                            || !in_set(fk.references_table)
                            || is_placed(&placed, fk.references_table)
                    })
            });

            let i = match ready {
                Some((i, _)) => i,
                None => {
                    // A cycle: break it at the earliest remaining table and
                    // defer its constraints on tables not yet created.
                    let i = done.iter().position(|d| !d).unwrap();
                    let table = pending[i];
                    for fk in &table.foreign_keys {
                        if fk.references_table != table.id
                            && in_set(fk.references_table)
                            && !is_placed(&placed, fk.references_table)
                        {
                            deferred.push((table, fk));
                        }
                    }
                    i
                }
            };

            done[i] = true;
            placed.push(pending[i]);
        }

        Self {
            tables: placed,
            deferred,
        }
    }

    /// Returns `true` if `fk` on `table` must be added after creation.
    pub fn is_deferred(&self, table: &Table, fk: &ForeignKeyConstraint) -> bool {
        self.deferred
            .iter()
            .any(|(t, d)| t.id == table.id && d.name == fk.name)
    }
}
