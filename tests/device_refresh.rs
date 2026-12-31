use std::collections::BTreeSet;

use hue::api::{
    Device, DeviceArchetype, DeviceProductData, Light, LightEffect, LightEffects, LightEffectsV2,
    LightMetadata, LightTimedEffects, Metadata, RType, Resource, ResourceLink,
};
use hue::devicedb::hue_effects;
use serde_json::json;
use z2m::api::IeeeAddress;

use crate::common::fixture::{
    self, FixtureDevice, FixtureGroup, Z2mDeviceFixture, Z2mFixture, Z2mGroupFixture,
};
use crate::common::{TestBridge, TestResult};

pub mod common;

/// A light that is in the device database (a Hue Flux lightstrip)
const STRIP: FixtureDevice = FixtureDevice {
    id: 1,
    friendly_name: "strip",
};

const ROOM: FixtureGroup = FixtureGroup {
    id: 1,
    friendly_name: "living_room",
};

fn strip() -> Z2mDeviceFixture {
    fixture::hue::flux_lightstrip(&STRIP)
}

fn strip_ieee() -> TestResult<IeeeAddress> {
    Ok(serde_json::from_str(&format!(
        "\"{}\"",
        STRIP.ieee_address()
    ))?)
}

/// The icons of the device and the light of the strip after it was saved by an
/// earlier run (with the given icons, and product data with the given icon), and
/// then imported again
async fn icons_after_refresh(
    saved_product_icon: DeviceArchetype,
    device_icon: DeviceArchetype,
    light_icon: DeviceArchetype,
) -> TestResult<(DeviceArchetype, DeviceArchetype)> {
    let ieee = strip_ieee()?;
    let device_link = RType::Device.deterministic(&ieee);
    let light_link = RType::Light.deterministic(&ieee);

    let mut bridge = TestBridge::start_with_seed(
        Z2mFixture::new()
            .with_device(strip())
            .with_group(Z2mGroupFixture::new(&ROOM).with_member(&strip()))
            .into_state(),
        |resources| {
            let device = Device {
                product_data: DeviceProductData {
                    model_id: "old".to_string(),
                    manufacturer_name: "old".to_string(),
                    product_name: "old".to_string(),
                    product_archetype: saved_product_icon,
                    certified: false,
                    software_version: "0.0.0".to_string(),
                    hardware_platform_type: None,
                },
                metadata: Metadata::new(device_icon, "my strip"),
                services: BTreeSet::from([light_link]),
                identify: None,
                usertest: None,
            };
            resources.add(&device_link, Resource::Device(device))?;
            let light = Light::new(device_link, LightMetadata::new(light_icon, "my strip"));
            resources.add(&light_link, Resource::Light(Box::new(light)))?;
            Ok(())
        },
    )
    .await?;
    // the room is added after the lights, so the lights have been imported
    bridge.wait_for_room(&ROOM).await?;

    // the product data is refreshed, and the names are the user's
    let devices = bridge
        .hue_client
        .get_resources::<Device>(RType::Device)
        .await?;
    let device = devices
        .iter()
        .find(|device| device.metadata.name == "my strip")
        .expect("the device is there, with its name");
    assert_ne!(device.product_data.model_id, "old");
    assert_eq!(
        device.product_data.product_archetype,
        DeviceArchetype::HueLightstrip
    );
    let light = strip_light(&bridge, &device_link).await?;
    assert_eq!(light.metadata.name, "my strip");

    Ok((device.metadata.archetype.clone(), light.metadata.archetype))
}

#[tokio::test]
async fn icons_that_followed_the_old_product_data_are_refreshed() -> TestResult<()> {
    let icons = icons_after_refresh(
        DeviceArchetype::UnknownArchetype,
        DeviceArchetype::UnknownArchetype,
        DeviceArchetype::UnknownArchetype,
    )
    .await?;
    assert_eq!(
        icons,
        (
            DeviceArchetype::HueLightstrip,
            DeviceArchetype::HueLightstrip
        )
    );

    Ok(())
}

#[tokio::test]
async fn an_icon_chosen_by_the_user_is_kept() -> TestResult<()> {
    // for both, and for the device or the light only: they are not split up
    for (device_icon, light_icon) in [
        (DeviceArchetype::SultanBulb, DeviceArchetype::SultanBulb),
        (
            DeviceArchetype::SultanBulb,
            DeviceArchetype::UnknownArchetype,
        ),
        (
            DeviceArchetype::UnknownArchetype,
            DeviceArchetype::SultanBulb,
        ),
    ] {
        let icons = icons_after_refresh(
            DeviceArchetype::UnknownArchetype,
            device_icon.clone(),
            light_icon.clone(),
        )
        .await?;
        assert_eq!(icons, (device_icon, light_icon));
    }

    Ok(())
}

/// The user changes an icon after a refresh has already brought the product data
/// up to date: the saved product data has the icon of this version, and the
/// icons differ from it. The next refresh must not put the icons back.
#[tokio::test]
async fn an_icon_chosen_after_a_refresh_is_kept_by_the_next_one() -> TestResult<()> {
    let icons = icons_after_refresh(
        DeviceArchetype::HueLightstrip,
        DeviceArchetype::SultanBulb,
        DeviceArchetype::SultanBulb,
    )
    .await?;
    assert_eq!(
        icons,
        (DeviceArchetype::SultanBulb, DeviceArchetype::SultanBulb)
    );

    Ok(())
}

/// The strip, as a light that Z2M reports with the manufacturer "Philips" (as it
/// does for the Hue Signe)
fn philips_strip() -> Z2mDeviceFixture {
    let mut device = strip();
    device.bridge_device["manufacturer"] = json!("Philips");
    device
}

/// The strip, reported as another model of Hue light
fn strip_of_model(model_id: &str) -> Z2mDeviceFixture {
    let mut device = strip();
    device.bridge_device["model_id"] = json!(model_id);
    device
}

/// The effects that the device database lists for a Hue color lamp (LCT016), which
/// offers some of the effects
fn lct016_effects() -> &'static [LightEffect] {
    hue_effects("LCT016").effects
}

async fn strip_light(bridge: &TestBridge, owner: &ResourceLink) -> TestResult<Light> {
    let lights = bridge
        .hue_client
        .get_resources::<Box<Light>>(RType::Light)
        .await?;
    Ok(lights
        .into_iter()
        .find(|light| &light.owner == owner)
        .map(|light| *light)
        .expect("the light is there"))
}

/// A light that an earlier version saved for the strip, without effects
fn saved_strip_light() -> TestResult<Light> {
    let device_link = RType::Device.deterministic(&strip_ieee()?);
    Ok(Light::new(
        device_link,
        LightMetadata::new(DeviceArchetype::HueLightstrip, "strip"),
    ))
}

/// A light with all the effects, and the effect that is running (if any)
fn with_all_effects(mut light: Light, running: LightEffect) -> Light {
    light.effects = Some(LightEffects {
        status: running,
        ..LightEffects::all()
    });
    light.effects_v2 = Some(LightEffectsV2::all());
    light.timed_effects = Some(LightTimedEffects::all());
    light
}

/// Start a bridge with the given strip paired, and the light that an earlier
/// version saved for it, if any
async fn start_with_strip(
    device: Z2mDeviceFixture,
    saved_light: Option<Light>,
) -> TestResult<TestBridge> {
    let light_link = RType::Light.deterministic(&strip_ieee()?);

    let mut bridge = TestBridge::start_with_seed(
        Z2mFixture::new()
            .with_group(Z2mGroupFixture::new(&ROOM).with_member(&device))
            .with_device(device)
            .into_state(),
        |resources| {
            if let Some(light) = saved_light {
                resources.add(&light_link, Resource::Light(Box::new(light)))?;
            }
            Ok(())
        },
    )
    .await?;
    // the room is added after the lights, so the lights have been imported
    bridge.wait_for_room(&ROOM).await?;
    Ok(bridge)
}

/// Lights that the device database does not have are Hue lights when Z2M reports
/// them as "Philips", the name of Signify before 2018
#[tokio::test]
async fn unlisted_lights_reported_as_philips_get_hue_effects() -> TestResult<()> {
    let device_link = RType::Device.deterministic(&strip_ieee()?);
    let mut strip = philips_strip();
    strip.bridge_device["model_id"] = json!("not in the device database");

    let bridge = start_with_strip(strip, None).await?;

    let device: Device = bridge.hue_client.get_resource(device_link).await?;
    assert!(device.product_data.certified);
    let light = strip_light(&bridge, &device_link).await?;
    assert_eq!(light.effects, Some(LightEffects::all()));
    assert_eq!(light.effects_v2, Some(LightEffectsV2::all()));
    assert_eq!(light.timed_effects, Some(LightTimedEffects::all()));

    Ok(())
}

#[tokio::test]
async fn lights_get_the_effects_that_a_real_bridge_lists_for_their_model() -> TestResult<()> {
    let device_link = RType::Device.deterministic(&strip_ieee()?);

    // a Hue color lamp: some of the effects, and no timed effects
    let bridge = start_with_strip(strip_of_model("LCT016"), None).await?;

    let light = strip_light(&bridge, &device_link).await?;
    assert_eq!(
        light.effects,
        Some(LightEffects::with_values(lct016_effects()))
    );
    assert_eq!(
        light.effects_v2,
        Some(LightEffectsV2::with_values(lct016_effects()))
    );
    assert!(light.timed_effects.is_none());

    Ok(())
}

#[tokio::test]
async fn saved_effects_are_refreshed_to_those_of_the_model() -> TestResult<()> {
    let device_link = RType::Device.deterministic(&strip_ieee()?);

    // saved by an earlier version, which gave this light no effects
    let bridge = start_with_strip(philips_strip(), Some(saved_strip_light()?)).await?;
    let light = strip_light(&bridge, &device_link).await?;
    assert_eq!(light.effects, Some(LightEffects::all()));
    assert_eq!(light.effects_v2, Some(LightEffectsV2::all()));
    assert_eq!(light.timed_effects, Some(LightTimedEffects::all()));

    // saved by an earlier version, which gave every Hue light all effects
    let saved = with_all_effects(saved_strip_light()?, LightEffect::NoEffect);

    let bridge = start_with_strip(strip_of_model("LCT024"), Some(saved.clone())).await?;
    let light = strip_light(&bridge, &device_link).await?;
    assert!(light.effects.is_none());
    assert!(light.effects_v2.is_none());
    assert!(light.timed_effects.is_none());

    let bridge = start_with_strip(strip_of_model("LCT016"), Some(saved)).await?;
    let light = strip_light(&bridge, &device_link).await?;
    assert_eq!(
        light.effects,
        Some(LightEffects::with_values(lct016_effects()))
    );
    assert_eq!(
        light.effects_v2,
        Some(LightEffectsV2::with_values(lct016_effects()))
    );
    assert!(light.timed_effects.is_none());

    Ok(())
}

#[tokio::test]
async fn the_effect_that_is_running_is_kept_by_the_refresh() -> TestResult<()> {
    let device_link = RType::Device.deterministic(&strip_ieee()?);

    // saved with the effects of its model, and an effect that is running
    let saved = with_all_effects(saved_strip_light()?, LightEffect::Candle);
    let bridge = start_with_strip(philips_strip(), Some(saved)).await?;

    let light = strip_light(&bridge, &device_link).await?;
    assert_eq!(light.effects.map(|fx| fx.status), Some(LightEffect::Candle));

    Ok(())
}

/// Z2M sends the list of its devices again whenever it changes. Importing it
/// again must not change, or send events for, what is up to date already.
#[tokio::test]
async fn importing_the_devices_again_sends_no_events() -> TestResult<()> {
    let device = strip().with_state(json!({"state": "OFF", "brightness": 127}));
    let state = Z2mFixture::new()
        .with_group(Z2mGroupFixture::new(&ROOM).with_member(&device))
        .with_device(device)
        .into_state();
    let devices = state["bridge/devices"].clone();

    let mut bridge = TestBridge::start(state).await?;
    bridge.wait_for_room(&ROOM).await?;
    let light = bridge.wait_for_light(STRIP).await?;
    let mut hue_events = bridge.hue_client.subscribe_events();

    bridge
        .z2m
        .publish_topic("bridge/devices".to_string(), devices)?;
    // Z2M messages are handled in order: the devices have been imported by the
    // time that this update of the light arrives
    bridge.z2m.publish(&light, json!({"state": "ON"}))?;
    hue_events.expect_update_resource(light.link).await?;

    // nothing was sent before it, which would still be waiting here
    hue_events.expect_quiet().await
}
