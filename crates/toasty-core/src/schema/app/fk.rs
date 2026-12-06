use super::FieldId;
use crate::schema::db::ReferentialAction;

/// A foreign key linking one model's fields to another model's primary key.
///
/// A `ForeignKey` is composed of one or more [`ForeignKeyField`] pairs, each
/// mapping a source field (on the owning model) to a target field (on the
/// referenced model). For single-column primary keys the `fields` vec has one
/// entry; composite keys have multiple.
///
/// # Examples
///
/// ```
/// use toasty_core::schema::app::{ForeignKey, ForeignKeyField, FieldId, ModelId};
///
/// let fk = ForeignKey {
///     fields: vec![ForeignKeyField {
///         source: ModelId(0).field(1),
///         target: ModelId(1).field(0),
///     }],
///     constraint: Some(Default::default()),
///     defaults: vec![],
/// };
/// assert_eq!(fk.fields.len(), 1);
/// ```
#[derive(Debug, Clone)]
pub struct ForeignKey {
    /// The field pairs that make up this foreign key.
    pub fields: Vec<ForeignKeyField>,

    /// The database `FOREIGN KEY` constraint requested for this relation.
    ///
    /// `None` when the constraint is disabled with
    /// `#[belongs_to(foreign_key(disabled))]`. The constraint is only
    /// created when the driver supports foreign keys (see
    /// [`Capability::foreign_keys`](crate::driver::Capability::foreign_keys));
    /// otherwise this setting is ignored.
    pub constraint: Option<ForeignKeyActions>,

    /// The values the key fields take when `on_delete = set_default`
    /// applies, one per entry of [`fields`](Self::fields), taken from each
    /// key field's `#[default(...)]`. Empty for every other action.
    ///
    /// Toasty does not emit column `DEFAULT` clauses, so the database cannot
    /// perform `SET DEFAULT` itself; the engine always assigns these values.
    pub defaults: Vec<crate::stmt::Expr>,
}

/// The referential actions of a foreign key constraint.
///
/// Defaults to `RESTRICT` for both actions.
///
/// # Examples
///
/// ```
/// use toasty_core::schema::{app::ForeignKeyActions, db::ReferentialAction};
///
/// let actions = ForeignKeyActions::default();
/// assert_eq!(actions.on_delete, ReferentialAction::Restrict);
/// assert_eq!(actions.on_update, ReferentialAction::Restrict);
/// ```
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ForeignKeyActions {
    /// Action taken when the referenced row is deleted.
    pub on_delete: ReferentialAction,

    /// Action taken when the referenced key is updated.
    pub on_update: ReferentialAction,
}

/// One column-pair within a [`ForeignKey`].
///
/// Maps a single field on the source (owning) model to the corresponding
/// field on the target (referenced) model.
///
/// # Examples
///
/// ```
/// use toasty_core::schema::app::{ForeignKeyField, ModelId};
///
/// let fkf = ForeignKeyField {
///     source: ModelId(0).field(2),
///     target: ModelId(1).field(0),
/// };
/// ```
#[derive(Debug, Clone)]
pub struct ForeignKeyField {
    /// The field on the source model that stores the foreign key value.
    pub source: FieldId,

    /// The field on the target model that this foreign key references.
    pub target: FieldId,
}

impl ForeignKey {
    pub(crate) fn is_placeholder(&self) -> bool {
        self.fields.is_empty()
    }
}
