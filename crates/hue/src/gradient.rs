use crate::api::{EntertainmentSegment, OrderType, OrientationType, Position};
use crate::binning::SegmentBinning;

/// How the Hue app may orient the content of a gradient light
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GradientContentConfiguration {
    pub orientation: OrientationType,
    pub order: OrderType,

    /// Can the user change the orientation and order in the Hue app? A real Hue
    /// bridge reports this as false for the gradient lights it was checked with
    /// (see `GRADIENT_LCX003` for where Bifrost deliberately differs).
    pub configurable: bool,
}

impl GradientContentConfiguration {
    /// What is used for lights we have no better data for
    pub const DEFAULT: Self = Self {
        orientation: OrientationType::Horizontal,
        order: OrderType::Forward,
        configurable: true,
    };
}

#[derive(Debug, Clone)]
pub struct GradientProductData {
    pub pixel_count: u32,
    pub content_configuration: GradientContentConfiguration,
    pub points_capable: u32,
    pub entertainment_channel_positions: &'static [Position],
    pub entertainment_segments: &'static [EntertainmentSegment],
    pub segment_binning: SegmentBinning,
}

// These hardcoded channel positions are likely used by all light strips made for TVs
// Looks like |‾| (like the led strip attached to the back of a TV)
const POSITIONS_LCX001: &[Position] = &[
    Position {
        x: -0.4,
        y: 0.8,
        z: -0.4,
    },
    Position {
        x: -0.4,
        y: 0.8,
        z: 0.0,
    },
    Position {
        x: -0.4,
        y: 0.8,
        z: 0.4,
    },
    Position {
        x: 0.0,
        y: 0.8,
        z: 0.4,
    },
    Position {
        x: 0.4,
        y: 0.8,
        z: 0.4,
    },
    Position {
        x: 0.4,
        y: 0.8,
        z: 0.0,
    },
    Position {
        x: 0.4,
        y: 0.8,
        z: -0.4,
    },
];

// Obtained VIA Hue CLIP API
pub const GRADIENT_LCX001: GradientProductData = GradientProductData {
    pixel_count: 17,
    content_configuration: GradientContentConfiguration::DEFAULT,
    points_capable: 5,
    entertainment_channel_positions: POSITIONS_LCX001,
    entertainment_segments: &[
        EntertainmentSegment {
            start: 0,
            length: 2,
        },
        EntertainmentSegment {
            start: 2,
            length: 2,
        },
        EntertainmentSegment {
            start: 4,
            length: 3,
        },
        EntertainmentSegment {
            start: 7,
            length: 3,
        },
        EntertainmentSegment {
            start: 10,
            length: 3,
        },
        EntertainmentSegment {
            start: 13,
            length: 2,
        },
        EntertainmentSegment {
            start: 15,
            length: 2,
        },
    ],
    segment_binning: SegmentBinning::PerSegment,
};

// Obtained VIA Hue CLIP API, the LCX001 Position Data is reused as the two strips are identical at this time
pub const GRADIENT_LCX002: GradientProductData = GradientProductData {
    pixel_count: 20,
    content_configuration: GradientContentConfiguration::DEFAULT,
    points_capable: 5,
    entertainment_channel_positions: POSITIONS_LCX001,
    entertainment_segments: &[
        EntertainmentSegment {
            start: 0,
            length: 2,
        },
        EntertainmentSegment {
            start: 2,
            length: 2,
        },
        EntertainmentSegment {
            start: 4,
            length: 4,
        },
        EntertainmentSegment {
            start: 8,
            length: 4,
        },
        EntertainmentSegment {
            start: 12,
            length: 4,
        },
        EntertainmentSegment {
            start: 16,
            length: 2,
        },
        EntertainmentSegment {
            start: 18,
            length: 2,
        },
    ],
    segment_binning: SegmentBinning::PerSegment,
};

// Pixel count and segment layout were read from the Hue CLIP API of a real Hue bridge, with the
// strip on lamp software 1.104.2 and on 1.163.5 (they are the same on both).
// The LCX001 Position Data as it is assumed to be identical to the other two play gradient models.
//
// The orientation is deliberately left configurable, although a real Hue bridge reports it as not
// configurable, so that the user can change it in the light's settings. This does not control
// whether the strip can be moved in an entertainment area.
pub const GRADIENT_LCX003: GradientProductData = GradientProductData {
    pixel_count: 24,
    content_configuration: GradientContentConfiguration::DEFAULT,
    points_capable: 5,
    entertainment_channel_positions: POSITIONS_LCX001,
    entertainment_segments: &[
        EntertainmentSegment {
            start: 0,
            length: 2,
        },
        EntertainmentSegment {
            start: 2,
            length: 3,
        },
        EntertainmentSegment {
            start: 5,
            length: 5,
        },
        EntertainmentSegment {
            start: 10,
            length: 4,
        },
        EntertainmentSegment {
            start: 14,
            length: 5,
        },
        EntertainmentSegment {
            start: 19,
            length: 3,
        },
        EntertainmentSegment {
            start: 22,
            length: 2,
        },
    ],
    segment_binning: SegmentBinning::PerSegment,
};

// These values are just guessed based on chrivers' commit 35e66660c8fa1e39242583e0443745ad0a8d96c3
pub const GRADIENT_LCX005: GradientProductData = GradientProductData {
    pixel_count: 18,
    content_configuration: GradientContentConfiguration::DEFAULT,
    points_capable: 6,
    entertainment_channel_positions: POSITIONS_LCX005,
    entertainment_segments: &[
        EntertainmentSegment {
            start: 0,
            length: 1,
        },
        EntertainmentSegment {
            start: 1,
            length: 1,
        },
        EntertainmentSegment {
            start: 2,
            length: 1,
        },
        EntertainmentSegment {
            start: 3,
            length: 1,
        },
        EntertainmentSegment {
            start: 4,
            length: 1,
        },
        EntertainmentSegment {
            start: 5,
            length: 1,
        },
        EntertainmentSegment {
            start: 6,
            length: 1,
        },
    ],
    segment_binning: SegmentBinning::PerSegment,
};

// These hardcoded channel positions are likely used by all light strips made for monitors
// Looks like |‾| (like the led strip attached to the back of a TV)
const POSITIONS_LCX005: &[Position] = &[
    Position {
        x: -0.4,
        y: 0.8,
        z: -0.4,
    },
    Position {
        x: -0.4,
        y: 0.8,
        z: 0.4,
    },
    Position {
        x: -0.22,
        y: 0.8,
        z: 0.4,
    },
    Position {
        x: 0.0,
        y: 0.8,
        z: 0.4,
    },
    Position {
        x: 0.22,
        y: 0.8,
        z: 0.4,
    },
    Position {
        x: 0.4,
        y: 0.8,
        z: 0.4,
    },
    Position {
        x: 0.4,
        y: 0.8,
        z: -0.4,
    },
];

pub const GRADIENT_929004610402: &GradientProductData = &GradientProductData {
    pixel_count: 18,
    content_configuration: GradientContentConfiguration::DEFAULT,
    points_capable: 9,
    entertainment_channel_positions: POSITIONS_929004610402,
    entertainment_segments: &[
        EntertainmentSegment {
            start: 0,
            length: 6,
        },
        EntertainmentSegment {
            start: 6,
            length: 6,
        },
        EntertainmentSegment {
            start: 12,
            length: 6,
        },
    ],
    segment_binning: SegmentBinning::PerSegment,
    // other hardware info:
    // 929004610402 is the 3m-long Hue Flux strip light, which has 18 cuttable parts that seem to be the smallest addressable physical unit.
    // Each cuttable part contains 6 groups of SMD LEDs.
    // Although it has 18 possible segments, it's not possible to specify more than 9 colors in the zigbee message.
};

// A real Hue bridge lists three channels for a lone Signe, at (-0.4, 0.8, -0.4), (-0.4, 0.8, 0.0)
// and (-0.4, 0.8, 0.4), and groups the segments 0-1, 2-4 and 5-6 into them. Each segment has the
// position of the channel of its group here. This is used when the placement of the lamp is not
// known, or when segment binning is turned off.
const POSITIONS_SIGNE: &[Position] = &[
    Position {
        x: -0.4,
        y: 0.8,
        z: -0.4,
    },
    Position {
        x: -0.4,
        y: 0.8,
        z: -0.4,
    },
    Position {
        x: -0.4,
        y: 0.8,
        z: 0.0,
    },
    Position {
        x: -0.4,
        y: 0.8,
        z: 0.0,
    },
    Position {
        x: -0.4,
        y: 0.8,
        z: 0.0,
    },
    Position {
        x: -0.4,
        y: 0.8,
        z: 0.4,
    },
    Position {
        x: -0.4,
        y: 0.8,
        z: 0.4,
    },
];

// Hue Signe gradient floor lamp (915005987201, 915005987601).
// Pixel count, points capable and segments were read from the Hue CLIP API of a real Hue bridge,
// from a 915005987601 on lamp software 1.163.5. The same values are assumed for 915005987201,
// which was not measured.
// The lamp has 10 pixels, which the bridge groups into 7 entertainment segments.
// The channel positions are those of a real Hue bridge (see POSITIONS_SIGNE).
// A Hue bridge does not let the user change how a Signe is oriented.
pub const GRADIENT_SIGNE: GradientProductData = GradientProductData {
    pixel_count: 10,
    content_configuration: GradientContentConfiguration {
        orientation: OrientationType::Vertical,
        order: OrderType::Forward,
        configurable: false,
    },
    points_capable: 5,
    entertainment_channel_positions: POSITIONS_SIGNE,
    entertainment_segments: &[
        EntertainmentSegment {
            start: 0,
            length: 1,
        },
        EntertainmentSegment {
            start: 1,
            length: 1,
        },
        EntertainmentSegment {
            start: 2,
            length: 2,
        },
        EntertainmentSegment {
            start: 4,
            length: 2,
        },
        EntertainmentSegment {
            start: 6,
            length: 2,
        },
        EntertainmentSegment {
            start: 8,
            length: 1,
        },
        EntertainmentSegment {
            start: 9,
            length: 1,
        },
    ],
    segment_binning: SegmentBinning::RoomThirds,
};

// hardcoded channel positions likely used by all other multi-segment light strips
// Corresponds to a straight line
const POSITIONS_929004610402: &[Position] = &[
    Position {
        x: -0.4,
        y: 0.8,
        z: -0.4,
    },
    Position {
        x: 0.0,
        y: 0.8,
        z: -0.4,
    },
    Position {
        x: 0.4,
        y: 0.8,
        z: -0.4,
    },
];
