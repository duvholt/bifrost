use std::time::Duration;

use futures::future::OptionFuture;
use futures::{SinkExt, StreamExt};
use hue::zigbee::{HueZigbeeUpdate, ZigbeeMessage};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::time::{Instant, Interval, MissedTickBehavior, interval_at, sleep_until, timeout};
use tokio_tungstenite::tungstenite::{Bytes, Message, Utf8Bytes};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use z2m::api::{DeviceRead, DeviceRemove, GroupAdd, GroupMemberChange, GroupRemove, PermitJoin};
use z2m::request::Z2mPayload;
use z2m::update::DeviceUpdate;
use z2m::{api::RawMessage, request::Z2mRequest};

use crate::backend::z2m::zclcommand::hue_zclcommand;
use crate::error::{ApiError, ApiResult};

const PING_INTERVAL: Duration = Duration::from_secs(30);
const PONG_TIMEOUT: Duration = Duration::from_secs(10);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

async fn send_frame<S: AsyncRead + AsyncWrite + Unpin>(
    socket: &mut WebSocketStream<S>,
    frame: Message,
) -> ApiResult<()> {
    timeout(WRITE_TIMEOUT, socket.send(frame))
        .await
        .map_err(|_| ApiError::Z2mWriteTimeout)??;
    Ok(())
}

pub struct Z2mWebSocket {
    pub name: String,
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    heartbeat: Interval,
    ping_id: u64,
    pong_deadline: Option<Instant>,
}

impl Z2mWebSocket {
    pub fn new(name: String, socket: WebSocketStream<MaybeTlsStream<TcpStream>>) -> Self {
        let mut heartbeat = interval_at(Instant::now() + PING_INTERVAL, PING_INTERVAL);
        heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Self {
            name,
            socket,
            heartbeat,
            ping_id: 0,
            pong_deadline: None,
        }
    }

    pub(super) async fn recv(&mut self) -> ApiResult<Utf8Bytes> {
        loop {
            let frame = tokio::select! {
                _ = self.heartbeat.tick(), if self.pong_deadline.is_none() => {
                    self.send_ping().await?;
                    continue;
                }
                Some(()) = OptionFuture::from(self.pong_deadline.map(sleep_until)) => {
                    return Err(ApiError::Z2mHeartbeatTimeout);
                }
                frame = self.socket.next() => frame.ok_or(ApiError::UnexpectedZ2mEof)??,
            };

            match frame {
                Message::Text(text) => return Ok(text),
                // Keepalive frames are part of the websocket protocol. Tungstenite
                // answers pings on its own, so there is nothing to do here.
                Message::Ping(_) => {}
                Message::Pong(payload) => {
                    if payload.as_ref() == self.ping_id.to_be_bytes() {
                        self.pong_deadline = None;
                    }
                }
                other @ (Message::Binary(_) | Message::Close(_) | Message::Frame(_)) => {
                    return Err(ApiError::UnexpectedZ2mReply(other));
                }
            }
        }
    }

    async fn send_ping(&mut self) -> ApiResult<()> {
        self.ping_id += 1;
        let payload = Bytes::copy_from_slice(&self.ping_id.to_be_bytes());

        self.pong_deadline = Some(Instant::now() + PONG_TIMEOUT);
        send_frame(&mut self.socket, Message::Ping(payload)).await
    }

    pub async fn send(&mut self, topic: &str, payload: &Z2mRequest<'_>) -> ApiResult<()> {
        /* let Some(link) = self.map.get(topic) else { */
        /*     log::trace!( */
        /*         "[{}] Topic [{topic}] unknown on this z2m connection", */
        /*         self.name */
        /*     ); */
        /*     return Ok(()); */
        /* }; */

        /* log::trace!( */
        /*     "[{}] Topic [{topic}] known as {link:?} on this z2m connection, sending event..", */
        /*     self.name */
        /* ); */

        let api_req = match &payload {
            Z2mRequest::GroupAdd(value) => RawMessage {
                topic: "bridge/request/group/add".into(),
                payload: serde_json::to_value(value)?,
            },
            Z2mRequest::GroupRemove(value) => RawMessage {
                topic: "bridge/request/group/remove".into(),
                payload: serde_json::to_value(value)?,
            },
            Z2mRequest::GroupMemberAdd(value) => RawMessage {
                topic: "bridge/request/group/members/add".into(),
                payload: serde_json::to_value(value)?,
            },
            Z2mRequest::GroupMemberRemove(value) => RawMessage {
                topic: "bridge/request/group/members/remove".into(),
                payload: serde_json::to_value(value)?,
            },
            Z2mRequest::PermitJoin(value) => RawMessage {
                topic: "bridge/request/permit_join".into(),
                payload: serde_json::to_value(value)?,
            },
            Z2mRequest::DeviceRemove(dev) => RawMessage {
                topic: "bridge/request/device/remove".into(),
                payload: serde_json::to_value(dev)?,
            },
            Z2mRequest::DeviceRead(read) => RawMessage {
                topic: format!("{topic}/get"),
                payload: serde_json::to_value(read)?,
            },
            _ => RawMessage {
                topic: format!("{topic}/set"),
                payload: serde_json::to_value(payload)?,
            },
        };

        let json = serde_json::to_string(&api_req)?;
        if matches!(payload, Z2mRequest::EntertainmentFrame(_)) {
            log::trace!("[{}] Entertainment: {json}", self.name);
        } else {
            log::debug!("[{}] Sending {json}", self.name);
        }

        send_frame(&mut self.socket, Message::text(json)).await
    }

    pub async fn send_scene_store(&mut self, topic: &str, name: &str, id: u32) -> ApiResult<()> {
        let z2mreq = Z2mRequest::SceneStore { name, id };

        self.send(topic, &z2mreq).await
    }

    pub async fn send_scene_recall(&mut self, topic: &str, index: u32) -> ApiResult<()> {
        let z2mreq = Z2mRequest::SceneRecall(index);

        self.send(topic, &z2mreq).await
    }

    pub async fn send_scene_remove(&mut self, topic: &str, index: u32) -> ApiResult<()> {
        let z2mreq = Z2mRequest::SceneRemove(index);

        self.send(topic, &z2mreq).await
    }

    pub async fn send_update(&mut self, topic: &str, payload: &DeviceUpdate) -> ApiResult<()> {
        let z2mreq = Z2mRequest::Update(payload);

        self.send(topic, &z2mreq).await
    }

    pub async fn send_read(&mut self, topic: &str, payload: &DeviceRead) -> ApiResult<()> {
        let z2mreq = Z2mRequest::DeviceRead(payload);

        self.send(topic, &z2mreq).await
    }

    pub async fn send_group_add(&mut self, group_id: u32, friendly_name: String) -> ApiResult<()> {
        let z2mreq = Z2mRequest::GroupAdd(GroupAdd {
            id: Some(group_id),
            friendly_name,
        });

        self.send("", &z2mreq).await
    }

    pub async fn send_group_remove(&mut self, id: String) -> ApiResult<()> {
        let z2mreq = Z2mRequest::GroupRemove(GroupRemove { id, force: false });

        self.send("", &z2mreq).await
    }

    pub async fn send_group_member_add(
        &mut self,
        topic: &str,
        friendly_name: &str,
    ) -> ApiResult<()> {
        let change = GroupMemberChange {
            device: friendly_name.to_string(),
            group: topic.to_string(),
            endpoint: None,
            skip_disable_reporting: None,
        };
        let z2mreq = Z2mRequest::GroupMemberAdd(change);

        self.send(topic, &z2mreq).await
    }

    pub async fn send_group_member_remove(
        &mut self,
        topic: &str,
        friendly_name: &str,
    ) -> ApiResult<()> {
        let change = GroupMemberChange {
            device: friendly_name.to_string(),
            group: topic.to_string(),
            endpoint: None,
            skip_disable_reporting: None,
        };
        let z2mreq = Z2mRequest::GroupMemberRemove(change);

        self.send(topic, &z2mreq).await
    }

    pub async fn send_zigbee_message(&mut self, topic: &str, msg: &ZigbeeMessage) -> ApiResult<()> {
        let z2mreq = Z2mRequest::Raw(hue_zclcommand(msg));
        self.send(topic, &z2mreq).await
    }

    pub async fn send_entertainment_frame(
        &mut self,
        topic: &str,
        msg: &ZigbeeMessage,
    ) -> ApiResult<()> {
        let z2mreq = Z2mRequest::EntertainmentFrame(hue_zclcommand(msg));
        self.send(topic, &z2mreq).await
    }

    pub async fn send_hue_effects(&mut self, topic: &str, hz: HueZigbeeUpdate) -> ApiResult<()> {
        let data = hz.to_vec()?;
        log::debug!("Sending hue-specific frame: {}", hex::encode(&data));

        let z2mreq = Z2mRequest::Command {
            cluster: 0xFC03,
            command: 0,
            payload: Z2mPayload { data },
        };

        self.send(topic, &z2mreq).await
    }

    pub async fn send_permit_join(&mut self, time: u32, device: Option<String>) -> ApiResult<()> {
        let z2mreq = Z2mRequest::PermitJoin(PermitJoin { time, device });

        self.send("", &z2mreq).await
    }

    pub async fn send_device_remove(&mut self, id: String) -> ApiResult<()> {
        let z2mreq = Z2mRequest::DeviceRemove(DeviceRemove { id });

        self.send("", &z2mreq).await
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::duplex;
    use tokio_tungstenite::tungstenite::protocol::Role;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn blocked_write_times_out() {
        // The peer stays open but cannot buffer a complete frame.
        let (client, _peer) = duplex(1);
        let mut socket = WebSocketStream::from_raw_socket(client, Role::Client, None).await;
        let write = send_frame(&mut socket, Message::text("test"));
        let result = timeout(WRITE_TIMEOUT * 2, write)
            .await
            .expect("write remained blocked past its deadline");
        assert!(matches!(result, Err(ApiError::Z2mWriteTimeout)));
    }
}
