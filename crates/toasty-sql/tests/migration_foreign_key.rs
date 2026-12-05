use toasty_core::{
    driver::Capability,
    schema::{
        db::{
            Column, ColumnId, ForeignKeyConstraint, IndexId, PrimaryKey, ReferentialAction, Schema,
            Table, TableId, Type,
        },
        diff,
    },
    stmt as core_stmt,
};
use toasty_sql::{Serializer, Statement, migration::MigrationStatement};

fn col(table: usize, index: usize) -> ColumnId {
    ColumnId {
        table: TableId(table),
        index,
    }
}

fn make_table(id: usize, name: &str, columns: &[&str]) -> Table {
    Table {
        id: TableId(id),
        name: name.to_string(),
        comment: None,
        columns: columns
            .iter()
            .enumerate()
            .map(|(index, name)| Column {
                id: col(id, index),
                name: name.to_string(),
                comment: None,
                ty: core_stmt::Type::I64,
                storage_ty: Type::Integer(8),
                nullable: index != 0,
                primary_key: index == 0,
                auto_increment: false,
                versionable: false,
            })
            .collect(),
        primary_key: PrimaryKey {
            columns: vec![col(id, 0)],
            index: IndexId {
                table: TableId(id),
                index: 0,
            },
        },
        indices: vec![],
        foreign_keys: vec![],
    }
}

fn fk(name: &str, from: (usize, usize), to: (usize, usize)) -> ForeignKeyConstraint {
    ForeignKeyConstraint {
        name: name.to_string(),
        columns: vec![col(from.0, from.1)],
        references_table: TableId(to.0),
        references_columns: vec![col(to.0, to.1)],
        on_delete: ReferentialAction::Restrict,
        on_update: ReferentialAction::Restrict,
    }
}

/// `todos` (table 0) references `users` (table 1), so a naive in-order
/// CREATE would fail.
fn todos_users(on_delete: Option<ReferentialAction>) -> Schema {
    let mut todos = make_table(0, "todos", &["id", "user_id"]);
    if let Some(on_delete) = on_delete {
        todos.foreign_keys.push(ForeignKeyConstraint {
            on_delete,
            ..fk("fk_todos_user_id", (0, 1), (1, 0))
        });
    }
    let users = make_table(1, "users", &["id"]);
    Schema {
        tables: vec![todos, users],
    }
}

fn migrate(from: &Schema, to: &Schema, capability: &Capability) -> Vec<String> {
    let hints = diff::RenameHints::new();
    let diff = diff::Schema::from(from, to, &hints);
    let stmts = MigrationStatement::from_diff(&diff, capability);
    stmts
        .iter()
        .map(|ms| {
            let serializer = match capability.sql.unwrap() {
                toasty_core::driver::Dialect::Postgresql => Serializer::postgresql(ms.schema()),
                toasty_core::driver::Dialect::Sqlite => Serializer::sqlite(ms.schema()),
                _ => Serializer::mysql(ms.schema()),
            };
            serializer.serialize(ms.statement())
        })
        .collect()
}

#[test]
fn create_tables_in_dependency_order_postgresql() {
    let to = todos_users(Some(ReferentialAction::Cascade));
    let sql = migrate(&Schema::default(), &to, &Capability::POSTGRESQL);

    assert_eq!(
        sql,
        [
            "CREATE TABLE \"users\" (\n    \"id\" BIGINT NOT NULL,\n    PRIMARY KEY (\"id\")\n);",
            "CREATE TABLE \"todos\" (\n    \"id\" BIGINT NOT NULL,\n    \"user_id\" BIGINT,\n    \
             PRIMARY KEY (\"id\"),\n    CONSTRAINT \"fk_todos_user_id\" FOREIGN KEY (\"user_id\") \
             REFERENCES \"users\" (\"id\") ON DELETE CASCADE ON UPDATE RESTRICT\n);",
        ]
    );
}

#[test]
fn foreign_keys_ignored_without_capability() {
    let to = todos_users(Some(ReferentialAction::Cascade));
    let sql = migrate(&Schema::default(), &to, &Capability::SQLITE);

    assert_eq!(sql.len(), 2);
    assert!(sql.iter().all(|s| !s.contains("FOREIGN KEY")), "{sql:?}");

    // Changing a constraint produces no DDL either.
    let from = todos_users(Some(ReferentialAction::Restrict));
    assert!(migrate(&from, &to, &Capability::SQLITE).is_empty());
}

#[test]
fn add_foreign_key_postgresql() {
    let from = todos_users(None);
    let to = todos_users(Some(ReferentialAction::Restrict));
    let sql = migrate(&from, &to, &Capability::POSTGRESQL);

    assert_eq!(
        sql,
        [
            "ALTER TABLE \"todos\" ADD CONSTRAINT \"fk_todos_user_id\" FOREIGN KEY (\"user_id\") \
          REFERENCES \"users\" (\"id\") ON DELETE RESTRICT ON UPDATE RESTRICT;"
        ]
    );
}

#[test]
fn drop_foreign_key_postgresql() {
    let from = todos_users(Some(ReferentialAction::Restrict));
    let to = todos_users(None);
    let sql = migrate(&from, &to, &Capability::POSTGRESQL);

    assert_eq!(
        sql,
        ["ALTER TABLE \"todos\" DROP CONSTRAINT \"fk_todos_user_id\";"]
    );
}

#[test]
fn alter_foreign_key_drops_then_adds() {
    let from = todos_users(Some(ReferentialAction::Restrict));
    let to = todos_users(Some(ReferentialAction::SetNull));
    let sql = migrate(&from, &to, &Capability::POSTGRESQL);

    assert_eq!(
        sql,
        [
            "ALTER TABLE \"todos\" DROP CONSTRAINT \"fk_todos_user_id\";",
            "ALTER TABLE \"todos\" ADD CONSTRAINT \"fk_todos_user_id\" FOREIGN KEY (\"user_id\") \
             REFERENCES \"users\" (\"id\") ON DELETE SET NULL ON UPDATE RESTRICT;",
        ]
    );
}

#[test]
fn foreign_key_to_new_table_is_added_after_create() {
    // `todos` exists; `users` is new and `todos` gains a constraint on it.
    let from = Schema {
        tables: vec![make_table(0, "todos", &["id", "user_id"])],
    };
    let to = todos_users(Some(ReferentialAction::Restrict));
    let sql = migrate(&from, &to, &Capability::POSTGRESQL);

    assert_eq!(sql.len(), 2, "{sql:?}");
    assert!(sql[0].starts_with("CREATE TABLE \"users\""), "{sql:?}");
    assert!(
        sql[1].starts_with("ALTER TABLE \"todos\" ADD CONSTRAINT"),
        "{sql:?}"
    );
}

#[test]
fn drop_tables_referencing_first() {
    // `users` comes first, so dropping in declaration order would fail.
    let users = make_table(0, "users", &["id"]);
    let mut todos = make_table(1, "todos", &["id", "user_id"]);
    todos
        .foreign_keys
        .push(fk("fk_todos_user_id", (1, 1), (0, 0)));
    let from = Schema {
        tables: vec![users, todos],
    };
    let sql = migrate(&from, &Schema::default(), &Capability::POSTGRESQL);

    assert_eq!(sql, ["DROP TABLE \"todos\";", "DROP TABLE \"users\";"]);
}

#[test]
fn cyclic_foreign_keys_are_added_after_create() {
    let mut a = make_table(0, "a", &["id", "b_id"]);
    a.foreign_keys.push(fk("fk_a_b_id", (0, 1), (1, 0)));
    let mut b = make_table(1, "b", &["id", "a_id"]);
    b.foreign_keys.push(fk("fk_b_a_id", (1, 1), (0, 0)));
    let to = Schema { tables: vec![a, b] };

    let sql = migrate(&Schema::default(), &to, &Capability::POSTGRESQL);

    assert_eq!(sql.len(), 3, "{sql:?}");
    assert!(sql[0].starts_with("CREATE TABLE \"a\""), "{sql:?}");
    assert!(!sql[0].contains("FOREIGN KEY"), "{sql:?}");
    assert!(sql[1].contains("CONSTRAINT \"fk_b_a_id\""), "{sql:?}");
    assert_eq!(
        sql[2],
        "ALTER TABLE \"a\" ADD CONSTRAINT \"fk_a_b_id\" FOREIGN KEY (\"b_id\") \
         REFERENCES \"b\" (\"id\") ON DELETE RESTRICT ON UPDATE RESTRICT;"
    );

    // Dropping both drops the cycle-closing constraint first.
    let sql = migrate(&to, &Schema::default(), &Capability::POSTGRESQL);
    assert_eq!(
        sql,
        [
            "ALTER TABLE \"a\" DROP CONSTRAINT \"fk_a_b_id\";",
            "DROP TABLE \"b\";",
            "DROP TABLE \"a\";",
        ]
    );
}

#[test]
fn drop_foreign_key_mysql_syntax() {
    let to = todos_users(None);
    let schema = todos_users(Some(ReferentialAction::Restrict));
    let fk = &schema.tables[0].foreign_keys[0];

    let stmt = Statement::alter_table_drop_foreign_key("todos", fk);
    assert_eq!(
        Serializer::mysql(&to).serialize(&stmt),
        "ALTER TABLE `todos` DROP FOREIGN KEY `fk_todos_user_id`;"
    );
}

#[test]
fn referential_actions_serialize() {
    let schema = todos_users(Some(ReferentialAction::Restrict));
    for (action, sql) in [
        (ReferentialAction::Restrict, "RESTRICT"),
        (ReferentialAction::Cascade, "CASCADE"),
        (ReferentialAction::SetNull, "SET NULL"),
        (ReferentialAction::SetDefault, "SET DEFAULT"),
        (ReferentialAction::NoAction, "NO ACTION"),
    ] {
        let fk = ForeignKeyConstraint {
            on_update: action,
            ..schema.tables[0].foreign_keys[0].clone()
        };
        let stmt = Statement::alter_table_add_foreign_key("todos", &fk);
        let out = Serializer::postgresql(&schema).serialize(&stmt);
        assert!(out.ends_with(&format!(" ON UPDATE {sql};")), "{out}");
    }
}
