use super::{ColumnDef, Statement};

use toasty_core::{
    driver::Capability,
    schema::db::{ForeignKeyConstraint, Table, TableId},
    stmt,
};

/// A `CREATE TABLE` statement.
#[derive(Debug, Clone)]
pub struct CreateTable {
    /// Name of the table
    pub table: TableId,

    /// Column definitions
    pub columns: Vec<ColumnDef>,

    /// Primary key clause
    pub primary_key: Option<Box<stmt::Expr>>,

    /// `FOREIGN KEY` constraints declared inline after the primary key.
    pub foreign_keys: Vec<ForeignKeyConstraint>,
}

impl Statement {
    /// Creates a `CREATE TABLE` statement from a schema [`Table`].
    ///
    /// The table's foreign keys are declared inline when
    /// `capability.foreign_keys` is set, so every referenced table must
    /// already exist. Use [`Statement::create_table_without`] to leave out
    /// constraints that must be added after the referenced table is created.
    pub fn create_table(table: &Table, capability: &Capability) -> Self {
        Self::create_table_without(table, capability, |_| false)
    }

    /// Like [`Statement::create_table`], but leaves out every foreign key
    /// for which `skip` returns `true`.
    pub fn create_table_without(
        table: &Table,
        capability: &Capability,
        skip: impl Fn(&ForeignKeyConstraint) -> bool,
    ) -> Self {
        CreateTable {
            table: table.id,
            columns: table
                .columns
                .iter()
                .map(|column| ColumnDef::from_schema(column, &capability.storage_types, capability))
                .collect(),
            primary_key: Some(Box::new(stmt::Expr::record(
                table
                    .primary_key
                    .columns
                    .iter()
                    .map(|col| stmt::Expr::column(*col)),
            ))),
            foreign_keys: if capability.foreign_keys {
                table
                    .foreign_keys
                    .iter()
                    .filter(|fk| !skip(fk))
                    .cloned()
                    .collect()
            } else {
                vec![]
            },
        }
        .into()
    }
}

impl From<CreateTable> for Statement {
    fn from(value: CreateTable) -> Self {
        Self::CreateTable(value)
    }
}
