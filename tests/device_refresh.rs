use std::collections::BTreeSet;

use hue::api::{
    Device, DeviceArchetype, DeviceProductData, Light, LightMetadata, Metadata, RType, Resource,
    ResourceLink,
};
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
