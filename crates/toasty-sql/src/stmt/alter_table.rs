use super::{Name, Statement};

use toasty_core::schema::db::{ForeignKeyConstraint, Table};

/// A statement to alter a SQL table.
#[derive(Debug, Clone)]
pub struct AlterTable {
    /// Current name of the table.
    pub name: Name,

    /// The alteration to apply.
    pub action: AlterTableAction,
}

/// The action to perform in an ALTER TABLE statement.
#[derive(Debug, Clone)]
pub enum AlterTableAction {
    /// Rename the table to a new name.
    RenameTo(Name),

    /// Add a `FOREIGN KEY` constraint (`ADD CONSTRAINT ... FOREIGN KEY`).
    ///
    /// Column and table references are resolved against the schema the
    /// statement is serialized with.
    AddForeignKey(ForeignKeyConstraint),

    /// Drop a `FOREIGN KEY` constraint by name.
    DropForeignKey(Name),
}

impl Statement {
    /// Renames a table.
    pub fn alter_table_rename_to(table: &Table, new_name: &str) -> Self {
        AlterTable {
            name: Name::from(&table.name[..]),
            action: AlterTableAction::RenameTo(Name::from(new_name)),
        }
        .into()
    }

    /// Adds a foreign key constraint to the table named `table`.
    pub fn alter_table_add_foreign_key(table: &str, foreign_key: &ForeignKeyConstraint) -> Self {
        AlterTable {
            name: Name::from(table),
            action: AlterTableAction::AddForeignKey(foreign_key.clone()),
        }
        .into()
    }

    /// Drops the foreign key constraint `foreign_key` from the table named
    /// `table`.
    pub fn alter_table_drop_foreign_key(table: &str, foreign_key: &ForeignKeyConstraint) -> Self {
        AlterTable {
            name: Name::from(table),
            action: AlterTableAction::DropForeignKey(Name::from(&foreign_key.name[..])),
        }
        .into()
    }
}

impl From<AlterTable> for Statement {
    fn from(value: AlterTable) -> Self {
        Self::AlterTable(value)
    }
}
