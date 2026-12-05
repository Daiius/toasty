// `on_action` sets both actions; it cannot be mixed with `on_delete`.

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

    #[belongs_to(key = user_id, references = id, foreign_key(on_action = cascade, on_delete = restrict))]
    user: toasty::Deferred<User>,
}

fn main() {}
