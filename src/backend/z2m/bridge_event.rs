use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;
use tokio::sync::Mutex;
use tokio_tungstenite::tungstenite;
use uuid::Uuid;

use hue::api::{
    Device, DimmingUpdate, GroupedLight, Light, LightUpdate, RType, Resource, ResourceLink, Room,
    Zone,
};
use z2m::api::{
    BridgeDevices, DeviceRemoveResponse, GroupMemberChange, GroupRemove, Message, RawMessage,
    Response,
};
use z2m::update::DeviceUpdate;

use crate::backend::z2m::Z2mBackend;
use crate::backend::z2m::button::Z2mButtonHandler;
use crate::error::{ApiError, ApiResult};
use crate::resource::Resources;

impl Z2mBackend {
    async fn handle_update_light(&mut self, uuid: &Uuid, devupd: &DeviceUpdate) -> ApiResult<()> {
        let upd: LightUpdate = devupd.into();

        let mut lock = self.state.lock().await;
        lock.update::<Light>(uuid, |light| *light += &upd)?;

        self.learner.learn(uuid, &lock, devupd)?;
        self.learner.collect(&mut lock)?;
        drop(lock);

        Ok(())
    }

    async fn handle_update_grouped_light(&self, uuid: &Uuid, upd: &DeviceUpdate) -> ApiResult<()> {
        let mut res = self.state.lock().await;
        res.update::<GroupedLight>(uuid, |glight| {
            if let Some(state) = &upd.state {
                glight.on = Some((*state).into());
            }

            if let Some(b) = upd.brightness {
                glight.dimming = Some(DimmingUpdate {
                    brightness: b / 254.0 * 100.0,
                });
            }
        })
    }

    async fn handle_update(&mut self, rid: &Uuid, payload: &Value) -> ApiResult<()> {
        if let Value::String(string) = payload
            && string.is_empty()
        {
            log::debug!("Ignoring empty payload for {rid}");
            return Ok(());
        }

        let upd = DeviceUpdate::deserialize(payload)?;
        log::trace!("Device update {upd:#?}");

        let obj = self.state.lock().await.get_resource_by_id(rid)?.obj;
        match obj {
            Resource::Light(_) => {
                if let Err(e) = self.handle_update_light(rid, &upd).await {
                    log::error!("FAIL: {e:?} in {upd:?}");
                }
            }
            Resource::GroupedLight(_) => {
                if let Err(e) = self.handle_update_grouped_light(rid, &upd).await {
                    log::error!("FAIL: {e:?} in {upd:?}");
                }
            }
            _ => {}
        }

        Ok(())
    }

    async fn handle_device_message(&mut self, msg: RawMessage) -> ApiResult<()> {
        if msg.topic.ends_with("/availability") {
            // availability: https://www.zigbee2mqtt.io/guide/usage/mqtt_topics_and_messages.html#zigbee2mqtt-friendly-name-availability
            return Ok(());
        }

        if let Some(device_topic) = msg.topic.strip_suffix("/action") {
            let Some(ref link) = self.map.get(device_topic).copied() else {
                if !self.ignore.contains(device_topic) {
                    log::warn!(
                        "[{}] Action on unknown topic {} {}",
                        self.name,
                        &msg.topic,
                        &msg.payload,
                    );
                }
                return Ok(());
            };

            let res = self.handle_action(link, &msg.payload).await;
            if let Err(ref err) = res {
                log::error!(
                    "Cannot parse update: {err}\n{}",
                    serde_json::to_string_pretty(&msg.payload)?
                );
            }
            return Ok(());
        }

        let Some(ref val) = self.map.get(&msg.topic).copied() else {
            if !self.ignore.contains(&msg.topic) {
                log::warn!(
                    "[{}] Notification on unknown topic {}",
                    self.name,
                    &msg.topic
                );
            }
            return Ok(());
        };

        let res = self.handle_update(&val.rid, &msg.payload).await;
        if let Err(ref err) = res {
            log::error!(
                "Cannot parse update: {err}\n{}",
                serde_json::to_string_pretty(&msg.payload)?
            );
        }

        /* return Ok here, since we do not want to break the event loop */
        Ok(())
    }

    async fn handle_action(
        &mut self,
        link: &ResourceLink,
        payload: &Value,
    ) -> Result<(), ApiError> {
        let lock = self.state.lock().await;

        let device = lock.get_id::<Device>(link.rid)?.clone();
        let model_id: String = if let Ok(aux) = lock.aux_get(link) {
            aux.model_id
                .as_ref()
                .unwrap_or(&device.product_data.model_id)
                .clone()
        } else {
            device.product_data.model_id.clone()
        };
        drop(lock);
        let Some(action) = payload.as_str() else {
            log::warn!("[{}] Unable to parse action payload {}", self.name, payload);
            return Ok(());
        };

        let Some(z2m_button_device) = self.get_button_handler(link, &model_id) else {
            log::info!("Ignored unsupported button device {model_id} with action {action}");
            return Ok(());
        };
        z2m_button_device
            .lock()
            .await
            .handle_action(&device, action)
            .await?;

        Ok(())
    }

    fn get_button_handler(
        &mut self,
        resource_link: &ResourceLink,
        model_id: &str,
    ) -> Option<Arc<Mutex<Z2mButtonHandler>>> {
        let handler = self.button_handlers.get(resource_link);
        if let Some(handler) = handler {
            Some(handler.clone())
        } else {
            let handler = Z2mButtonHandler::from_model_id(self.state.clone(), model_id)?;
            let handler = Arc::new(Mutex::new(handler));
            self.button_handlers.insert(*resource_link, handler.clone());
            Some(handler)
        }
    }

    async fn bridge_devices(&mut self, devices: &BridgeDevices) -> ApiResult<()> {
        for dev in devices {
            self.network.insert(dev.friendly_name.clone(), dev.clone());
            if let Some(exp) = dev.expose_light() {
                log::info!(
                    "[{}] Adding light {:?}: [{}] ({})",
                    self.name,
                    dev.ieee_address,
                    dev.friendly_name,
                    dev.model_id.as_deref().unwrap_or("<unknown model>")
                );
                self.add_light(dev, exp).await?;
            } else if dev.expose_action() {
                log::info!(
                    "[{}] Adding switch {:?}: [{}] ({})",
                    self.name,
                    dev.ieee_address,
                    dev.friendly_name,
                    dev.model_id.as_deref().unwrap_or("<unknown model>")
                );
                if self.add_switch(dev).await?.is_none() {
                    log::debug!(
                        "[{}] Ignoring unsupported switch device {}",
                        self.name,
                        dev.friendly_name
                    );
                    self.ignore.insert(dev.friendly_name.clone());
                }
            } else {
                log::debug!(
                    "[{}] Ignoring unsupported device {}",
                    self.name,
                    dev.friendly_name
                );
                self.ignore.insert(dev.friendly_name.clone());
            }
        }

        Ok(())
    }

    async fn bridge_group_remove(&mut self, grp: &GroupRemove) -> ApiResult<()> {
        let mut lock = self.state.lock().await;
        let Some(glight_link) = self.grouped_light_from_group_id(&lock, &grp.id) else {
            return Ok(());
        };
        let Ok(glight) = lock.get::<GroupedLight>(&glight_link).cloned() else {
            return Ok(());
        };
        let link_group = glight.owner;

        let Some(topic) = self.rmap.get(&link_group) else {
            return Ok(());
        };

        lock.delete(&link_group)?;
        self.map.remove(topic);
        self.rmap.remove(&glight_link);
        self.rmap.remove(&link_group);

        log::info!("[{}] Bridge deleted group {:?}", self.name, link_group);
        drop(lock);
        Ok(())
    }

    fn grouped_light_from_group_id(
        &self,
        resources: &Resources,
        group_id: &str,
    ) -> Option<ResourceLink> {
        let Ok(group_id) = group_id.parse::<u32>() else {
            return self.map.get(group_id).copied();
        };
        for grouped_light in resources.get_resources_by_type(RType::GroupedLight) {
            let link = grouped_light.link();
            let Ok(aux) = resources.aux_get(&link) else {
                continue;
            };

            if aux.backend.as_deref() == Some(&self.name) && aux.index == Some(group_id) {
                return Some(link);
            }
        }
        None
    }

    async fn bridge_device_remove(&mut self, data: &DeviceRemoveResponse) -> ApiResult<()> {
        if let Some(rlink) = self.map.get(&data.id) {
            match rlink.rtype {
                RType::Light => {
                    let mut lock = self.state.lock().await;
                    let owner = lock.get::<Light>(rlink)?.owner;
                    log::info!("Removing device: {owner:?}");
                    lock.delete(&owner)?;
                }
                rtype => {
                    log::warn!("Cannot handle removing resource of type {rtype:?}");
                }
            }
        }

        if let Some(_rlink) = self.map.remove(&data.id) {
            self.rmap.retain(|_, v| *v != data.id);
        }

        Ok(())
    }

    #[allow(clippy::collapsible_else_if)]
    async fn bridge_group_member_change(
        &self,
        change: &GroupMemberChange,
        added: bool,
    ) -> ApiResult<()> {
        if let Some(light_link) = self.map.get(&change.device) {
            let mut lock = self.state.lock().await;
            let light = lock.get::<Light>(light_link)?.clone();

            let device_link = light.owner;
            let Some(glight_link) = self.grouped_light_from_group_id(&lock, &change.group) else {
                return Ok(());
            };
            let owner_link = lock.get::<GroupedLight>(&glight_link)?.owner;
            match owner_link.rtype {
                RType::Room => {
                    // Room uses device as children
                    let room = lock.get::<Room>(&owner_link)?;
                    let exists = room.children.contains(&device_link);

                    if added {
                        if !exists {
                            log::debug!(
                                "Adding {} to group {}",
                                light.metadata.name,
                                room.metadata.name
                            );
                            lock.update(&owner_link.rid, |room: &mut Room| {
                                room.children.insert(device_link);
                            })?;
                        }
                    } else {
                        if exists {
                            log::debug!(
                                "Removing {} from group {}",
                                light.metadata.name,
                                room.metadata.name
                            );
                            lock.update(&owner_link.rid, |room: &mut Room| {
                                room.children.remove(&device_link);
                            })?;
                        }
                    }
                }
                RType::Zone => {
                    // Zone uses light as children
                    let zone = lock.get::<Zone>(&owner_link)?;
                    let exists = zone.children.contains(light_link);

                    if added {
                        if !exists {
                            log::debug!(
                                "Adding {} to zone {}",
                                light.metadata.name,
                                zone.metadata.name
                            );
                            lock.update(&owner_link.rid, |zone: &mut Zone| {
                                zone.children.insert(*light_link);
                            })?;
                        }
                    } else {
                        if exists {
                            log::debug!(
                                "Removing {} from zone {}",
                                light.metadata.name,
                                zone.metadata.name
                            );
                            lock.update(&owner_link.rid, |zone: &mut Zone| {
                                zone.children.remove(light_link);
                            })?;
                        }
                    }
                }
                _ => {}
            }
        }

        Ok(())
    }

    async fn handle_bridge_message(&mut self, msg: Message) -> ApiResult<()> {
        #[allow(unused_variables)]
        match &msg {
            Message::BridgeInfo(obj) => { /* println!("{obj:#?}"); */ }
            Message::BridgeLogging(obj) => { /* println!("{obj:#?}"); */ }
            Message::BridgeExtensions(obj) => { /* println!("{obj:#?}"); */ }
            Message::BridgeEvent(obj) => { /* println!("{obj:#?}"); */ }
            Message::BridgeDefinitions(obj) => { /* println!("{obj:#?}"); */ }
            Message::BridgeState(obj) => { /* println!("{obj:#?}"); */ }
            Message::BridgeConverters(obj) => { /* println!("{obj:#?}"); */ }
            Message::BridgeOptions(obj) => { /* println!("{obj:#?}"); */ }
            Message::BridgePermitJoin(obj) => {}
            Message::BridgeTouchlinkScan(obj) => {}
            Message::BridgeDeviceOptions(obj) => {}
            Message::BridgeNetworkmap(obj) => {}
            Message::BridgeDeviceOtaUpdateCheck(obj) => {}
            Message::BridgeDeviceConfigureReporting(obj) => {}
            Message::BridgeConfig(obj) => {}
            Message::BridgeResponseGroupAdd(obj) => {}
            Message::BridgeResponseGroupRemove(obj) => {
                let Response::Ok { data: remove, .. } = obj else {
                    log::warn!("[{}] Error reported from z2m: {obj:?}", self.name);
                    return Ok(());
                };
                self.bridge_group_remove(remove).await?;
            }
            Message::BridgeResponseGroupRename(obj) => {}
            Message::BridgeResponseGroupOptions(obj) => {}

            Message::BridgeDevices(obj) => {
                self.bridge_devices(obj).await?;
            }

            Message::BridgeGroups(obj) => {
                /* println!("{obj:#?}"); */
                self.set_used_group_ids(obj);
                for grp in obj {
                    self.add_group(grp).await?;
                }
            }

            Message::BridgeGroupMembersAdd(change) | Message::BridgeGroupMembersRemove(change) => {
                let Response::Ok { data: change, .. } = change else {
                    log::warn!("[{}] Error reported from z2m: {change:?}", self.name);
                    return Ok(());
                };

                let added = matches!(msg, Message::BridgeGroupMembersAdd(_));
                self.bridge_group_member_change(change, added).await?;
            }

            Message::BridgeDeviceRemove(obj) => {
                let Response::Ok { data, .. } = obj else {
                    log::warn!("[{}] Error reported from z2m: {obj:?}", self.name);
                    return Ok(());
                };

                self.bridge_device_remove(data).await?;
            }

            Message::BridgeHealth(_) => {}
        }
        Ok(())
    }

    pub async fn handle_bridge_event(&mut self, pkt: tungstenite::Message) -> ApiResult<()> {
        let txt = match pkt {
            tungstenite::Message::Text(txt) => txt,
            // Keepalive frames are part of the websocket protocol. Tungstenite
            // answers pings on its own, so there is nothing to do here.
            tungstenite::Message::Ping(_) | tungstenite::Message::Pong(_) => return Ok(()),
            pkt => {
                log::error!("[{}] Received non-text message on websocket :(", self.name);
                return Err(ApiError::UnexpectedZ2mReply(pkt));
            }
        };

        let raw_msg = serde_json::from_str::<RawMessage>(&txt);

        log::trace!("[{}] Incoming z2m message: {txt}", self.name);

        let msg = raw_msg.map_err(|err| {
            log::error!(
                "[{}] Invalid websocket message: {:#?} [{}..]",
                self.name,
                err,
                &txt.chars().take(128).collect::<String>()
            );
            err
        })?;

        /* bridge messages are handled differently. everything else is a device message */
        if !msg.topic.starts_with("bridge/") {
            return self.handle_device_message(msg).await;
        }

        match serde_json::from_str(&txt) {
            Ok(bridge_msg) => self.handle_bridge_message(bridge_msg).await,
            Err(err) => {
                match msg.topic.as_str() {
                    topic @ ("bridge/devices" | "bridge/groups") => {
                        log::error!(
                            "[{}] Failed to parse critical z2m bridge message on [{}]:",
                            self.name,
                            topic,
                        );
                        log::error!("[{}] {}", self.name, serde_json::to_string(&msg.payload)?);
                        Err(err)?
                    }
                    topic => {
                        log::error!(
                            "[{}] Failed to parse (non-critical) z2m bridge message on [{}]: {:?}",
                            self.name,
                            topic,
                            err
                        );
                        log::error!("{}", serde_json::to_string(&msg.payload)?);

                        /* Suppress this non-critical error, to avoid breaking the event loop */
                        Ok(())
                    }
                }
            }
        }
    }
}
