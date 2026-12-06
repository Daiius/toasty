# Relationships

Models rarely exist in isolation. A blog has users, posts, and comments. An
e-commerce site has customers, orders, and products. Relationships define how
these models connect to each other.

In Toasty, you declare relationships on your model structs using attributes like
`#[belongs_to]`, `#[has_many]`, and `#[has_one]`. Toasty uses these declarations
to generate methods for traversing between models, creating related records, and
maintaining data consistency when records are deleted or updated.

## How relationships work at the database level

Relationships are implemented through **foreign keys** — a column in one table
that stores the primary key of a row in another table. For example, a `posts`
table has a `user_id` column that references the `users` table:

```text
users                    posts
┌────┬───────┐          ┌────┬──────────┬─────────┐
│ id │ name  │          │ id │ title    │ user_id │
├────┼───────┤          ├────┼──────────┼─────────┤
│  1 │ Alice │◄─────────│  1 │ Hello    │       1 │
│  2 │ Bob   │◄────┐    │  2 │ World    │       1 │
└────┴───────┘     └────│  3 │ Goodbye  │       2 │
                        └────┴──────────┴─────────┘
```

The `posts` table holds the foreign key (`user_id`). Each post points to exactly
one user. A user can have many posts.

This foreign-key pattern underlies each direct relationship type in Toasty. A
many-to-many relationship uses two direct relationships joined through a third
model.

## Many-to-many uses a join model

A many-to-many relationship lets each record on either side connect to multiple
records on the other side. Users can join multiple groups, and groups can contain
multiple users. A `memberships` table represents each user-group connection as a
row with foreign keys to both endpoint tables:

```text
users              memberships                 groups
┌────┬───────┐     ┌─────────┬──────────┐      ┌────┬───────────┐
│ id │ name  │     │ user_id │ group_id │      │ id │ name      │
├────┼───────┤     ├─────────┼──────────┤      ├────┼───────────┤
│  1 │ Alice │◄────│       1 │       10 │─────►│ 10 │ Rust      │
│  2 │ Bob   │◄────│       2 │       10 │─────►│ 20 │ Databases │
└────┴───────┘     │       1 │       20 │─────►└────┴───────────┘
                   └─────────┴──────────┘
```

In Toasty, the join table is a normal model such as `Membership`. Each endpoint
has a direct `#[has_many]` relation to the join model and a derived
`#[has_many(via = ...)]` relation to the opposite endpoint. Code creates,
updates, and deletes join-model records to change the connections; the derived
relation provides read-only traversal. The [Many-to-Many](./many-to-many.md)
chapter shows the model definition, traversal, filtering, preloading, and link
mutation.

## Relationship types

Toasty supports three direct relationship types. They differ in how many records
each side holds and which model contains the foreign key. Many-to-many is a
modeling pattern composed from these types rather than a fourth relation
attribute.

| Type | Foreign key on | Parent has | Child has | Example |
|---|---|---|---|---|
| [BelongsTo](./belongs-to.md) | This model | — | One parent | A post belongs to a user |
| [HasMany](./has-many.md) | Other model | Many children | — | A user has many posts |
| [HasOne](./has-one.md) | Other model | One child | — | A user has one profile |

### Which model gets which attribute?

The model whose table **contains the foreign key column** declares
`#[belongs_to]`. The model on the other side declares `#[has_many]` or
`#[has_one]`.

```rust
# use toasty::Model;
#[derive(Debug, toasty::Model)]
struct User {
    #[key]
    #[auto]
    id: u64,

    name: String,

    // User's table has no FK — declares has_many
    #[has_many]
    posts: toasty::Deferred<Vec<Post>>,
}

#[derive(Debug, toasty::Model)]
struct Post {
    #[key]
    #[auto]
    id: u64,

    // Post's table has the FK — declares belongs_to
    #[index]
    user_id: u64,

    #[belongs_to(key = user_id, references = id)]
    user: toasty::Deferred<User>,

    title: String,
}
```

### Relationship pairs

Most relationships are bidirectional — declared on both models. The `User` above
has `#[has_many] posts` and the `Post` has `#[belongs_to] user`. Toasty matches
these two sides into a **pair** automatically by looking at the model types —
field names do not factor into the matching. If there is ambiguity (for example,
a model with two `BelongsTo` relations pointing to the same parent type), use
`pair` to link them explicitly:

```rust,ignore
// On User: the child's relation field is named "owner", not "user"
#[has_many(pair = owner)]
posts: toasty::Deferred<Vec<Post>>,
```

You can define one-sided relationships with only `#[belongs_to]` on the child
and no corresponding `#[has_many]` or `#[has_one]` on the parent. This is useful
when you need to navigate from child to parent but not the reverse. The opposite
is not allowed — a `#[has_many]` or `#[has_one]` field always requires a
matching `#[belongs_to]` on the target model, because Toasty needs the foreign
key definition to know how the models connect.

### Lazy and eager relation fields

The relation field type controls when Toasty loads the related records.

Use `Deferred<_>` for a lazy relation. A normal query leaves the field unloaded.
Load it by calling the generated relation accessor, or preload it with
`.include(...)`:

```rust,ignore
#[has_many]
posts: toasty::Deferred<Vec<Post>>,

let posts = user.posts().exec(&mut db).await?;
```

Use the relation value directly for an eager relation. Toasty loads the relation
with every query that returns the model, as if the query had an implicit
`.include(...)`:

```rust,ignore
#[has_many]
posts: Vec<Post>,

let user = User::filter_by_id(user_id).get(&mut db).await?;
let post_count = user.posts.len();
```

The accepted eager field types are:

| Attribute | Lazy field type | Eager field type |
|---|---|---|
| `#[has_many]` | `Deferred<Vec<T>>` | `Vec<T>` |
| `#[has_one]` | `Deferred<T>` or `Deferred<Option<T>>` | `T` or `Option<T>` |
| `#[belongs_to]` | `Deferred<T>` or `Deferred<Option<T>>` | `T` or `Option<T>` |

Eager relations can load other eager relations. Toasty rejects schemas with an
eager-load cycle, such as `User.posts: Vec<Post>` and `Post.user: User`. Wrap at
least one relation in `Deferred<_>` to break the cycle.

## Required vs optional relationships

The nullability of the foreign key field controls whether the relationship is
required or optional.

### Required: non-nullable foreign key

```rust,ignore
#[index]
user_id: u64,

#[belongs_to(key = user_id, references = id)]
user: toasty::Deferred<User>,
```

Every post must have a user. The `user_id` column is `NOT NULL` in the database.

### Optional: nullable foreign key

```rust,ignore
#[index]
user_id: Option<u64>,

#[belongs_to(key = user_id, references = id)]
user: toasty::Deferred<Option<User>>,
```

A post can exist without a user. The `user_id` column allows `NULL`.

This distinction matters when a relationship is broken by unlinking a child
(see below). What happens when a parent is *deleted* is declared separately,
on the `belongs_to`.

## Deleting a parent: `on_delete`

Each `#[belongs_to]` declares what deleting the referenced record does to the
records that reference it, with `foreign_key(on_delete = ..)`:

| `on_delete` | Effect on the referencing records |
|---|---|
| `restrict` (default) | The delete fails while any record references the parent |
| `no_action` | Same as `restrict` (the database may defer the check to the end of the statement) |
| `cascade` | They are deleted too |
| `set_null` | Their foreign key is set to `NULL` (requires `Option<_>` key fields) |
| `set_default` | Their foreign key is set to the key field's `#[default(..)]` |

When nothing is declared, the action is `restrict`: Toasty never deletes or
detaches records behind your back. Declaring a `has_many` or `has_one` on the
parent does not change this; delete the children yourself first, or declare
the action you want.

```rust
# use toasty::Model;
# #[derive(Debug, toasty::Model)]
# struct User {
#     #[key]
#     #[auto]
#     id: u64,
#     name: String,
#     #[has_many]
#     posts: toasty::Deferred<Vec<Post>>,
#     #[has_many]
#     comments: toasty::Deferred<Vec<Comment>>,
# }
#[derive(Debug, toasty::Model)]
struct Post {
    #[key]
    #[auto]
    id: u64,

    #[index]
    user_id: u64,

    // Deleting the user deletes their posts.
    #[belongs_to(key = user_id, references = id, foreign_key(on_delete = cascade))]
    user: toasty::Deferred<User>,

    title: String,
}

#[derive(Debug, toasty::Model)]
struct Comment {
    #[key]
    #[auto]
    id: u64,

    #[index]
    user_id: Option<u64>,

    // Deleting the user keeps their comments, without an author.
    #[belongs_to(key = user_id, references = id, foreign_key(on_delete = set_null))]
    user: toasty::Deferred<Option<User>>,
}
# async fn __example(mut db: toasty::Db) -> toasty::Result<()> {
let user = toasty::create!(User {
    name: "Alice",
    posts: [{ title: "Hello" }],
})
.exec(&mut db)
.await?;

let posts = user.posts().exec(&mut db).await?;
user.delete().exec(&mut db).await?;

assert!(Post::get_by_id(&mut db, &posts[0].id).await.is_err());
# Ok(())
# }
```

A `restrict` or `no_action` violation returns an error for which
`Error::is_foreign_key_violation()` is `true`, and nothing is deleted. The
error kind is the same whether the database or Toasty detected it.

Each level of a chain follows its own declaration: if posts cascade from users
and comments `restrict` deletes of posts, deleting a user with a commented post
fails.

### Who carries out the action

Toasty does not emulate on one database what another does natively. The
action is carried out by whoever can do it:

- **The database**, when it has the `FOREIGN KEY` constraint (PostgreSQL, see
  [below](#database-foreign-key-constraints)). Toasty sends only the parent's
  `DELETE`; the cascade, `SET NULL` or `RESTRICT` check, including any further
  levels the database reaches, is the database's.
- **Toasty's engine**, on databases without foreign key constraints (SQLite,
  MySQL, Turso, DynamoDB) and for relations that get no constraint. Before
  deleting the parent, it deletes or updates the referencing records, or
  checks that none exist, following each level's declaration. The statements
  run in one transaction.

The result is the same either way. To keep it so, the engine also takes over
on PostgreSQL in the few cases the database would differ:

- `set_default`: Toasty's `#[default(..)]` is a Rust expression, not a column
  `DEFAULT`, so the engine assigns it.
- `set_null` on a model with a [`#[version]`](./concurrency-control.md)
  field: the engine's update advances the version; the database's would not.
- A `cascade` that deletes a record whose owner requires it through a
  `has_one` (see [HasOne](./has-one.md)): the engine deletes that owner too,
  which no foreign key does.

On databases without foreign keys, the engine cannot follow a cascade that
leads back to itself (for example `on_delete = cascade` on a self-referential
`parent`), since the depth is unknown when the delete is planned; such a
delete is rejected with an unsupported-feature error. The check performed by
the engine for `restrict` is a read before the delete, so a concurrent insert
of a referencing record between the two is not detected unless the
transaction isolation prevents it.

### `foreign_key(disabled)`

`foreign_key(disabled)` turns off both the database constraint and the
engine's action: deleting the parent leaves the referencing records as they
are, possibly pointing at a missing record. Your application manages them.
(A database cascade cannot reach past a disabled relation, so the engine
could not act on it consistently either.)

## Data consistency on unlink

Unlinking a child from its parent, without deleting the parent, depends on
the foreign key's nullability, not on `on_delete`:

| Action | FK is required (`u64`) | FK is optional (`Option<u64>`) |
|---|---|---|
| Unset relation (e.g., `update().profile(None)`, `.remove()`) | Child is **deleted** | Child stays, FK set to `NULL` |

A required foreign key means the child cannot exist without a parent, so an
unlinked child is deleted. An optional foreign key lets the child stand on its
own, so Toasty sets the FK to `NULL` and leaves the child in place.

Deleting a child leaves its parent alone, with one exception: when the
parent's `has_one` of the child is required (`HasOne<Profile>`, not
`Option`), the parent cannot exist without it and is deleted too.

## Database foreign key constraints

On PostgreSQL, every `#[belongs_to]` also creates a `FOREIGN KEY` constraint in
the database, in `push_schema` and in generated migrations, with the declared
`on_delete` / `on_update` actions. By default the constraint is
`ON DELETE RESTRICT ON UPDATE RESTRICT`. The constraint is named
`fk_<table>_<key columns>`, for example `fk_posts_user_id`.

```rust,ignore
// ON DELETE CASCADE ON UPDATE RESTRICT
#[belongs_to(key = user_id, references = id, foreign_key(on_delete = cascade))]
user: toasty::Deferred<User>,

// Both actions at once: ON DELETE CASCADE ON UPDATE CASCADE
#[belongs_to(key = user_id, references = id, foreign_key(on_action = cascade))]
user: toasty::Deferred<User>,

// No database constraint, and no action by Toasty
#[belongs_to(key = user_id, references = id, foreign_key(disabled))]
user: toasty::Deferred<User>,
```

`set_null` requires a nullable key field (`Option<_>`), and `set_default`
requires `#[default(...)]` on the key field; both are checked at compile time.
`on_action` cannot be combined with `on_delete` or `on_update`. `on_update`
only affects the database constraint; Toasty does not change primary keys on
its own.

A constraint is only created when the referenced fields are the target's
primary key or are covered by a unique index (`#[unique(...)]`), since the
database requires that. Otherwise the relation keeps working without a
constraint, and the engine carries out `on_delete`.

SQLite, MySQL, Turso, and DynamoDB create no constraints yet; on those drivers
the engine carries out every declared `on_delete`.

## Choosing the right relationship type

| You want to express… | Use | FK goes on |
|---|---|---|
| A post has one author | `Post` → `Deferred<User>` or `User` + `User` → `Deferred<Vec<Post>>` or `Vec<Post>` | `posts.user_id` |
| A user has one profile | `User` → `Deferred<Profile>` or `Profile` + `Profile` → `Deferred<User>` or `User` | `profiles.user_id` |
| A comment belongs to a post | `Comment` → `Deferred<Post>` or `Post` + `Post` → `Deferred<Vec<Comment>>` or `Vec<Comment>` | `comments.post_id` |
| Users join many groups and groups contain many users | Join model with two `BelongsTo` relations plus `has_many(via = ...)` on the endpoints | `memberships.user_id` and `memberships.group_id` |

When deciding between `HasOne` and `HasMany`, ask: "Can the parent have more
than one?" If yes, use `HasMany`. If exactly one (or zero), use `HasOne`. The
foreign key placement is the same either way — it always goes on the child.

When deciding between `HasOne` and `BelongsTo` for a one-to-one relationship,
ask: "Which model is the dependent one — the one that doesn't make sense without
the other?" Put the FK on the dependent model with `BelongsTo`, and declare
`HasOne` on the independent model.

## Composite foreign keys

When a parent model has a composite primary key, the foreign key on the child
spans the same set of columns. Pass arrays to `key` and `references` to list
each column:

```rust
# use toasty::Model;
#[derive(Debug, toasty::Model)]
#[key(org_id, id)]
struct Team {
    org_id: u64,
    id: u64,

    #[has_many]
    members: toasty::Deferred<Vec<Member>>,
}

#[derive(Debug, toasty::Model)]
#[index(org_id, team_id)]
struct Member {
    #[key]
    #[auto]
    id: u64,

    org_id: u64,
    team_id: u64,

    #[belongs_to(key = [org_id, team_id], references = [org_id, id])]
    team: toasty::Deferred<Team>,
}
```

The first field in `key` pairs with the first field in `references`, the second
with the second, and so on, so the two arrays must have the same length. With
a single-column foreign key, the arrays can be omitted: `key = user_id,
references = id` is equivalent to `key = [user_id], references = [id]`.

The foreign key fields need a model-level composite index that covers them in
order — `#[index(org_id, team_id)]` on the struct, not a separate `#[index]`
on each field. Two single-column indexes don't compose into a covering index
for a composite foreign key. Without one, schema verification rejects the
model and suggests the exact attribute to add.

## What the following chapters cover

Each relationship type has its own chapter with full details on definition,
querying, creating, and updating:

- [**BelongsTo**](./belongs-to.md) — defining foreign keys, accessing the
  parent, setting the relation on create
- [**HasMany**](./has-many.md) — querying children, creating through the
  relation, inserting and removing, scoped queries
- [**Many-to-Many**](./many-to-many.md) — defining a join model, traversing in
  both directions, filtering by endpoints or join metadata, and changing links
- [**HasOne**](./has-one.md) — required vs optional, creating and updating the
  child, replace and unset behavior
- [**Preloading Associations**](./preloading-associations.md) — avoiding extra
  queries by loading relations upfront with `.include()`

> **Runnable example:** [`forum-relationships`] loads and traverses relations — `has_one`, preloading with `.include()`, `via` relations, and association filters.

[`forum-relationships`]: https://github.com/tokio-rs/toasty/tree/main/examples/forum-relationships
