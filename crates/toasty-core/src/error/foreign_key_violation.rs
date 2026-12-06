use super::Error;

/// Error when a write would break a foreign key relationship.
///
/// Raised for a `RESTRICT` / `NO ACTION` violation, whichever side enforces
/// it: the database (PostgreSQL SQLSTATE `23503`) or the engine, which checks
/// for referencing rows itself on databases without foreign key constraints.
/// Also raised when the database rejects a row that references a missing
/// parent.
#[derive(Debug)]
pub(super) struct ForeignKeyViolation {
    message: Box<str>,
}

impl std::error::Error for ForeignKeyViolation {}

impl core::fmt::Display for ForeignKeyViolation {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "foreign key violation: {}", self.message)
    }
}

impl Error {
    /// Creates a foreign key violation error.
    ///
    /// Returned when deleting a row that other rows still reference through a
    /// `belongs_to` whose `on_delete` is `restrict` or `no_action`, and when
    /// the database rejects a reference to a missing row.
    ///
    /// # Examples
    ///
    /// ```
    /// use toasty_core::Error;
    ///
    /// let err = Error::foreign_key_violation("users still referenced by todos");
    /// assert!(err.is_foreign_key_violation());
    /// assert_eq!(
    ///     err.to_string(),
    ///     "foreign key violation: users still referenced by todos"
    /// );
    /// ```
    pub fn foreign_key_violation(message: impl Into<String>) -> Error {
        Error::from(super::ErrorKind::ForeignKeyViolation(ForeignKeyViolation {
            message: message.into().into(),
        }))
    }

    /// Returns `true` if this error is a foreign key violation.
    pub fn is_foreign_key_violation(&self) -> bool {
        matches!(self.kind(), super::ErrorKind::ForeignKeyViolation(_))
    }
}
