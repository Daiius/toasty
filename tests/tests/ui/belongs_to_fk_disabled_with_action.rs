// `disabled` turns the constraint off, so actions make no sense with it.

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

    #[belongs_to(key = user_id, references = id, foreign_key(disabled, on_delete = cascade))]
    user: toasty::Deferred<User>,
}

fn main() {}
