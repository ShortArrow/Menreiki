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

    /// Returns a rectangle measured on an image of size `from` at the same
    /// location on the same image resized to `to`.
    pub fn scaled(&self, from: (u32, u32), to: (u32, u32)) -> Rect {
        let across = to.0 as f32 / from.0 as f32;
        let down = to.1 as f32 / from.1 as f32;
        Rect {
            x: self.x * across,
            y: self.y * down,
            width: self.width * across,
            height: self.height * down,
        }
    }

    /// Returns the smallest upright rectangle around this one after it is
    /// turned clockwise by `degrees` about `centre`.
    pub fn turned(&self, degrees: f32, centre: (f32, f32)) -> Rect {
        if degrees == 0.0 {
            return *self;
        }
        let (sin, cos) = degrees.to_radians().sin_cos();
        let width = self.width * cos.abs() + self.height * sin.abs();
        let height = self.width * sin.abs() + self.height * cos.abs();
        self.moved_round(degrees, centre, width, height)
    }

    /// Returns the rectangle that [`Rect::turned`] with the same arguments
    /// turned into this one. Close to 45 degrees the size before the turn
    /// cannot be recovered, and the result is a larger rectangle that still
    /// covers it.
    pub fn unturned(&self, degrees: f32, centre: (f32, f32)) -> Rect {
        if degrees == 0.0 {
            return *self;
        }
        let (sin, cos) = degrees.to_radians().sin_cos();
        let (sin, cos) = (sin.abs(), cos.abs());
        let shrink = cos * cos - sin * sin;
        if shrink.abs() < 0.1 {
            return self.turned(-degrees, centre);
        }
        let width = ((self.width * cos - self.height * sin) / shrink).max(0.0);
        let height = ((self.height * cos - self.width * sin) / shrink).max(0.0);
        self.moved_round(-degrees, centre, width, height)
    }

    fn moved_round(&self, degrees: f32, centre: (f32, f32), width: f32, height: f32) -> Rect {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let dx = self.x + self.width / 2.0 - centre.0;
        let dy = self.y + self.height / 2.0 - centre.1;
        Rect {
            x: centre.0 + dx * cos - dy * sin - width / 2.0,
            y: centre.1 + dx * sin + dy * cos - height / 2.0,
            width,
            height,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
        Rect { x, y, width, height }
    }

    #[test]
    fn a_clockwise_turn_moves_the_right_side_down_and_the_left_side_up() {
        let centre = (1000.0, 1000.0);

        let right = rect(1900.0, 990.0, 20.0, 20.0).turned(10.0, centre);
        let left = rect(80.0, 990.0, 20.0, 20.0).turned(10.0, centre);

        assert!(right.y > 1100.0, "{right:?}");
        assert!(left.y < 900.0, "{left:?}");
    }

    #[test]
    fn a_quarter_turn_swaps_the_sides_about_the_centre() {
        let turned = rect(60.0, 40.0, 30.0, 10.0).turned(90.0, (50.0, 50.0));

        let expected = rect(50.0, 60.0, 10.0, 30.0);
        for (got, want) in [
            (turned.x, expected.x),
            (turned.y, expected.y),
            (turned.width, expected.width),
            (turned.height, expected.height),
        ] {
            assert!((got - want).abs() < 0.001, "{turned:?}");
        }
    }

    #[test]
    fn the_box_holds_every_corner_of_the_turned_word() {
        let word = rect(140.0, 45.0, 20.0, 10.0);

        let turned = word.turned(5.0, (50.0, 50.0));

        for (x, y) in [(140.0, 45.0), (160.0, 45.0), (140.0, 55.0), (160.0, 55.0)] {
            let corner = rect(x, y, 0.0, 0.0).turned(5.0, (50.0, 50.0));
            assert!(corner.x >= turned.x - 0.01 && corner.x <= turned.x + turned.width + 0.01);
            assert!(corner.y >= turned.y - 0.01 && corner.y <= turned.y + turned.height + 0.01);
        }
    }

    #[test]
    fn no_turn_leaves_the_box_untouched() {
        let level = rect(12.3, 45.6, 7.8, 9.1);

        assert_eq!(level.turned(0.0, (50.0, 50.0)), level);
    }

    #[test]
    fn unturning_gives_back_the_box_before_the_turn() {
        for degrees in [-60.0, -30.0, -3.2, 0.0, 10.0, 90.0] {
            let level = rect(270.0, 190.0, 60.0, 20.0);
            let centre = (1000.0, 1500.0);

            let back = level.turned(degrees, centre).unturned(degrees, centre);

            for (got, want) in [
                (back.x, level.x),
                (back.y, level.y),
                (back.width, level.width),
                (back.height, level.height),
            ] {
                assert!((got - want).abs() < 0.01, "{degrees} degrees: {back:?}");
            }
        }
    }

    #[test]
    fn unturning_near_half_a_right_angle_still_covers_the_word() {
        let level = rect(270.0, 190.0, 60.0, 20.0);

        let back = level.turned(45.0, (0.0, 0.0)).unturned(45.0, (0.0, 0.0));

        assert!(back.x <= level.x && back.y <= level.y, "{back:?}");
        assert!(back.width >= level.width && back.height >= level.height, "{back:?}");
    }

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
