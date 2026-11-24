//! Validated pseudoconsole dimensions.

use crate::PtyError;

/// Pseudoconsole size in character cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PtySize {
    cols: u16,
    rows: u16,
}

impl PtySize {
    /// Builds a size; both dimensions must be in `1..=i16::MAX`.
    ///
    /// # Errors
    /// [`PtyError::InvalidSize`] when a dimension is out of range.
    pub fn new(cols: u16, rows: u16) -> Result<PtySize, PtyError> {
        let max = i16::MAX.cast_unsigned();
        if (1..=max).contains(&cols) && (1..=max).contains(&rows) {
            Ok(PtySize { cols, rows })
        } else {
            Err(PtyError::InvalidSize)
        }
    }

    /// Number of columns.
    #[must_use]
    pub fn cols(self) -> u16 {
        self.cols
    }

    /// Number of rows.
    #[must_use]
    pub fn rows(self) -> u16 {
        self.rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_are_one_to_i16_max() {
        let max = i16::MAX.cast_unsigned();
        let s = PtySize::new(1, max).unwrap();
        assert_eq!((s.cols(), s.rows()), (1, max));
        assert!(matches!(PtySize::new(80, 0), Err(PtyError::InvalidSize)));
        assert!(matches!(
            PtySize::new(max + 1, 24),
            Err(PtyError::InvalidSize)
        ));
        assert!(matches!(
            PtySize::new(80, u16::MAX),
            Err(PtyError::InvalidSize)
        ));
    }
}
