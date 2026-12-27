use hue::api::{
    EntertainmentConfiguration, EntertainmentConfigurationStatus, Position, Resource, ResourceLink,
};
use hue::stream::{HueStreamLightsV2, Rgb16, Rgb16V2};
use hue::zigbee::{
    EntertainmentZigbeeStream as Stream, HueEntFrame, HueEntFrameLightRecord, HueEntSegmentConfig,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::time::sleep;

use crate::common::fixture::{self, FixtureDevice, Z2mFixture};
use crate::common::{TestBridge, TestResult, Z2mRequests};

pub mod common;

const ACTIVE: EntertainmentConfigurationStatus = EntertainmentConfigurationStatus::Active;
const INACTIVE: EntertainmentConfigurationStatus = EntertainmentConfigurationStatus::Inactive;

const HUE_WHITE_AMBIANCE: FixtureDevice = FixtureDevice {
    id: 1,
    friendly_name: "hue_white_ambiance",
};

fn z2m_state() -> BTreeMap<String, Value> {
    Z2mFixture::new()
        .with_device(fixture::hue::white_ambience(&HUE_WHITE_AMBIANCE))
        .into_state()
}

/// Two entertainment areas on the same light, so that starting either one
/// opens a stream in the z2m backend
async fn start_with_two_areas() -> TestResult<(TestBridge, ResourceLink, ResourceLink)> {
    let mut bridge = TestBridge::start(z2m_state()).await?;
    let device = bridge.wait_for_device(HUE_WHITE_AMBIANCE).await?;
    let Resource::Device(device) = &device.obj else {
        panic!("expected a light device");
    };
    let service = *device
        .entertainment_service()
        .expect("light has an entertainment service");

    let mut areas = vec![];
    for name in ["first", "second"] {
        let area = bridge
            .hue_client
            .post(
                "/clip/v2/resource/entertainment_configuration",
                &json!({
                    "configuration_type": "music",
                    "metadata": { "name": name },
                    "locations": { "service_locations": [{
                        "service": service,
                        "positions": [{ "x": 0.0, "y": 0.0, "z": 0.0 }],
                    }]},
                }),
            )
            .await?;
        areas.push(area);
    }

    Ok((bridge, areas[0], areas[1]))
}

async fn send_action(bridge: &TestBridge, area: ResourceLink, action: &str) -> TestResult<()> {
    bridge
        .hue_client
        .put(
            &format!("/clip/v2/resource/entertainment_configuration/{}", area.rid),
            &json!({ "action": action }),
        )
        .await
}

async fn status(
    bridge: &TestBridge,
    area: ResourceLink,
) -> TestResult<EntertainmentConfigurationStatus> {
    Ok(bridge
        .hue_client
        .get_resource::<EntertainmentConfiguration>(area)
        .await?
        .status)
}

#[tokio::test]
async fn start_is_ignored_while_another_area_streams() -> TestResult<()> {
    let (bridge, first, second) = start_with_two_areas().await?;

    send_action(&bridge, first, "start").await?;
    send_action(&bridge, second, "start").await?;

    assert_eq!(status(&bridge, first).await?, ACTIVE);
    assert_eq!(status(&bridge, second).await?, INACTIVE);
    Ok(())
}

#[tokio::test]
async fn stop_is_ignored_for_an_area_that_is_not_streaming() -> TestResult<()> {
    let (bridge, first, second) = start_with_two_areas().await?;

    send_action(&bridge, first, "start").await?;
    send_action(&bridge, second, "stop").await?;

    // the z2m backend handles a stop in the background
    sleep(Duration::from_millis(200)).await;

    assert_eq!(status(&bridge, first).await?, ACTIVE);
    Ok(())
}

#[tokio::test]
async fn another_area_can_start_after_a_stop() -> TestResult<()> {
    let (bridge, first, second) = start_with_two_areas().await?;

    send_action(&bridge, first, "start").await?;
    send_action(&bridge, first, "stop").await?;
    send_action(&bridge, second, "start").await?;

    assert_eq!(status(&bridge, first).await?, INACTIVE);
    assert_eq!(status(&bridge, second).await?, ACTIVE);
    Ok(())
}

const SIGNE: FixtureDevice = FixtureDevice {
    id: 0x20,
    friendly_name: "signe",
};

const PLAY_STRIP: FixtureDevice = FixtureDevice {
    id: 0x40,
    friendly_name: "play_strip",
};

fn gradient_lights() -> BTreeMap<String, Value> {
    Z2mFixture::new()
        .with_device(fixture::hue::signe_gradient_floor(&SIGNE))
        .with_device(fixture::hue::play_gradient_lightstrip(&PLAY_STRIP))
        .into_state()
}

/// The points that the Hue app gives for a standing lamp
fn standing(x: f64, y: f64, (bottom, top): (f64, f64)) -> Vec<Position> {
    vec![Position::new(x, y, bottom), Position::new(x, y, top)]
}

/// The height of a Signe that was not moved up or down in the Hue app
const DEFAULT_HEIGHT: (f64, f64) = (-0.77, 0.77);

async fn service_locations(
    bridge: &mut TestBridge,
    lights: &[(FixtureDevice, Vec<Position>)],
) -> TestResult<Value> {
    let mut locations = vec![];
    for (light, positions) in lights {
        let device = bridge.wait_for_device(light.clone()).await?;
        let Resource::Device(device) = &device.obj else {
            panic!("expected a light device");
        };
        let service = device
            .entertainment_service()
            .expect("light has an entertainment service");
        locations.push(json!({ "service": service, "positions": positions }));
    }
    Ok(json!({ "service_locations": locations }))
}

async fn create_area(
    bridge: &mut TestBridge,
    lights: &[(FixtureDevice, Vec<Position>)],
) -> TestResult<ResourceLink> {
    let locations = service_locations(bridge, lights).await?;
    bridge
        .hue_client
        .post(
            "/clip/v2/resource/entertainment_configuration",
            &json!({
                "configuration_type": "music",
                "metadata": { "name": "area" },
                "locations": locations,
            }),
        )
        .await
}

/// The position and segments of each channel, in order
async fn channels(
    bridge: &TestBridge,
    area: ResourceLink,
) -> TestResult<Vec<(Position, Vec<u16>)>> {
    let area = bridge
        .hue_client
        .get_resource::<EntertainmentConfiguration>(area)
        .await?;

    for (channel, expected_id) in area.channels.iter().zip(0..) {
        assert_eq!(channel.channel_id, expected_id);
    }

    Ok(area
        .channels
        .into_iter()
        .map(|chan| {
            let segments = chan.members.iter().map(|member| member.index).collect();
            (chan.position, segments)
        })
        .collect())
}

/// Save a new placement for the lights of an area, like the Hue app does
async fn move_lights(
    bridge: &mut TestBridge,
    area: ResourceLink,
    lights: &[(FixtureDevice, Vec<Position>)],
) -> TestResult<()> {
    let locations = service_locations(bridge, lights).await?;
    bridge
        .hue_client
        .put(
            &format!("/clip/v2/resource/entertainment_configuration/{}", area.rid),
            &json!({ "locations": locations }),
        )
        .await?;
    Ok(())
}

async fn segments(bridge: &TestBridge, area: ResourceLink) -> TestResult<Vec<Vec<u16>>> {
    let channels = channels(bridge, area).await?;
    Ok(channels.into_iter().map(|(_, segments)| segments).collect())
}

/// Data of the next Hue entertainment command of the given kind
async fn next_entertainment_command(
    requests: &mut Z2mRequests,
    command: u8,
) -> TestResult<Vec<u8>> {
    loop {
        let request = requests.next_request().await?;
        let zcl = &request.payload["zclcommand"];
        if zcl["command"] == command {
            return Ok(serde_json::from_value(zcl["payload"]["data"].clone())?);
        }
    }
}

// The expected channels of a Signe were measured on a real Hue bridge

#[tokio::test]
async fn signe_segments_are_grouped_by_height() -> TestResult<()> {
    let mut bridge = TestBridge::start(gradient_lights()).await?;

    for (height, bottom, middle, top) in [
        (DEFAULT_HEIGHT, vec![0, 1], vec![2, 3, 4], vec![5, 6]),
        ((-0.54, 1.0), vec![0], vec![1, 2, 3], vec![4, 5, 6]),
        ((-1.0, 0.54), vec![0, 1, 2], vec![3, 4, 5], vec![6]),
    ] {
        let area = create_area(&mut bridge, &[(SIGNE, standing(1.0, 1.0, height))]).await?;

        assert_eq!(
            channels(&bridge, area).await?,
            [
                (Position::new(0.4, 0.8, -0.4), bottom),
                (Position::new(0.4, 0.8, 0.0), middle),
                (Position::new(0.4, 0.8, 0.4), top),
            ]
        );
    }
    Ok(())
}

#[tokio::test]
async fn signe_in_the_back_is_one_channel() -> TestResult<()> {
    let mut bridge = TestBridge::start(gradient_lights()).await?;

    // the height makes no difference in the back of the room
    for height in [DEFAULT_HEIGHT, (-0.54, 1.0), (-1.0, 0.54)] {
        let placement = standing(-0.974, -1.0, height);
        let area = create_area(&mut bridge, &[(SIGNE, placement)]).await?;

        assert_eq!(
            channels(&bridge, area).await?,
            [(Position::new(-0.8, -0.8, 0.0), vec![0, 1, 2, 3, 4, 5, 6])]
        );
    }
    Ok(())
}

#[tokio::test]
async fn signe_without_a_start_and_end_point_is_still_grouped() -> TestResult<()> {
    let mut bridge = TestBridge::start(gradient_lights()).await?;
    let placement = vec![Position::new(1.0, 1.0, 0.0)];
    let area = create_area(&mut bridge, &[(SIGNE, placement)]).await?;

    assert_eq!(
        segments(&bridge, area).await?,
        [vec![0, 1], vec![2, 3, 4], vec![5, 6]]
    );
    Ok(())
}

#[tokio::test]
async fn only_the_segments_of_one_signe_are_grouped() -> TestResult<()> {
    let mut bridge = TestBridge::start(gradient_lights()).await?;

    // the channels of the strip are at the same positions as those of the Signe
    let area = create_area(
        &mut bridge,
        &[
            (PLAY_STRIP, standing(0.0, 1.0, DEFAULT_HEIGHT)),
            (SIGNE, standing(-1.0, 1.0, DEFAULT_HEIGHT)),
        ],
    )
    .await?;

    let mut expected: Vec<Vec<u16>> = (0..7).map(|index| vec![index]).collect();
    expected.extend([vec![0, 1], vec![2, 3, 4], vec![5, 6]]);
    assert_eq!(segments(&bridge, area).await?, expected);
    Ok(())
}

#[tokio::test]
async fn segment_binning_can_be_turned_off() -> TestResult<()> {
    let mut bridge = TestBridge::start_with_config(gradient_lights(), |config| {
        config.bifrost.entertainment_segment_binning = false;
    })
    .await?;
    let placement = standing(1.0, -1.0, DEFAULT_HEIGHT);
    let area = create_area(&mut bridge, &[(SIGNE, placement)]).await?;

    // the placement makes no difference
    let expected: Vec<_> = [-0.4, -0.4, 0.0, 0.0, 0.0, 0.4, 0.4]
        .into_iter()
        .zip(0..)
        .map(|(z, index)| (Position::new(-0.4, 0.8, z), vec![index]))
        .collect();
    assert_eq!(channels(&bridge, area).await?, expected);
    Ok(())
}

#[tokio::test]
async fn channels_only_change_when_the_placement_is_saved() -> TestResult<()> {
    let mut bridge = TestBridge::start(gradient_lights()).await?;
    let front = standing(1.0, 1.0, DEFAULT_HEIGHT);
    let area = create_area(&mut bridge, &[(SIGNE, front)]).await?;
    let path = format!("/clip/v2/resource/entertainment_configuration/{}", area.rid);

    let rename = json!({ "metadata": { "name": "renamed" } });
    bridge.hue_client.put(&path, &rename).await?;
    assert_eq!(channels(&bridge, area).await?.len(), 3);

    let back = standing(1.0, -1.0, DEFAULT_HEIGHT);
    move_lights(&mut bridge, area, &[(SIGNE, back)]).await?;
    assert_eq!(channels(&bridge, area).await?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn moving_a_signe_up_regroups_its_segments() -> TestResult<()> {
    let mut bridge = TestBridge::start(gradient_lights()).await?;
    let placement = standing(1.0, 1.0, DEFAULT_HEIGHT);
    let area = create_area(&mut bridge, &[(SIGNE, placement)]).await?;
    assert_eq!(
        segments(&bridge, area).await?,
        [vec![0, 1], vec![2, 3, 4], vec![5, 6]]
    );

    let higher = standing(1.0, 1.0, (-0.54, 1.0));
    move_lights(&mut bridge, area, &[(SIGNE, higher)]).await?;
    assert_eq!(
        segments(&bridge, area).await?,
        [vec![0], vec![1, 2, 3], vec![4, 5, 6]]
    );
    Ok(())
}

/// Stream one frame to an area with the given number of channels
///
/// Returns the address of each segment of the light, and the addresses of the
/// light records in the frame.
async fn stream_frame(
    bridge: &TestBridge,
    area: ResourceLink,
    channel_count: u8,
) -> TestResult<(Vec<u16>, Vec<u16>)> {
    let mut requests = bridge.z2m.subscribe_requests();
    send_action(bridge, area, "start").await?;

    let mapping = next_entertainment_command(&mut requests, Stream::CMD_SEGMENT_MAP).await?;
    let mapping = HueEntSegmentConfig::parse(&mapping)?.members;

    // frames that come too soon after the backend was started are dropped, to
    // stay within its frame rate
    sleep(Duration::from_millis(200)).await;

    let rgb = Rgb16 {
        r: 0xFFFF,
        g: 0,
        b: 0,
    };
    let frame = (0..channel_count)
        .map(|channel| Rgb16V2 { channel, rgb })
        .collect();
    bridge
        .send_entertainment_frame(HueStreamLightsV2::Rgb(frame))
        .await?;

    let frame = next_entertainment_command(&mut requests, Stream::CMD_FRAME).await?;
    let records = HueEntFrame::parse(&frame)?
        .blks
        .iter()
        .map(HueEntFrameLightRecord::addr)
        .collect();
    Ok((mapping, records))
}

#[tokio::test]
async fn segments_of_a_channel_share_one_light_record() -> TestResult<()> {
    let mut bridge = TestBridge::start(gradient_lights()).await?;
    let placement = standing(1.0, 1.0, DEFAULT_HEIGHT);
    let area = create_area(&mut bridge, &[(SIGNE, placement)]).await?;

    let (mapping, records) = stream_frame(&bridge, area, 3).await?;

    let (bottom, middle, top) = (0x20, 0x22, 0x25);
    assert_eq!(mapping, [bottom, bottom, middle, middle, middle, top, top]);
    assert_eq!(records, [bottom, middle, top]);
    Ok(())
}

#[tokio::test]
async fn signe_in_the_back_is_streamed_as_one_light_record() -> TestResult<()> {
    let mut bridge = TestBridge::start(gradient_lights()).await?;
    let placement = standing(1.0, -1.0, DEFAULT_HEIGHT);
    let area = create_area(&mut bridge, &[(SIGNE, placement)]).await?;

    let (mapping, records) = stream_frame(&bridge, area, 1).await?;

    assert_eq!(mapping, [0x20; 7]);
    assert_eq!(records, [0x20]);
    Ok(())
}

#[tokio::test]
async fn every_segment_has_its_own_light_record_without_binning() -> TestResult<()> {
    let mut bridge = TestBridge::start_with_config(gradient_lights(), |config| {
        config.bifrost.entertainment_segment_binning = false;
    })
    .await?;
    let placement = standing(1.0, 1.0, DEFAULT_HEIGHT);
    let area = create_area(&mut bridge, &[(SIGNE, placement)]).await?;

    let (mapping, records) = stream_frame(&bridge, area, 7).await?;

    let expected: Vec<u16> = (0x20..0x27).collect();
    assert_eq!(mapping, expected);
    assert_eq!(records, expected);
    Ok(())
}
