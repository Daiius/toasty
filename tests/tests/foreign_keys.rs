//! `#[belongs_to]` → database `FOREIGN KEY` constraints, checked at the
//! schema / migration level (no database needed).

use toasty::db::Capability;
use toasty_core::schema::db::{self, ReferentialAction};

#[derive(Debug, toasty::Model)]
struct User {
    #[key]
    #[auto]
    id: uuid::Uuid,

    name: String,
}

#[derive(Debug, toasty::Model)]
struct Todo {
    #[key]
    #[auto]
    id: uuid::Uuid,

    #[index]
    user_id: uuid::Uuid,

    // Default: RESTRICT / RESTRICT.
    #[belongs_to(key = user_id, references = id)]
    user: toasty::Deferred<User>,

    #[index]
    reviewer_id: Option<uuid::Uuid>,

    #[belongs_to(key = reviewer_id, references = id, foreign_key(on_delete = set_null))]
    reviewer: toasty::Deferred<Option<User>>,

    #[index]
    editor_id: Option<uuid::Uuid>,

    #[belongs_to(key = editor_id, references = id, foreign_key(on_action = cascade))]
    editor: toasty::Deferred<Option<User>>,

    #[index]
    archived_by_id: Option<uuid::Uuid>,

    #[belongs_to(key = archived_by_id, references = id, foreign_key(disabled))]
    archived_by: toasty::Deferred<Option<User>>,

    #[index]
    owner_id: Option<uuid::Uuid>,

    #[belongs_to(key = owner_id, references = id, foreign_key)]
    owner: toasty::Deferred<Option<User>>,
}

fn schema(capability: &Capability) -> toasty_core::Schema {
    let mut builder = toasty::Db::builder();
    builder.models(toasty::models!(User, Todo));
    let app_schema = builder.build_app_schema().unwrap();

    toasty_core::schema::Builder::new()
        .build(app_schema, capability)
        .unwrap()
}

fn table<'a>(schema: &'a toasty_core::Schema, name: &str) -> &'a db::Table {
    schema
        .db
        .tables
        .iter()
        .find(|table| table.name == name)
        .unwrap()
}

fn actions(schema: &toasty_core::Schema, name: &str) -> (ReferentialAction, ReferentialAction) {
    let fk = table(schema, "todos")
        .foreign_keys
        .iter()
        .find(|fk| fk.name == name)
        .unwrap_or_else(|| panic!("no foreign key `{name}`"));
    (fk.on_delete, fk.on_update)
}

#[test]
fn belongs_to_derives_foreign_keys_on_postgresql() {
    let schema = schema(&Capability::POSTGRESQL);
    let todos = table(&schema, "todos");
    let users = table(&schema, "users");

    let names: Vec<_> = todos
        .foreign_keys
        .iter()
        .map(|fk| fk.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "fk_todos_user_id",
            "fk_todos_reviewer_id",
            "fk_todos_editor_id",
            "fk_todos_owner_id",
        ]
    );
    assert!(users.foreign_keys.is_empty());

    let fk = &todos.foreign_keys[0];
    assert_eq!(fk.references_table, users.id);
    assert_eq!(fk.references_columns, users.primary_key.columns);
    assert_eq!(schema.db.column(fk.columns[0]).name, "user_id");

    use ReferentialAction::*;
    assert_eq!(actions(&schema, "fk_todos_user_id"), (Restrict, Restrict));
    assert_eq!(
        actions(&schema, "fk_todos_reviewer_id"),
        (SetNull, Restrict)
    );
    assert_eq!(actions(&schema, "fk_todos_editor_id"), (Cascade, Cascade));
    assert_eq!(actions(&schema, "fk_todos_owner_id"), (Restrict, Restrict));
}

#[test]
fn foreign_keys_are_ignored_without_capability() {
    for capability in [
        &Capability::SQLITE,
        &Capability::MYSQL,
        &Capability::DYNAMODB,
    ] {
        let schema = schema(capability);
        assert!(
            schema.db.tables.iter().all(|t| t.foreign_keys.is_empty()),
            "{}",
            capability.driver_name
        );
    }
}

#[test]
fn migration_creates_referenced_table_first() {
    let schema = schema(&Capability::POSTGRESQL);

    let generated = toasty::migration::generate(
        &Capability::POSTGRESQL,
        &db::Schema::default(),
        &schema.db,
        &Default::default(),
    )
    .unwrap();
    let db::Migration::Sql(sql) = &generated.migration;

    let users = sql.find("CREATE TABLE \"users\"").unwrap();
    let todos = sql.find("CREATE TABLE \"todos\"").unwrap();
    assert!(users < todos, "{sql}");
    assert!(
        sql.contains(
            "CONSTRAINT \"fk_todos_user_id\" FOREIGN KEY (\"user_id\") REFERENCES \"users\" \
             (\"id\") ON DELETE RESTRICT ON UPDATE RESTRICT"
        ),
        "{sql}"
    );
    assert!(!sql.contains("archived_by_id\") REFERENCES"), "{sql}");

    // The snapshot round-trips the constraints, so regenerating is a no-op.
    let snapshot: toasty::migration::Snapshot = generated.snapshot.to_string().parse().unwrap();
    assert_eq!(
        snapshot.schema.tables[1].foreign_keys.len() + snapshot.schema.tables[0].foreign_keys.len(),
        4
    );
    assert!(
        toasty::migration::generate(
            &Capability::POSTGRESQL,
            &snapshot.schema,
            &schema.db,
            &Default::default(),
        )
        .is_none()
    );
}

#[test]
fn snapshot_without_foreign_keys_still_loads() {
    let schema = schema(&Capability::POSTGRESQL);

    // A snapshot written before foreign keys existed has no `foreign_keys`
    // entries; strip them to simulate one.
    let mut old = schema.db.clone();
    for table in &mut old.tables {
        table.foreign_keys.clear();
    }
    let toml = toasty::migration::Snapshot::new(old).to_string();
    assert!(!toml.contains("foreign_keys"), "{toml}");

    let snapshot: toasty::migration::Snapshot = toml.parse().unwrap();
    assert!(
        snapshot
            .schema
            .tables
            .iter()
            .all(|t| t.foreign_keys.is_empty())
    );

    // Upgrading adds every constraint, and nothing else.
    let generated = toasty::migration::generate(
        &Capability::POSTGRESQL,
        &snapshot.schema,
        &schema.db,
        &Default::default(),
    )
    .unwrap();
    let db::Migration::Sql(sql) = &generated.migration;
    let statements: Vec<_> = sql.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(statements.len(), 4, "{sql}");
    assert!(
        statements
            .iter()
            .all(|s| s.starts_with("ALTER TABLE \"todos\" ADD CONSTRAINT")),
        "{sql}"
    );
}

// A composite key referencing a unique pair that is not the primary key:
// `items(owner_id, folder_id) -> folders(owner_id, id)`.

#[derive(Debug, toasty::Model)]
#[unique(owner_id, id)]
struct Folder {
    #[key]
    #[auto]
    id: uuid::Uuid,

    owner_id: uuid::Uuid,

    #[has_many]
    items: toasty::Deferred<Vec<Item>>,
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
        foreign_key(on_delete = cascade, on_update = cascade),
    )]
    folder: toasty::Deferred<Folder>,
}

fn folder_schema(capability: &Capability) -> toasty_core::Schema {
    let mut builder = toasty::Db::builder();
    builder.models(toasty::models!(Folder, Item));
    let app_schema = builder.build_app_schema().unwrap();

    toasty_core::schema::Builder::new()
        .build(app_schema, capability)
        .unwrap()
}

#[test]
fn composite_foreign_key_references_unique_columns() {
    let schema = folder_schema(&Capability::POSTGRESQL);
    let items = table(&schema, "items");
    let folders = table(&schema, "folders");

    assert_eq!(items.foreign_keys.len(), 1);
    let fk = &items.foreign_keys[0];
    assert_eq!(fk.name, "fk_items_owner_id_folder_id");
    assert_eq!(fk.references_table, folders.id);

    let names = |cols: &[db::ColumnId]| -> Vec<String> {
        cols.iter()
            .map(|c| schema.db.column(*c).name.clone())
            .collect()
    };
    // Key order follows `key = [..]`, paired positionally with `references`.
    assert_eq!(names(&fk.columns), ["owner_id", "folder_id"]);
    assert_eq!(names(&fk.references_columns), ["owner_id", "id"]);
    assert_eq!(
        (fk.on_delete, fk.on_update),
        (ReferentialAction::Cascade, ReferentialAction::Cascade)
    );

    let generated = toasty::migration::generate(
        &Capability::POSTGRESQL,
        &db::Schema::default(),
        &schema.db,
        &Default::default(),
    )
    .unwrap();
    let db::Migration::Sql(sql) = &generated.migration;
    assert!(
        sql.contains(
            "CONSTRAINT \"fk_items_owner_id_folder_id\" FOREIGN KEY (\"owner_id\", \"folder_id\") \
             REFERENCES \"folders\" (\"owner_id\", \"id\") ON DELETE CASCADE ON UPDATE CASCADE"
        ),
        "{sql}"
    );
    // The unique index the constraint relies on is created with `folders`,
    // before `items` references it.
    let unique = sql.find("CREATE UNIQUE INDEX").unwrap();
    let items_create = sql.find("CREATE TABLE \"items\"").unwrap();
    assert!(unique < items_create, "{sql}");
}

#[test]
fn foreign_key_skipped_when_references_are_not_unique() {
    #[derive(Debug, toasty::Model)]
    struct Team {
        #[key]
        #[auto]
        id: uuid::Uuid,

        code: String,
    }

    #[derive(Debug, toasty::Model)]
    struct Member {
        #[key]
        #[auto]
        id: uuid::Uuid,

        team_code: String,

        // `code` has no unique index, so the database would reject a
        // constraint on it; the relation keeps working without one.
        #[belongs_to(key = team_code, references = code)]
        team: toasty::Deferred<Team>,
    }

    let mut builder = toasty::Db::builder();
    builder.models(toasty::models!(Team, Member));
    let app_schema = builder.build_app_schema().unwrap();
    let schema = toasty_core::schema::Builder::new()
        .build(app_schema, &Capability::POSTGRESQL)
        .unwrap();

    assert!(table(&schema, "members").foreign_keys.is_empty());
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn composite_unique_reference_works_at_runtime() {
    let mut db = toasty::Db::builder()
        .models(toasty::models!(Folder, Item))
        .build(toasty_driver_sqlite::Sqlite::in_memory())
        .await
        .unwrap();
    db.push_schema().await.unwrap();

    let owner_id = uuid::Uuid::new_v4();
    let folder = toasty::create!(Folder { owner_id: owner_id })
        .exec(&mut db)
        .await
        .unwrap();
    let item = toasty::create!(Item {
        owner_id: owner_id,
        folder_id: folder.id,
    })
    .exec(&mut db)
    .await
    .unwrap();

    let loaded = item.folder().exec(&mut db).await.unwrap();
    assert_eq!(loaded.id, folder.id);

    let items = folder.items().exec(&mut db).await.unwrap();
    assert_eq!(items.len(), 1);
}
