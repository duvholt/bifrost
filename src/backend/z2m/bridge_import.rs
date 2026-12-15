use std::collections::HashSet;

use maplit::btreeset;
use serde_json::json;
use uuid::Uuid;

use hue::api::{
    BridgeHome, Button, ContentConfiguration, ContentConfigurationOrder,
    ContentConfigurationOrientation, ContentConfigurationStatusType, Device, DeviceArchetype,
    DeviceProductData, Entertainment, EntertainmentSegment, EntertainmentSegments, GroupArchetype,
    GroupMetadata, GroupedLight, Light, LightEffect, LightEffects, LightEffectsV2, LightMetadata,
    LightTimedEffect, LightTimedEffects, Metadata, RType, Resource, ResourceLink, Room, Scene,
    SceneActive, SceneMetadata, SceneRecall, SceneStatus, Stub, Taurus, ZigbeeConnectivity,
    ZigbeeConnectivityStatus, Zone,
};
use hue::devicedb::{HueEffects, gradient_product_data, hue_effects};
use hue::scene_icons;
use z2m::api::ExposeLight;
use z2m::convert::{
    ExtractColorTemperature, ExtractDeviceProductData, ExtractDimming, ExtractLightColor,
    ExtractLightGradient,
};

use crate::backend::z2m::Z2mBackend;
use crate::backend::z2m::button::Z2mButtonData;
use crate::error::{ApiError, ApiResult};
use crate::model::state::AuxData;
use crate::resource::Resources;

impl Z2mBackend {
    pub async fn add_light(
        &mut self,
        apidev: &z2m::api::Device,
        expose: &ExposeLight,
    ) -> ApiResult<()> {
        let name = &apidev.friendly_name;

        let link_device = Device::zigbee_resource_link(apidev.ieee_address.as_u64());
        let link_light = Light::resource_link(apidev.ieee_address.as_u64());
        let link_enttm = Entertainment::zigbee_resource_link(apidev.ieee_address.as_u64());
        let link_taurus = Taurus::resource_link(apidev.ieee_address.as_u64());
        let link_zigcon = ZigbeeConnectivity::zigbee_resource_link(apidev.ieee_address.as_u64());

        let product_data = DeviceProductData::guess_from_device(apidev);
        let metadata = LightMetadata::new(product_data.product_archetype.clone(), name);

        // Hue lights get the effects of their model, other lights none
        let effects = if product_data.certified {
            hue_effects(&product_data.model_id)
        } else {
            HueEffects::NONE
        };
        let gradient = apidev.expose_gradient();
        let gradient_product_data = gradient_product_data(&product_data.model_id);

        let dev = Device {
            product_data,
            metadata: metadata.clone().into(),
            services: btreeset![link_zigcon, link_light, link_enttm, link_taurus],
            identify: Some(Stub),
            usertest: None,
        };

        self.map.insert(name.clone(), link_light);
        self.rmap.insert(link_device, name.clone());
        self.rmap.insert(link_light, name.clone());

        let mut light = Light::new(link_device, metadata);

        light.dimming = expose
            .feature("brightness")
            .and_then(ExtractDimming::extract_from_expose);
        log::trace!("Detected dimming: {:?}", &light.dimming);

        light.color_temperature = expose
            .feature("color_temp")
            .and_then(ExtractColorTemperature::extract_from_expose);
        log::trace!("Detected color temperature: {:?}", &light.color_temperature);

        light.color = expose
            .feature("color_xy")
            .and_then(ExtractLightColor::extract_from_expose);
        log::trace!("Detected color: {:?}", &light.color);

        light.gradient = gradient.and_then(|gradient| {
            ExtractLightGradient::extract_from_expose(gradient, &gradient_product_data)
        });
        log::trace!("Detected gradient support: {:?}", &light.gradient);

        if effects.has_effects() {
            log::trace!("Detected Hue light: enabling effects ({effects:?})");
            light.effects = Some(LightEffects::with_values(effects.effects));
            light.effects_v2 = Some(LightEffectsV2::with_values(effects.effects));
        }
        if effects.has_timed_effects() {
            light.timed_effects = Some(LightTimedEffects::with_values(effects.timed_effects));
        }

        if gradient.is_some() {
            let config = gradient_product_data.content_configuration;
            light.content_configuration = Some(ContentConfiguration {
                orientation: Some(ContentConfigurationOrientation {
                    configurable: config.configurable,
                    orientation: config.orientation,
                    status: ContentConfigurationStatusType::Set,
                }),
                order: Some(ContentConfigurationOrder {
                    configurable: config.configurable,
                    order: config.order,
                    status: ContentConfigurationStatusType::Set,
                }),
            });
        }

        let segments = if gradient.is_some() {
            EntertainmentSegments {
                configurable: false,
                max_segments: 10,
                segments: gradient_product_data.entertainment_segments.to_vec(),
            }
        } else {
            EntertainmentSegments {
                configurable: false,
                max_segments: 1,
                segments: vec![EntertainmentSegment {
                    start: 0,
                    length: 1,
                }],
            }
        };

        // FIXME: This should be feature-detected, not always enabled
        let enttm = Entertainment {
            equalizer: true,
            owner: link_device,
            proxy: true,
            renderer: true,
            max_streams: None,
            renderer_reference: Some(link_light),
            segments: Some(segments),
        };

        // FIXME: The Taurus objects are seen on Hue Entertainment devices on a
        // real hue bridge, but nobody knows what it does. Some clients seem to
        // want them present, though.
        let taurus = Taurus {
            capabilities: vec![
                "sensor".to_string(),
                "collector".to_string(),
                "sync".to_string(),
            ],
            owner: link_device,
        };

        let zigcon = ZigbeeConnectivity {
            channel: None,
            extended_pan_id: None,
            mac_address: apidev.ieee_address.as_mac(),
            owner: link_device,
            status: ZigbeeConnectivityStatus::Connected,
        };

        let refresh = LightRefresh {
            product_data: dev.product_data.clone(),
            effects: light.effects.clone(),
            effects_v2: light.effects_v2.clone(),
            timed_effects: light.timed_effects.clone(),
        };

        let mut res = self.state.lock().await;
        res.aux_set(
            &link_light,
            AuxData::new().with_topic(name).with_backend(&self.name),
        );
        res.add(&link_device, Resource::Device(dev))?;
        res.add(&link_light, Resource::Light(Box::new(light)))?;
        res.add(&link_enttm, Resource::Entertainment(enttm))?;
        res.add(&link_taurus, Resource::Taurus(taurus))?;
        res.add(&link_zigcon, Resource::ZigbeeConnectivity(zigcon))?;

        // A light that an earlier run saved is kept as it is. Bring up to date what
        // that run may have saved differently: the product data, the icon, and
        // the effects. The gradient segments and the other entertainment data stay
        // as saved, as entertainment areas are built from them.
        refresh.apply(&mut res, &link_device, &link_light)?;
        drop(res);

        Ok(())
    }

    pub async fn add_switch(&mut self, apidev: &z2m::api::Device) -> ApiResult<Option<()>> {
        let name = &apidev.friendly_name;

        let link_device = Device::zigbee_resource_link(apidev.ieee_address.as_u64());

        let link_zbc = ZigbeeConnectivity::zigbee_resource_link(apidev.ieee_address.as_u64());

        // missing services:
        // device_power
        // device_software_update

        let mut services = btreeset![link_zbc];
        let mut buttons = vec![];

        let Some(model_id) = &apidev.model_id else {
            return Ok(None);
        };

        let Some(button_device) = Z2mButtonData::from_model_id(model_id) else {
            return Ok(None);
        };

        // Only map the topic once we know the device is supported. Otherwise,
        // state updates for unsupported switches would be routed to a resource
        // that was never created, instead of being silently ignored.
        self.map.insert(name.to_owned(), link_device);
        self.rmap.insert(link_device, name.to_owned());

        for button in &button_device.buttons {
            let link_button = Button::resource_link(apidev.ieee_address.as_u64(), &button.name);
            let button = Button {
                owner: link_device,
                metadata: button.metadata.clone(),
                button: button.data.clone(),
            };
            buttons.push((link_button, button));
            services.insert(link_button);
        }

        let dev = Device {
            product_data: DeviceProductData::guess_from_device(apidev),
            metadata: Metadata::new(DeviceArchetype::UnknownArchetype, name),
            services,
            identify: None,
            usertest: None,
        };

        let mut res = self.state.lock().await;

        let zigcon = ZigbeeConnectivity {
            channel: None,
            extended_pan_id: None,
            mac_address: apidev.ieee_address.as_mac(),
            owner: link_device,
            status: ZigbeeConnectivityStatus::Connected,
        };

        let mut aux_data = AuxData::new().with_topic(name).with_backend(&self.name);
        if let Some(model_id) = &apidev.model_id {
            // needed to look up button mappings when handling actions
            aux_data = aux_data.with_model_id(model_id);
        }
        res.aux_set(&link_device, aux_data);
        res.add(&link_device, Resource::Device(dev))?;
        for (link_button, button) in buttons {
            res.add(&link_button, Resource::Button(button))?;
        }
        res.add(&link_zbc, Resource::ZigbeeConnectivity(zigcon))?;
        drop(res);

        Ok(Some(()))
    }

    #[allow(clippy::too_many_lines)]
    pub async fn add_group(&mut self, grp: &z2m::api::Group) -> ApiResult<()> {
        let topic = grp.friendly_name.clone();
        let room_name;
        if let Some(ref prefix) = self.server.group_prefix {
            if let Some(name) = grp.friendly_name.strip_prefix(prefix) {
                room_name = name;
            } else {
                log::debug!(
                    "[{}] Ignoring room outside our prefix: {}",
                    self.name,
                    grp.friendly_name
                );
                return Ok(());
            }
        } else {
            room_name = &grp.friendly_name;
        }

        let mut lock = self.state.lock().await;
        let link_glight = self
            .find_grouped_light(&lock, grp.id, &topic)?
            .unwrap_or_else(|| GroupedLight::resource_link(&self.name, grp.id));

        let glight = if let Ok(glight) = lock.get::<GroupedLight>(&link_glight).cloned() {
            glight
        } else {
            let link_room = Room::resource_link(link_glight.rid);
            let glight = GroupedLight::new(link_room);
            lock.add(&link_glight, Resource::GroupedLight(glight.clone()))?;
            glight
        };
        let owner_link = glight.owner;
        self.set_group_aux(&mut lock, link_glight, grp.id, Some(&topic));
        drop(lock);

        let children = grp
            .members
            .iter()
            .map(|f| match owner_link.rtype {
                RType::Zone => Light::resource_link(f.ieee_address.as_u64()),
                _ => Device::zigbee_resource_link(f.ieee_address.as_u64()),
            })
            .collect();

        let mut res = self.state.lock().await;

        let mut scenes_new = HashSet::new();

        for scn in &grp.scenes {
            let scene = Scene {
                actions: vec![],
                auto_dynamic: false,
                group: owner_link,
                metadata: SceneMetadata {
                    appdata: None,
                    image: guess_scene_icon(&scn.name),
                    name: scn.name.clone(),
                },
                palette: json!({
                    "color": [],
                    "dimming": [],
                    "color_temperature": [],
                    "effects": [],
                }),
                speed: 0.5,
                recall: SceneRecall {
                    action: None,
                    dimming: None,
                    duration: None,
                },
                status: Some(SceneStatus {
                    active: SceneActive::Inactive,
                    last_recall: None,
                }),
            };

            let link_scene = Scene::resource_link(owner_link.rid, scn.id);

            res.aux_set(
                &link_scene,
                AuxData::new()
                    .with_topic(&topic)
                    .with_backend(&self.name)
                    .with_index(scn.id),
            );

            scenes_new.insert(link_scene.rid);
            res.add(&link_scene, Resource::Scene(scene))?;
        }

        let group_metadata = match res.get_resource(&owner_link) {
            Ok(group) => match group.obj {
                Resource::Room(room) => Some(room.metadata),
                Resource::Zone(zone) => Some(zone.metadata),
                _ => None,
            },
            Err(_) => None,
        };

        if let Some(group_metadata) = group_metadata.as_ref() {
            log::info!(
                "[{}] {owner_link:?} ({}) known, updating..",
                self.name,
                group_metadata.name
            );

            let scenes_old: HashSet<Uuid> =
                HashSet::from_iter(res.get_scenes_for_group(&owner_link.rid));

            log::trace!("[{}] old scenes: {scenes_old:?}", self.name);
            log::trace!("[{}] new scenes: {scenes_new:?}", self.name);
            let gone = scenes_old.difference(&scenes_new);
            log::trace!("[{}]   deleted: {gone:?}", self.name);
            for uuid in gone {
                log::debug!(
                    "[{}] Deleting orphaned {uuid:?} in {owner_link:?}",
                    self.name
                );
                let _ = res.delete(&RType::Scene.link_to(*uuid));
            }
        } else {
            log::debug!(
                "[{}] {owner_link:?} ({}) is new, adding..",
                self.name,
                room_name
            );
        }

        let mut metadata = GroupMetadata::new(GroupArchetype::Home, room_name);
        if let Some(room_conf) = self.config.rooms.get(&topic) {
            if let Some(name) = &room_conf.name {
                metadata.name.clone_from(name);
            }
            if let Some(icon) = &room_conf.icon {
                metadata.archetype = *icon;
            }
        }

        self.map.insert(topic.clone(), link_glight);
        self.rmap.insert(link_glight, topic.clone());
        self.rmap.insert(owner_link, topic.clone());

        if owner_link.rtype == RType::Room {
            for id in &res.get_resource_ids_by_type(RType::BridgeHome) {
                res.update(id, |bh: &mut BridgeHome| {
                    bh.children.insert(owner_link);
                })?;
            }
        }

        match owner_link.rtype {
            RType::Room => {
                let room = Room {
                    children,
                    metadata,
                    services: btreeset![link_glight],
                };
                if res.get::<Room>(&owner_link).is_ok() {
                    res.update::<Room>(&owner_link.rid, |r| {
                        r.services = room.services;
                        r.children = room.children;
                    })?;
                } else {
                    res.add(&owner_link, Resource::Room(room))?;
                }
            }
            RType::Zone => {
                let zone = Zone {
                    children,
                    metadata,
                    services: btreeset![link_glight],
                };
                if res.get::<Zone>(&owner_link).is_ok() {
                    res.update::<Zone>(&owner_link.rid, |z| {
                        z.services = zone.services;
                        z.children = zone.children;
                    })?;
                } else {
                    res.add(&owner_link, Resource::Zone(zone))?;
                }
            }
            _ => {}
        }

        drop(res);

        Ok(())
    }

    fn find_grouped_light(
        &self,
        resources: &Resources,
        group_id: u32,
        friendly_name: &str,
    ) -> ApiResult<Option<ResourceLink>> {
        for grouped_light in resources.get_resources_by_type(RType::GroupedLight) {
            let link = grouped_light.link();
            match resources.aux_get(&link) {
                Ok(aux) => {
                    if let Some(aux_backend) = &aux.backend
                        && aux_backend == &self.name
                        && aux.index == Some(group_id)
                    {
                        return Ok(Some(link));
                    }
                }
                Err(ApiError::AuxNotFound(_)) => {
                    // match rooms that haven't been migrated yet
                    let link_room = Room::legacy_resource_link(friendly_name);
                    let link_glight = GroupedLight::legacy_resource_link(link_room.rid, group_id);
                    if link_glight == link {
                        return Ok(Some(link_glight));
                    }
                }
                Err(err) => {
                    return Err(err);
                }
            }
        }
        Ok(None)
    }
}

/// What this version derives for a light, which is used to bring up to date the
/// product data, icon and effects of a light that an earlier version saved.
/// Nothing else is refreshed (see `add_light`).
struct LightRefresh {
    /// The product data, and with it the icon, of the device
    product_data: DeviceProductData,
    /// The effects of the light, as this version creates them
    effects: Option<LightEffects>,
    effects_v2: Option<LightEffectsV2>,
    timed_effects: Option<LightTimedEffects>,
}

impl LightRefresh {
    /// Bring the saved resources of the light up to date. Nothing is written
    /// (and no event is sent) for what is up to date already.
    fn apply(
        &self,
        res: &mut Resources,
        link_device: &ResourceLink,
        link_light: &ResourceLink,
    ) -> ApiResult<()> {
        self.update_product_data(res, link_device, link_light)?;
        self.update_effects(res, link_light)
    }

    /// Update the product data, and the icons of the device and the light unless
    /// the user changed either of them
    fn update_product_data(
        &self,
        res: &mut Resources,
        link_device: &ResourceLink,
        link_light: &ResourceLink,
    ) -> ApiResult<()> {
        let device = res.get::<Device>(link_device)?;
        let old_archetype = &device.product_data.product_archetype;
        let has_default_icon = device.metadata.archetype == *old_archetype
            && res.get::<Light>(link_light)?.metadata.archetype == *old_archetype;

        let archetype = &self.product_data.product_archetype;
        if has_default_icon && archetype != old_archetype {
            log::debug!("Updating the icon of {link_device:?} to {archetype:?}");
        }

        res.update::<Device>(&link_device.rid, |device| {
            device.product_data = self.product_data.clone();
            if has_default_icon {
                device.metadata.archetype = archetype.clone();
            }
        })?;
        if has_default_icon {
            res.update::<Light>(&link_light.rid, |light| {
                light.metadata.archetype = archetype.clone();
            })?;
        }
        Ok(())
    }

    /// Which effects a light offers, which is what the Hue app lists (the style of
    /// gradient lights is among them). Lights saved before they were known to be
    /// Hue lights have none, and lights saved before the effects of a
    /// model were known may have others than a real Hue bridge lists. The state
    /// of an effect that is running is not compared: it is kept as long as the
    /// effects are the same, and replaced with them when they are not.
    /// A field of effects that is removed altogether is not announced with an
    /// event, as the event only holds the fields that appear or change: the Hue
    /// app sees it gone when it reads the light again.
    fn update_effects(&self, res: &mut Resources, link_light: &ResourceLink) -> ApiResult<()> {
        let offered = OfferedEffects::new(
            self.effects.as_ref(),
            self.effects_v2.as_ref(),
            self.timed_effects.as_ref(),
        );
        if OfferedEffects::from(res.get::<Light>(link_light)?) == offered {
            return Ok(());
        }

        log::debug!("Updating the effects of {link_light:?}");
        res.update::<Light>(&link_light.rid, |light| {
            light.effects.clone_from(&self.effects);
            light.effects_v2.clone_from(&self.effects_v2);
            light.timed_effects.clone_from(&self.timed_effects);
        })
    }
}

/// The effects that a light lists as the ones it offers: those of `effects`,
/// `effects_v2` and `timed_effects`, if it has them
#[derive(PartialEq)]
struct OfferedEffects<'a> {
    effects: Option<&'a [LightEffect]>,
    effects_v2: Option<&'a [LightEffect]>,
    timed_effects: Option<&'a [LightTimedEffect]>,
}

impl<'a> OfferedEffects<'a> {
    fn new(
        effects: Option<&'a LightEffects>,
        effects_v2: Option<&'a LightEffectsV2>,
        timed_effects: Option<&'a LightTimedEffects>,
    ) -> Self {
        Self {
            effects: effects.map(|fx| fx.effect_values.as_slice()),
            effects_v2: effects_v2.map(|fx| fx.action.effect_values.as_slice()),
            timed_effects: timed_effects.map(|fx| fx.effect_values.as_slice()),
        }
    }
}

impl<'a> From<&'a Light> for OfferedEffects<'a> {
    fn from(light: &'a Light) -> Self {
        Self::new(
            light.effects.as_ref(),
            light.effects_v2.as_ref(),
            light.timed_effects.as_ref(),
        )
    }
}

#[allow(clippy::match_same_arms)]
fn guess_scene_icon(name: &str) -> Option<ResourceLink> {
    let icon = match name {
        /* Built-in names */
        "Bright" => scene_icons::BRIGHT,
        "Relax" => scene_icons::RELAX,
        "Night Light" => scene_icons::NIGHT_LIGHT,
        "Rest" => scene_icons::REST,
        "Concentrate" => scene_icons::CONCENTRATE,
        "Dimmed" => scene_icons::DIMMED,
        "Energize" => scene_icons::ENERGIZE,
        "Read" => scene_icons::READ,
        "Cool Bright" => scene_icons::COOL_BRIGHT,

        /* Aliases */
        "Night" => scene_icons::NIGHT_LIGHT,
        "Cool" => scene_icons::COOL_BRIGHT,
        "Dim" => scene_icons::DIMMED,

        _ => return None,
    };

    Some(ResourceLink {
        rid: icon,
        rtype: RType::PublicImage,
    })
}
