use toasty_core::schema::{
    db::{
        Column, ColumnId, ForeignKeyConstraint, IndexId, PrimaryKey, ReferentialAction, Schema,
        Table, TableId, TableOrder, Type,
    },
    diff,
};
use toasty_core::stmt;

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
                ty: stmt::Type::I64,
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

/// `users(id)` and `todos(id, user_id)`, optionally with
/// `todos.user_id -> users.id`.
fn users_todos(with_fk: Option<ReferentialAction>) -> Schema {
    let users = make_table(0, "users", &["id"]);
    let mut todos = make_table(1, "todos", &["id", "user_id"]);
    if let Some(on_delete) = with_fk {
        todos.foreign_keys.push(ForeignKeyConstraint {
            on_delete,
            ..fk("fk_todos_user_id", (1, 1), (0, 0))
        });
    }
    Schema {
        tables: vec![users, todos],
    }
}

fn table_diff<'a>(d: &'a diff::Schema<'a>, name: &str) -> &'a [diff::ForeignKey<'a>] {
    d.tables()
        .iter()
        .find_map(|item| match item {
            diff::Table::Alter {
                next, foreign_keys, ..
            } if next.name == name => Some(&foreign_keys[..]),
            _ => None,
        })
        .unwrap_or(&[])
}

#[test]
fn no_diff_same_foreign_keys() {
    let previous = users_todos(Some(ReferentialAction::Cascade));
    let next = users_todos(Some(ReferentialAction::Cascade));
    let hints = diff::RenameHints::new();

    assert!(diff::Schema::from(&previous, &next, &hints).is_empty());
}

#[test]
fn add_foreign_key() {
    let previous = users_todos(None);
    let next = users_todos(Some(ReferentialAction::Restrict));
    let hints = diff::RenameHints::new();
    let d = diff::Schema::from(&previous, &next, &hints);

    let fks = table_diff(&d, "todos");
    assert_eq!(fks.len(), 1);
    assert!(matches!(fks[0], diff::ForeignKey::Create(fk) if fk.name == "fk_todos_user_id"));
}

#[test]
fn drop_foreign_key() {
    let previous = users_todos(Some(ReferentialAction::Restrict));
    let next = users_todos(None);
    let hints = diff::RenameHints::new();
    let d = diff::Schema::from(&previous, &next, &hints);

    let fks = table_diff(&d, "todos");
    assert_eq!(fks.len(), 1);
    assert!(matches!(fks[0], diff::ForeignKey::Drop(fk) if fk.name == "fk_todos_user_id"));
}

#[test]
fn alter_foreign_key_action() {
    let previous = users_todos(Some(ReferentialAction::Restrict));
    let next = users_todos(Some(ReferentialAction::Cascade));
    let hints = diff::RenameHints::new();
    let d = diff::Schema::from(&previous, &next, &hints);

    let fks = table_diff(&d, "todos");
    assert_eq!(fks.len(), 1);
    match &fks[0] {
        diff::ForeignKey::Alter { previous, next } => {
            assert_eq!(previous.on_delete, ReferentialAction::Restrict);
            assert_eq!(next.on_delete, ReferentialAction::Cascade);
        }
        _ => panic!("expected an alter"),
    }
}

#[test]
fn alter_foreign_key_referenced_table() {
    let previous = users_todos(Some(ReferentialAction::Restrict));
    let mut next = users_todos(Some(ReferentialAction::Restrict));
    next.tables.push(make_table(2, "accounts", &["id"]));
    next.tables[1].foreign_keys[0].references_table = TableId(2);
    next.tables[1].foreign_keys[0].references_columns = vec![col(2, 0)];
    let hints = diff::RenameHints::new();
    let d = diff::Schema::from(&previous, &next, &hints);

    let fks = table_diff(&d, "todos");
    assert_eq!(fks.len(), 1);
    assert!(matches!(fks[0], diff::ForeignKey::Alter { .. }));
}

#[test]
fn renamed_referenced_table_is_not_a_change() {
    let previous = users_todos(Some(ReferentialAction::Restrict));
    let mut next = users_todos(Some(ReferentialAction::Restrict));
    next.tables[0].name = "people".to_string();
    let mut hints = diff::RenameHints::new();
    hints.add_table_hint(TableId(0), TableId(0));
    let d = diff::Schema::from(&previous, &next, &hints);

    assert!(table_diff(&d, "todos").is_empty());
}

#[test]
fn table_order_puts_referenced_tables_first() {
    let mut todos = make_table(0, "todos", &["id", "user_id"]);
    todos
        .foreign_keys
        .push(fk("fk_todos_user_id", (0, 1), (1, 0)));
    let users = make_table(1, "users", &["id"]);

    let order = TableOrder::new([&todos, &users]);
    let names: Vec<_> = order.tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["users", "todos"]);
    assert!(order.deferred.is_empty());
}

#[test]
fn table_order_ignores_self_and_outside_references() {
    let mut nodes = make_table(0, "nodes", &["id", "parent_id", "owner_id"]);
    nodes
        .foreign_keys
        .push(fk("fk_nodes_parent_id", (0, 1), (0, 0)));
    // `owners` (table 9) is not part of the set, e.g. it already exists.
    nodes
        .foreign_keys
        .push(fk("fk_nodes_owner_id", (0, 2), (9, 0)));

    let order = TableOrder::new([&nodes]);
    assert_eq!(order.tables.len(), 1);
    assert!(order.deferred.is_empty());
}

#[test]
fn table_order_breaks_cycles() {
    let mut a = make_table(0, "a", &["id", "b_id"]);
    a.foreign_keys.push(fk("fk_a_b_id", (0, 1), (1, 0)));
    let mut b = make_table(1, "b", &["id", "a_id"]);
    b.foreign_keys.push(fk("fk_b_a_id", (1, 1), (0, 0)));

    let order = TableOrder::new([&a, &b]);
    let names: Vec<_> = order.tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["a", "b"]);
    assert_eq!(order.deferred.len(), 1);
    assert_eq!(order.deferred[0].1.name, "fk_a_b_id");
    assert!(order.is_deferred(&a, &a.foreign_keys[0]));
    assert!(!order.is_deferred(&b, &b.foreign_keys[0]));
}
