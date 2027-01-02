use serde::{Deserialize, Serialize};

/// Orientation of a saved page image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PageOrientation {
    Portrait,
    Landscape,
}

impl PageOrientation {
    /// Returns `None` when either size is zero, `Landscape` when the width is greater than the height, and `Portrait` otherwise.
    pub fn of(width: u32, height: u32) -> Option<Self> {
        match (width, height) {
            (0, _) | (_, 0) => None,
            _ if width > height => Some(Self::Landscape),
            _ => Some(Self::Portrait),
        }
    }
}
