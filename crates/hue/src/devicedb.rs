use std::collections::BTreeMap;
use std::sync::LazyLock;

use crate::api::{DeviceArchetype, DeviceProductData, LightEffect, LightTimedEffect};
use crate::gradient::{
    GRADIENT_929004610402, GRADIENT_LCX001, GRADIENT_LCX002, GRADIENT_LCX003, GRADIENT_LCX005,
    GRADIENT_SIGNE, GradientProductData,
};

// This file contains discovered product data from multiple sources,
// including data samples from the community, and various open source or public
// domain examples, including:
//
//  - https://github.com/niomwungeri-fabrice/hue-v2-api
//
// This file is a best-effort attempt to gather a database of product data, to
// provide more realistic API data, even when certain information is not
// available from the backend (zigbee2mqtt).

/// The effects that a Hue light offers, as a real Hue bridge lists them. A list
/// that is empty means that the light does not offer that kind of effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HueEffects {
    pub effects: &'static [LightEffect],
    pub timed_effects: &'static [LightTimedEffect],
}

impl HueEffects {
    /// All the effects that Bifrost knows, which most of the Hue lights offer
    pub const ALL: Self = Self {
        effects: &LightEffect::ALL,
        timed_effects: &LightTimedEffect::ALL,
    };

    pub const NONE: Self = Self {
        effects: &[],
        timed_effects: &[],
    };

    #[must_use]
    pub const fn has_effects(&self) -> bool {
        !self.effects.is_empty()
    }

    #[must_use]
    pub const fn has_timed_effects(&self) -> bool {
        !self.timed_effects.is_empty()
    }
}

/// The effects of the Hue color lamp LCT016, as listed by a real Hue bridge (with
/// the lamp on software 1.116.12): seven of the effects, and no timed effects.
/// The lamp ignores the others.
const LCT016_EFFECTS: HueEffects = HueEffects {
    effects: &[
        LightEffect::NoEffect,
        LightEffect::Candle,
        LightEffect::Fire,
        LightEffect::Prism,
        LightEffect::Sparkle,
        LightEffect::Opal,
        LightEffect::Glisten,
    ],
    timed_effects: &[],
};

#[derive(Debug, Clone)]
pub struct SimpleProductData<'a> {
    pub model_id: Option<&'a str>,
    pub manufacturer_name: &'a str,
    pub product_name: &'a str,
    pub product_archetype: DeviceArchetype,
    pub hardware_platform_type: Option<&'a str>,
    pub gradient: Option<GradientProductData>,
    /// The effects that a Hue light offers
    pub effects: HueEffects,
}

impl<'a> SimpleProductData<'a> {
    /// helper function to construct signify devices
    #[must_use]
    pub const fn signify(
        product_name: &'a str,
        product_archetype: DeviceArchetype,
        hardware_platform_type: &'a str,
    ) -> Self {
        Self {
            model_id: None,
            manufacturer_name: DeviceProductData::SIGNIFY_MANUFACTURER_NAME,
            product_name,
            product_archetype,
            hardware_platform_type: Some(hardware_platform_type),
            gradient: None,
            effects: HueEffects::ALL,
        }
    }

    #[must_use]
    pub fn with_effects(self, effects: HueEffects) -> Self {
        Self { effects, ..self }
    }

    #[must_use]
    pub fn with_gradient(self, gradient: GradientProductData) -> Self {
        Self {
            gradient: Some(gradient),
            ..self
        }
    }
}

static PRODUCT_DATA: LazyLock<BTreeMap<&str, SimpleProductData>> = LazyLock::new(make_product_data);

#[cfg_attr(coverage_nightly, coverage(off))]
fn make_product_data() -> BTreeMap<&'static str, SimpleProductData<'static>> {
    // use shorter alias for better formatting
    #[allow(clippy::enum_glob_use)]
    use DeviceArchetype::*;
    use SimpleProductData as SPD;

    maplit::btreemap! {
        "915005987201" => SPD::signify("Signe gradient floor", HueSigne, "100b-118").with_gradient(GRADIENT_SIGNE.clone()),
        "915005987601" => SPD::signify("Signe gradient floor", HueSigne, "100b-118").with_gradient(GRADIENT_SIGNE.clone()),
        "929003053301_01" => SPD::signify("Hue Ensis up", PendantLong, "100b-11f"),
        "929003053301_02" => SPD::signify("Hue Ensis down", PendantLong, "100b-11f"),
        "929003736601_01" => SPD::signify("Hue Datura bottom", CeilingRound, "100b-11f"),
        "929003736601_02" => SPD::signify("Hue Datura top", CeilingRound, "100b-11f"),
        "929004610402" => SPD::signify("Hue Flux strip light", HueLightstrip, "100b-118").with_gradient(GRADIENT_929004610402.clone()),
        "LCA001" => SPD::signify("Hue color lamp", SultanBulb, "100b-112"),
        "LCA003" => SPD::signify("Hue color lamp", SultanBulb, "100b-114"),
        "LCA005" => SPD::signify("Hue color lamp", SultanBulb, "100b-114"),
        "LCA007" => SPD::signify("Hue color lamp", SultanBulb, "100b-114"),
        "LCA009" => SPD::signify("Hue color lamp", SultanBulb, "100b-114"),
        "LCA014" => SPD::signify("Hue color lamp", SultanBulb, "100b-129"),
        "LCA015" => SPD::signify("Hue color lamp", SultanBulb, "100b-129"),
        "LCB001" => SPD::signify("Hue color downlight", FloodBulb, "100b-112"),
        "LCB002" => SPD::signify("Hue color downlight", RecessedCeiling, "100b-114"),
        "LCD006" => SPD::signify("Hue color downlight", RecessedCeiling, "100b-114"),
        "LCD007" => SPD::signify("Hue color downlight", RecessedCeiling, "100b-114"),
        "LCE001" => SPD::signify("Hue color candle", CandleBulb, "100b-114"),
        "LCE002" => SPD::signify("Hue color candle", CandleBulb, "100b-114"),
        "LCG002" => SPD::signify("Hue color spot", SpotBulb, "100b-114"),
        "LCT007" => SPD::signify("Hue color lamp", SultanBulb, "100b-104"),
        "LCT014" => SPD::signify("Hue color lamp", SultanBulb, "100b-10c"),
        "LCT015" => SPD::signify("Hue color lamp", SultanBulb, "100b-10c"),
        "LCT016" => SPD::signify("Hue color lamp", SultanBulb, "100b-10c").with_effects(LCT016_EFFECTS),
        "LCT024" => SPD::signify("Hue play", HuePlay, "100b-10e").with_effects(HueEffects::NONE),
        "LCX001" => SPD::signify("Hue play gradient lightstrip", HueLightstripTv, "100b-118").with_gradient(GRADIENT_LCX001.clone()),
        "LCX002" => SPD::signify("Hue play gradient lightstrip", HueLightstripTv, "100b-118").with_gradient(GRADIENT_LCX002.clone()),
        "LCX003" => SPD::signify("Hue play gradient lightstrip", HueLightstripTv, "100b-118").with_gradient(GRADIENT_LCX003.clone()),
        "LCX005" => SPD::signify("Hue play gradient lightstrip", HueLightstripPc, "100b-118").with_gradient(GRADIENT_LCX005.clone()),
        "LCX006" => SPD::signify("Hue play gradient lightstrip", HueLightstripPc, "100b-118").with_gradient(GRADIENT_LCX005.clone()),
        "LCX007" => SPD::signify("Hue play gradient lightstrip", HueLightstripPc, "100b-118").with_gradient(GRADIENT_LCX005.clone()),
        "LLC020" => SPD::signify("Hue go", HueGo, "100b-108"),
        "LOM001" => SPD::signify("Hue Smart plug", Plug, "100b-115"),
        "LST002" => SPD::signify("Hue lightstrip plus", HueLightstrip, "100b-10f"),
        "LTO001" => SPD::signify("Hue filament bulb", VintageBulb, "100b-114"),
        "LTW004" => SPD::signify("Hue ambiance lamp", SultanBulb, "100b-104"),
        "LTW015" => SPD::signify("Hue ambiance lamp", SultanBulb, "100b-10c"),
        "LTV004" => SPD::signify("Hue filament bulb", VintageBulb, "100b-114"),
        "LWA003" => SPD::signify("Hue white lamp", SultanBulb, "100b-114"),
        "LWA029" => SPD::signify("Hue white lamp", SultanBulb, "100b-114"),
        "LWB014" => SPD::signify("Hue white lamp", ClassicBulb, "100b-10c"),
        "RDM002" => SPD::signify("Hue tap dial switch", UnknownArchetype, "100b-121"),
        "RWL021" => SPD::signify("Hue dimmer switch", UnknownArchetype, "100b-109"),
        "RWL022" => SPD::signify("Hue dimmer switch", UnknownArchetype, "100b-119"),
        "SML001" => SPD::signify("Hue motion sensor", UnknownArchetype, "100b-10d"),
        "SML002" => SPD::signify("Hue outdoor motion sensor", UnknownArchetype, "100b-10d"),
        "SML003" => SPD::signify("Hue motion sensor", UnknownArchetype, "100b-11b"),

        "Z3-1BRL" => SPD {
            model_id: None,
            manufacturer_name: "Lutron",
            product_name: "Lutron Aurora",
            product_archetype: UnknownArchetype,
            hardware_platform_type: Some("1144-0"),
            gradient: None,
            effects: HueEffects::NONE,
        },
        "GreenPower_2" => SPD {
            model_id: Some("FOHSWITCH"),
            manufacturer_name: "PhilipsFoH",
            product_name: "Works with Hue Switch",
            product_archetype: UnknownArchetype,
            hardware_platform_type: None,
            gradient: None,
            effects: HueEffects::NONE,
        },
    }
}

#[must_use]
pub fn product_data(model_id: &str) -> Option<SimpleProductData<'static>> {
    PRODUCT_DATA.get(model_id).cloned()
}

#[must_use]
pub fn product_archetype(model_id: &str) -> Option<DeviceArchetype> {
    product_data(model_id).map(|pd| pd.product_archetype)
}

#[must_use]
pub fn hardware_platform_type(model_id: &str) -> Option<&'static str> {
    product_data(model_id).and_then(|pd| pd.hardware_platform_type)
}

/// The effects of a Hue light. Lights that are not in the database, and models
/// that it has no exception for, are assumed to offer all of them.
#[must_use]
pub fn hue_effects(model_id: &str) -> HueEffects {
    product_data(model_id).map_or(HueEffects::ALL, |pd| pd.effects)
}

#[must_use]
pub fn gradient_product_data(model_id: &str) -> GradientProductData {
    product_data(model_id)
        .and_then(|pd| pd.gradient)
        .unwrap_or_else(|| GRADIENT_929004610402.clone())
}

#[cfg(test)]
mod tests {
    use crate::api::{DeviceArchetype, OrientationType};
    use crate::devicedb::{
        HueEffects, gradient_product_data, hardware_platform_type, hue_effects, product_archetype,
        product_data,
    };

    #[test]
    fn lookup_spf() {
        assert!(product_data("LCX001").is_some());
    }

    #[test]
    fn lookup_archetype() {
        assert_eq!(
            product_archetype("LCX001").unwrap(),
            DeviceArchetype::HueLightstripTv
        );
    }

    #[test]
    fn unknown_models_have_no_platform_type() {
        assert_eq!(hardware_platform_type("does-not-exist"), None);
    }

    #[test]
    fn lookup_platform_type() {
        assert_eq!(hardware_platform_type("LCX001").unwrap(), "100b-118",);
    }

    fn segments(model_id: &str) -> Vec<(u32, u32)> {
        gradient_product_data(model_id)
            .entertainment_segments
            .iter()
            .map(|seg| (seg.start, seg.length))
            .collect()
    }

    // Channels are made from the segments, with a position each
    #[test]
    fn every_gradient_segment_has_a_channel_position() {
        for (model, data) in super::PRODUCT_DATA.iter() {
            let Some(gradient) = &data.gradient else {
                continue;
            };
            assert!(
                gradient.entertainment_channel_positions.len()
                    >= gradient.entertainment_segments.len(),
                "{model}"
            );
        }
    }

    #[test]
    fn segments_cover_all_pixels_without_overlap() {
        for model in ["LCX003", "915005987201", "915005987601"] {
            let mut next = 0;
            for (start, length) in segments(model) {
                assert_eq!(start, next, "{model}");
                next = start + length;
            }
            assert_eq!(next, gradient_product_data(model).pixel_count, "{model}");
        }
    }

    #[test]
    fn effects_default_to_all() {
        // lights that were not seen on a real Hue bridge, and unknown lights
        assert_eq!(hue_effects("LCX001"), HueEffects::ALL);
        assert_eq!(hue_effects("does-not-exist"), HueEffects::ALL);
    }

    // Deliberate: a real Hue bridge reports the LCX003 as not configurable (see
    // `GRADIENT_LCX003`), but Bifrost leaves the orientation of gradient lights
    // other than the Signe to the user
    #[test]
    fn other_gradient_lights_stay_configurable() {
        let config = gradient_product_data("LCX003").content_configuration;
        assert_eq!(config.orientation, OrientationType::Horizontal);
        assert!(config.configurable);
    }
}
