use bifrost_api::backend::BackendRequest;
use hue::binning::{SegmentBinning, room_thirds};
use hue::devicedb::gradient_product_data;
use hue::error::HueError;
use hue::gradient::GradientProductData;
use serde_json::Value;
use uuid::{Uuid, uuid};

use hue::api::{
    Bridge, Device, Entertainment, EntertainmentConfiguration, EntertainmentConfigurationAction,
    EntertainmentConfigurationChannels, EntertainmentConfigurationLocations,
    EntertainmentConfigurationNew, EntertainmentConfigurationServiceLocations,
    EntertainmentConfigurationStatus, EntertainmentConfigurationStreamMembers,
    EntertainmentConfigurationStreamProxy, EntertainmentConfigurationStreamProxyMode,
    EntertainmentConfigurationStreamProxyUpdate, EntertainmentConfigurationUpdate, Light,
    LightMode, Position, RType, Resource, ResourceLink,
};

use crate::error::ApiResult;
use crate::resource::Resources;
use crate::routes::auth::STANDARD_APPLICATION_ID;
use crate::routes::clip::{ApiV2Result, V2Reply};
use crate::server::appstate::AppState;

pub async fn post_resource(state: &AppState, req: Value) -> ApiV2Result {
    let new: EntertainmentConfigurationNew = serde_json::from_value(req)?;

    let mut lock = state.res.lock().await;

    let locations = EntertainmentConfigurationLocations {
        service_locations: new
            .locations
            .service_locations
            .into_iter()
            .map(Into::into)
            .collect(),
    };

    let segment_binning = state.config().bifrost.entertainment_segment_binning;
    let channels = make_channels(&lock, &locations.service_locations, segment_binning)?;
    let light_services = make_services(&lock, &locations.service_locations)?;

    let auto_node = find_bridge_entertainment(&lock)?;

    let obj = Resource::EntertainmentConfiguration(EntertainmentConfiguration {
        name: new.metadata.name.clone(),
        configuration_type: new.configuration_type,
        metadata: new.metadata,
        status: EntertainmentConfigurationStatus::Inactive,
        stream_proxy: new.stream_proxy.map_or_else(
            || EntertainmentConfigurationStreamProxy {
                mode: EntertainmentConfigurationStreamProxyMode::Auto,
                node: auto_node,
            },
            |sp| match sp {
                EntertainmentConfigurationStreamProxyUpdate::Auto => {
                    EntertainmentConfigurationStreamProxy {
                        mode: EntertainmentConfigurationStreamProxyMode::Auto,
                        node: auto_node,
                    }
                }
                EntertainmentConfigurationStreamProxyUpdate::Manual { node } => {
                    EntertainmentConfigurationStreamProxy {
                        mode: EntertainmentConfigurationStreamProxyMode::Manual,
                        node,
                    }
                }
            },
        ),
        channels,
        locations,
        light_services,
        active_streamer: None,
    });

    let rlink = ResourceLink::new(Uuid::new_v4(), obj.rtype());
    lock.add(&rlink, obj)?;
    drop(lock);

    V2Reply::ok(rlink)
}

/// A position in the entertainment area, and the light segments that are there
type PositionedMembers = (Position, Vec<EntertainmentConfigurationStreamMembers>);

/// Positions of the `count` segments of a multi-segment light
///
/// `placement` holds the points given by the Hue app for the light. If these
/// don't include a start and an end point, the fixed positions are used. Those
/// of a binned light repeat the position of each group, so its segments are
/// still merged into channels.
fn segment_positions(
    gradient: &GradientProductData,
    binning: SegmentBinning,
    placement: &[Position],
    count: u16,
) -> Vec<Position> {
    match (binning, placement) {
        (SegmentBinning::RoomThirds, [start, .., end]) => Position::spread(start, end, count)
            .iter()
            .map(room_thirds)
            .collect(),
        _ => gradient
            .entertainment_channel_positions
            .iter()
            .cycle()
            .take(usize::from(count))
            .cloned()
            .collect(),
    }
}

/// Merge everything that is at the same position, in order of first appearance
fn merge_by_position(segments: Vec<PositionedMembers>) -> Vec<PositionedMembers> {
    let mut merged: Vec<PositionedMembers> = vec![];

    for (position, members) in segments {
        match merged.iter_mut().find(|(pos, _)| *pos == position) {
            Some((_, existing)) => existing.extend(members),
            None => merged.push((position, members)),
        }
    }

    merged
}

fn make_channels(
    lock: &Resources,
    locations: &[EntertainmentConfigurationServiceLocations],
    segment_binning: bool,
) -> ApiResult<Vec<EntertainmentConfigurationChannels>> {
    let mut channels: Vec<PositionedMembers> = vec![];

    for location in locations {
        let Some(pos) = location.positions.first() else {
            continue;
        };
        let ent: &Entertainment = lock.get(&location.service)?;

        let device = lock.get::<Device>(&ent.owner)?;

        let gradient = gradient_product_data(&device.product_data.model_id);
        let binning = if segment_binning {
            gradient.segment_binning
        } else {
            SegmentBinning::PerSegment
        };

        let count = ent.segments.as_ref().map_or(1, |segs| segs.segments.len());
        let positions = if count > 1 {
            segment_positions(
                &gradient,
                binning,
                &location.positions,
                u16::try_from(count)?,
            )
        } else {
            vec![pos.clone()]
        };

        let segments = (0..)
            .zip(positions)
            .map(|(index, position)| {
                let member = EntertainmentConfigurationStreamMembers {
                    service: location.service,
                    index,
                };
                (position, vec![member])
            })
            .collect();

        channels.extend(match binning {
            SegmentBinning::PerSegment => segments,
            SegmentBinning::RoomThirds => merge_by_position(segments),
        });
    }

    Ok((0..)
        .zip(channels)
        .map(
            |(channel_id, (position, members))| EntertainmentConfigurationChannels {
                channel_id,
                position,
                members,
            },
        )
        .collect())
}

fn make_services(
    lock: &Resources,
    locations: &[EntertainmentConfigurationServiceLocations],
) -> ApiResult<Vec<ResourceLink>> {
    let mut res = vec![];

    for location in locations {
        let ent: &Entertainment = lock.get(&location.service)?;
        if let Some(ren) = ent.renderer_reference {
            res.push(ren);
        }
    }

    Ok(res)
}

fn find_bridge_entertainment(lock: &Resources) -> ApiResult<ResourceLink> {
    let bridge_id = lock.get_resource_ids_by_type(RType::Bridge)[0];

    let bridge: &Bridge = lock.get_id(bridge_id)?;

    let bridge_dev: &Device = lock.get_id(bridge.owner.rid)?;

    let bridge_ent = bridge_dev
        .services
        .iter()
        .find(|obj| obj.rtype == RType::Entertainment)
        .copied()
        .ok_or(HueError::NotFound(bridge_id))?;

    Ok(bridge_ent)
}

#[must_use]
pub fn active_area(res: &Resources) -> Option<Uuid> {
    res.get_resource_ids_by_type(RType::EntertainmentConfiguration)
        .into_iter()
        .find(|id| {
            res.get_id::<EntertainmentConfiguration>(*id)
                .is_ok_and(|ec| ec.status == EntertainmentConfigurationStatus::Active)
        })
}

pub async fn put_resource_id(state: &AppState, rlink: ResourceLink, put: Value) -> ApiV2Result {
    let upd: EntertainmentConfigurationUpdate = serde_json::from_value(put)?;

    let mut lock = state.res.lock().await;

    // A real bridge streams one area at a time. It accepts a start for another
    // area while one is streaming, or a stop for an area that isn't, and
    // ignores both
    let streaming = active_area(&lock);
    let action = upd.action.clone().filter(|action| match action {
        EntertainmentConfigurationAction::Start => streaming.is_none_or(|id| id == rlink.rid),
        EntertainmentConfigurationAction::Stop => streaming == Some(rlink.rid),
    });

    let mut locations = None;
    let mut channels = vec![];
    let mut light_services = vec![];

    if let Some(locs) = &upd.locations {
        let newlocs = EntertainmentConfigurationLocations {
            service_locations: locs
                .service_locations
                .clone()
                .into_iter()
                .map(Into::into)
                .collect(),
        };
        let segment_binning = state.config().bifrost.entertainment_segment_binning;
        channels = make_channels(&lock, &newlocs.service_locations, segment_binning)?;
        light_services = make_services(&lock, &newlocs.service_locations)?;
        locations = Some(newlocs);
    }

    if let Some(action) = &action {
        let rids: Vec<_> = lock
            .get::<EntertainmentConfiguration>(&rlink)?
            .light_services
            .iter()
            .map(|s| s.rid)
            .collect();

        let mode = match action {
            EntertainmentConfigurationAction::Start => LightMode::Streaming,
            EntertainmentConfigurationAction::Stop => LightMode::Normal,
        };

        for rid in rids {
            lock.update::<Light>(&rid, |light| {
                light.mode = mode;
            })?;
        }
    }

    let bridge_ent = find_bridge_entertainment(&lock)?;

    lock.update::<EntertainmentConfiguration>(&rlink.rid, |ec| {
        if let Some(_locations) = &upd.locations {
            ec.locations = locations.unwrap();
            ec.channels = channels;
            ec.light_services = light_services;
        }

        if let Some(proxy) = &upd.stream_proxy {
            match proxy {
                EntertainmentConfigurationStreamProxyUpdate::Auto => {
                    ec.stream_proxy.mode = EntertainmentConfigurationStreamProxyMode::Auto;
                    ec.stream_proxy.node = bridge_ent;
                }
                EntertainmentConfigurationStreamProxyUpdate::Manual { node } => {
                    ec.stream_proxy.mode = EntertainmentConfigurationStreamProxyMode::Manual;
                    ec.stream_proxy.node = *node;
                }
            }
        }

        if let Some(ctype) = &upd.configuration_type {
            ec.configuration_type = ctype.clone();
        }

        if let Some(md) = &upd.metadata {
            ec.metadata = md.clone();
        }

        if let Some(action) = &action {
            match action {
                EntertainmentConfigurationAction::Start => {
                    ec.active_streamer =
                        Some(RType::AuthV1.link_to(uuid!(STANDARD_APPLICATION_ID)));
                    ec.status = EntertainmentConfigurationStatus::Active;
                }
                EntertainmentConfigurationAction::Stop => {
                    ec.active_streamer = None;
                    ec.status = EntertainmentConfigurationStatus::Inactive;
                }
            }
        }
    })?;

    match action {
        Some(EntertainmentConfigurationAction::Start) => {
            lock.backend_request(BackendRequest::EntertainmentStart(rlink.rid))?;
        }
        Some(EntertainmentConfigurationAction::Stop) => {
            lock.backend_request(BackendRequest::EntertainmentStop())?;
        }
        None => {}
    }

    drop(lock);

    V2Reply::ok(rlink)
}
