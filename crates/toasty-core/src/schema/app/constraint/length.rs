use super::Constraint;

use crate::{Result, stmt};

/// A length constraint for string fields.
///
/// Enforces minimum and/or maximum character-count bounds on a string value.
/// Lengths are measured in Unicode scalar values (`char`s), not bytes, matching
/// how `VARCHAR(N)` is counted by PostgreSQL and MySQL. Either bound can be
/// `None` to leave that side unconstrained.
///
/// # Examples
///
/// ```
/// use toasty_core::schema::app::ConstraintLength;
///
/// let c = ConstraintLength { min: Some(1), max: Some(255) };
/// assert_eq!(c.min, Some(1));
/// assert_eq!(c.max, Some(255));
/// ```
#[derive(Debug, Clone)]
pub struct ConstraintLength {
    /// The minimum length of the field. `None` means no lower bound.
    pub min: Option<u64>,

    /// The maximum length of the field. `None` means no upper bound.
    pub max: Option<u64>,
}
impl ConstraintLength {
    pub(crate) fn check(&self, expr: &crate::stmt::Entry<'_>) -> Result<()> {
        let Some(stmt::Value::String(value)) = expr.as_value() else {
            return Ok(());
        };

        // Count Unicode scalar values, not bytes: PostgreSQL's and MySQL's
        // `VARCHAR(N)` limit the number of characters, so a multi-byte value
        // that fits the column must not be rejected here.
        let value_len = value.chars().count();
        let min = self.min.map(|m| m as usize);
        let max = self.max.map(|m| m as usize);

        // Check minimum length
        if let Some(min_val) = min
            && value_len < min_val
        {
            return Err(crate::Error::validation_length(value_len, min, max));
        }

        // Check maximum length
        if let Some(max_val) = max
            && value_len > max_val
        {
            return Err(crate::Error::validation_length(value_len, min, max));
        }

        Ok(())
    }
}

impl From<ConstraintLength> for Constraint {
    fn from(length: ConstraintLength) -> Self {
        Constraint::Length(length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(c: &ConstraintLength, s: &str) -> Result<()> {
        let value = stmt::Value::String(s.to_string());
        c.check(&stmt::Entry::Value(&value))
    }

    #[test]
    fn counts_characters_not_bytes() {
        let c = ConstraintLength {
            min: None,
            max: Some(5),
        };

        // 5 characters, 15 bytes in UTF-8.
        assert!(check(&c, "あいうえお").is_ok());
        // 5 characters including a 4-byte emoji.
        assert!(check(&c, "abcd\u{1F426}").is_ok());
        // 6 characters is over the limit regardless of encoding.
        assert!(check(&c, "あいうえおか").is_err());
        assert!(check(&c, "abcdef").is_err());
    }

    #[test]
    fn reports_character_count_in_error() {
        let c = ConstraintLength {
            min: Some(3),
            max: Some(5),
        };

        // 2 characters, 6 bytes: too short by character count.
        let err = check(&c, "あい").unwrap_err();
        assert_eq!(err.to_string(), "value length 2 is too short (minimum: 3)");

        // 6 characters, 18 bytes: the message reports characters.
        let err = check(&c, "あいうえおか").unwrap_err();
        assert_eq!(err.to_string(), "value length 6 is too long (maximum: 5)");
    }

    #[test]
    fn ignores_non_string_values() {
        let c = ConstraintLength {
            min: None,
            max: Some(1),
        };
        let value = stmt::Value::Bytes(vec![0; 16]);
        assert!(c.check(&stmt::Entry::Value(&value)).is_ok());
    }
}
