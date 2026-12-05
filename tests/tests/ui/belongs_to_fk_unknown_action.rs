// Only the five SQL referential actions are accepted.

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

    #[belongs_to(key = user_id, references = id, foreign_key(on_delete = delete))]
    user: toasty::Deferred<User>,
}

fn main() {}
