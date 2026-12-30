use serde::{Deserialize, Serialize};

/// Axis-aligned rectangle in page-image pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    /// Left edge, in pixels.
    pub x: f32,
    /// Top edge, in pixels.
    pub y: f32,
    /// Extent rightward from `x`, in pixels.
    pub width: f32,
    /// Extent downward from `y`, in pixels.
    pub height: f32,
}

impl Rect {
    /// Smallest rectangle covering both `self` and `other`.
    pub fn union(&self, other: &Rect) -> Rect {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let right = (self.x + self.width).max(other.x + other.width);
        let bottom = (self.y + self.height).max(other.y + other.height);
        Rect {
            x,
            y,
            width: right - x,
            height: bottom - y,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn union_covers_both_rectangles() {
        let a = Rect {
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 10.0,
        };
        let b = Rect {
            x: 50.0,
            y: 15.0,
            width: 20.0,
            height: 10.0,
        };

        let union = a.union(&b);

        assert_eq!(
            union,
            Rect {
                x: 10.0,
                y: 15.0,
                width: 60.0,
                height: 15.0,
            }
        );
    }

    #[test]
    fn union_with_a_contained_rectangle_is_the_outer_one() {
        let outer = Rect {
            x: 10.0,
            y: 20.0,
            width: 50.0,
            height: 40.0,
        };
        let inner = Rect {
            x: 20.0,
            y: 30.0,
            width: 5.0,
            height: 5.0,
        };

        assert_eq!(outer.union(&inner), outer);
        assert_eq!(inner.union(&outer), outer);
    }
}
