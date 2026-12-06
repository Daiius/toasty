use toasty_core::stmt;

use crate::engine::mir;

/// Fails with a foreign key violation when `input` returned any row;
/// otherwise passes `input`'s (empty) output through.
///
/// Planned after the query for rows that still reference rows about to be
/// deleted, when the engine carries out `on_delete = restrict` /
/// `no_action` itself (the database has no foreign key constraint for the
/// relation). The delete depends on this node, so it never runs once the
/// check fails.
#[derive(Debug)]
pub(crate) struct AssertNoRows {
    /// The query for the referencing rows.
    pub(crate) input: mir::NodeId,

    /// The error message.
    pub(crate) message: String,

    /// The output type (same as the input's).
    pub(crate) ty: stmt::Type,
}

impl From<AssertNoRows> for mir::Node {
    fn from(value: AssertNoRows) -> Self {
        mir::Operation::AssertNoRows(value).into()
    }
}
