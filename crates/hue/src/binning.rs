//! How a real Hue bridge turns the segments of a light into entertainment channels
//!
//! The Hue app gives a start and an end point for a multi-segment light. For
//! some lights, the bridge spreads the segments between these points, snaps each
//! segment to one of a few fixed positions, and then makes one channel of all
//! segments that ended up at the same position.

use crate::api::Position;

/// The rule used to make entertainment channels of the segments of a light
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentBinning {
    /// Every segment is a channel, at a fixed position that does not depend on
    /// where the light is placed
    PerSegment,

    /// Every segment is snapped to a third of the room on each axis (see
    /// [`room_thirds`]), and segments at the same position share a channel
    RoomThirds,
}

/// The edge of the middle third of the room, which spans from -1 to 1 on each axis
///
/// It is slightly less than a third, as a real Hue bridge counts a segment at
/// exactly a third as outside of it, and rounding can put it just below.
const THIRD: f64 = 1.0 / 3.0 - 1e-6;

/// The top row has an extra column between the center and the side. These cutoffs
/// are estimates: the midpoints of the ranges they were measured to be in
/// (0.128 to 0.182, and 0.354 to 0.421).
const TOP_CENTER_CUTOFF: f64 = 0.155;
const TOP_SIDE_CUTOFF: f64 = 0.388;

/// Snap to `-outer`, 0 or `outer`, depending on which side of `cutoff` the value is
fn snap(value: f64, cutoff: f64, outer: f64) -> f64 {
    if value.abs() > cutoff {
        outer.copysign(value)
    } else {
        0.0
    }
}

/// Snap a segment to the position that a real Hue bridge gives it
///
/// This matches all placements of a Hue Signe gradient floor lamp (915005987601)
/// that were measured on a real Hue bridge, in areas of the "music" type. The
/// cutoffs of a third are assumed where they fit the measurements.
#[must_use]
pub fn room_thirds(segment: &Position) -> Position {
    // The height makes no difference in the back of the room
    if segment.y < -THIRD {
        return Position::new(snap(segment.x, THIRD, 0.8), -0.8, 0.0);
    }

    let x = if segment.z > THIRD && segment.x.abs() <= TOP_SIDE_CUTOFF {
        snap(segment.x, TOP_CENTER_CUTOFF, 0.22)
    } else {
        snap(segment.x, THIRD, 0.4)
    };

    Position::new(x, 0.8, snap(segment.z, THIRD, 0.4))
}

#[cfg(test)]
mod tests {
    use super::room_thirds;
    use crate::api::Position;

    const BOTTOM: f64 = -0.6;
    const MIDDLE: f64 = 0.0;
    const TOP: f64 = 0.6;

    #[track_caller]
    fn assert_snaps((x, y, z): (f64, f64, f64), want: (f64, f64, f64)) {
        assert_eq!(
            room_thirds(&Position::new(x, y, z)),
            Position::new(want.0, want.1, want.2),
            "({x}, {y}, {z})"
        );
    }

    // The placements in these tests were measured on a real Hue bridge

    #[test]
    fn bottom_and_middle_snap_to_three_columns() {
        for (z, row) in [(BOTTOM, -0.4), (MIDDLE, 0.0)] {
            for x in [-1.0, -0.733, -0.432] {
                assert_snaps((x, 1.0, z), (-0.4, 0.8, row));
            }
            for x in [-0.302, -0.092, 0.035, 0.128, 0.182] {
                assert_snaps((x, 1.0, z), (0.0, 0.8, row));
            }
            for x in [0.351, 0.354, 0.421, 0.58, 1.0] {
                assert_snaps((x, 1.0, z), (0.4, 0.8, row));
            }
        }
    }

    #[test]
    fn top_snaps_to_five_columns() {
        for (x, column) in [
            (-1.0, -0.4),
            (-0.432, -0.4),
            (-0.302, -0.22),
            (-0.094, 0.0),
            (0.128, 0.0),
            (0.182, 0.22),
            (0.354, 0.22),
            (0.421, 0.4),
            (1.0, 0.4),
        ] {
            assert_snaps((x, 1.0, TOP), (column, 0.8, 0.4));
        }
    }

    #[test]
    fn only_the_back_third_of_the_room_is_the_back() {
        for y in [1.0, 0.573, 0.074, -0.049, -0.32] {
            assert_snaps((-1.0, y, BOTTOM), (-0.4, 0.8, -0.4));
        }
        for y in [-0.349, -0.46, -1.0] {
            assert_snaps((-1.0, y, BOTTOM), (-0.8, -0.8, 0.0));
        }
    }

    #[test]
    fn height_is_ignored_in_the_back() {
        for z in [BOTTOM, MIDDLE, TOP] {
            for (x, column) in [(-0.491, -0.8), (-0.163, 0.0), (0.032, 0.0), (0.742, 0.8)] {
                assert_snaps((x, -1.0, z), (column, -0.8, 0.0));
            }
        }
    }

    /// Placements of a Flux Ultra (929004276702) on a real Hue bridge, where
    /// segment 4 is at exactly a third of the room
    #[test]
    fn a_segment_at_exactly_a_third_is_in_the_outer_third() {
        for (start, end, want) in [
            (
                Position::new(-1.0, 1.0, -1.0),
                Position::new(1.0, 1.0, 0.2),
                Position::new(0.4, 0.8, 0.0),
            ),
            (
                Position::new(0.0, 1.0, -0.9),
                Position::new(0.6, -1.0, 0.6),
                Position::new(0.8, -0.8, 0.0),
            ),
        ] {
            let snapped: Vec<_> = Position::spread(&start, &end, 7)
                .iter()
                .map(room_thirds)
                .collect();

            // the bridge groups the segments as 0-2, 3 and 4-6
            assert_eq!(snapped[4], want);
            assert_eq!(snapped[0..3], vec![snapped[0].clone(); 3]);
            assert_eq!(snapped[4..7], vec![want; 3]);
            assert_ne!(snapped[3], snapped[0]);
            assert_ne!(snapped[3], snapped[4]);
        }
    }
}
