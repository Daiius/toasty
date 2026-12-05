// `set_default` needs a `#[default]` on the key field.

#[derive(toasty::Model)]
struct User {
    #[key]
    #[auto]
    id: uuid::Uuid,
}

#[derive(toasty::Model)]
struct Post {
    #[key]
    #[auto]
    id: uuid::Uuid,

    user_id: uuid::Uuid,

    #[belongs_to(key = user_id, references = id, foreign_key(on_delete = set_default))]
    user: toasty::Deferred<User>,
}

fn main() {}
