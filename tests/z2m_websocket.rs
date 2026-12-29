use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use bifrost::backend::z2m::Z2mBackend;
use bifrost::config::AppConfig;
use bifrost::error::ApiError;
use bifrost::model::state::State;
use bifrost::resource::Resources;
use bifrost_api::backend::BackendRequest;
use futures::{SinkExt, StreamExt};
use hue::api::{GroupedLight, GroupedLightUpdate, On};
use hue::version::SwVersion;
use serde_json::{Value, json};
use svc::traits::Service;
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream, copy_bidirectional, duplex};
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use tokio::time::{self, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::Role;
use tokio_tungstenite::{WebSocketStream, accept_async};

const TIMEOUT: Duration = Duration::from_secs(2);

async fn setup_backend() -> (TcpListener, Z2mBackend, Arc<Mutex<Resources>>) {
    let z2m_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let z2m_address = z2m_listener.local_addr().unwrap();

    let bifrost_config: AppConfig = serde_json::from_value(json!({
        "bridge": {
            "name": "Bifrost integration test",
            "mac": "11:22:33:44:55:66",
            "ipaddress": "127.0.0.1",
            "http_port": 0,
            "https_port": 0,
            "entm_port": 0,
            "entm_cookie_exchange": true,
            "netmask": "255.0.0.0",
            "gateway": "127.0.0.1",
            "timezone": "Etc/UTC"
        },
        "z2m": {"test": {"url": format!("ws://{z2m_address}/api")}},
        "bifrost": {"state_file": "state.yaml", "cert_file": "cert.pem"}
    }))
    .unwrap();

    let z2m_server = bifrost_config.z2m.servers["test"].clone();
    let bifrost_resources = Resources::new(SwVersion::default(), State::new());
    let bifrost_resources = Arc::new(Mutex::new(bifrost_resources));
    let bifrost_backend = Z2mBackend::new(
        "test".to_string(),
        z2m_server,
        Arc::new(bifrost_config),
        bifrost_resources.clone(),
    )
    .unwrap();

    (z2m_listener, bifrost_backend, bifrost_resources)
}

/// `Zigbee2MQTT` sends websocket pings as keepalive. They must be answered, and
/// must not make the backend drop the connection.
#[tokio::test]
async fn websocket_ping_keeps_connection() {
    let (listener, mut backend, _) = setup_backend().await;
    let backend = tokio::spawn(async move { backend.run().await });

    let (socket, _) = timeout(TIMEOUT, listener.accept()).await.unwrap().unwrap();
    let mut socket = accept_async(socket).await.unwrap();

    // The second ping proves that the connection survived the first one
    for payload in ["", "keepalive"] {
        socket.send(Message::Ping(payload.into())).await.unwrap();
        let reply = timeout(TIMEOUT, socket.next()).await.unwrap();
        assert_eq!(reply.unwrap().unwrap(), Message::Pong(payload.into()));
    }

    assert!(!backend.is_finished());
    backend.abort();
}

async fn advance_clock(seconds: u64) {
    time::pause();
    time::advance(Duration::from_secs(seconds)).await;
    time::resume();
}

async fn next_frame<S: AsyncRead + AsyncWrite + Unpin>(socket: &mut WebSocketStream<S>) -> Message {
    timeout(TIMEOUT, socket.next())
        .await
        .expect("timed out waiting for a WebSocket frame")
        .expect("Bifrost disconnected")
        .unwrap()
}

async fn wait_for_bifrost(socket: &mut WebSocketStream<DuplexStream>) {
    socket.send(Message::Ping("ready".into())).await.unwrap();
    assert_eq!(next_frame(socket).await, Message::Pong("ready".into()));
}

#[tokio::test]
async fn websocket_detects_stalled_z2m_connection() {
    let (z2m_listener, mut bifrost_backend, bifrost_resources) = setup_backend().await;
    let bifrost_task = tokio::spawn(async move { bifrost_backend.run().await });

    let (mut proxy_to_bifrost, _) = timeout(TIMEOUT, z2m_listener.accept())
        .await
        .unwrap()
        .unwrap();
    let (mut proxy_to_z2m, z2m_stream) = duplex(4096);

    // Simulate a stalled connection after receiving OFF
    tokio::select! {
        result = copy_bidirectional(&mut proxy_to_bifrost, &mut proxy_to_z2m) => {
            panic!("Z2M proxy stopped before OFF arrived: {result:?}");
        }
        () = receive_off(z2m_stream, &bifrost_resources) => {}
    };

    // Send another command after connection stalled
    let mut proxy_to_bifrost_ws =
        WebSocketStream::from_raw_socket(proxy_to_bifrost, Role::Server, None).await;
    set_bedroom(&bifrost_resources, true).await;
    assert_bedroom_command(next_frame(&mut proxy_to_bifrost_ws).await, "ON");

    // Wait for client ping
    advance_clock(30).await;
    assert!(next_frame(&mut proxy_to_bifrost_ws).await.is_ping());
    assert!(!bifrost_task.is_finished());

    // Leave the automatic Pong queued on the stalled proxy.
    advance_clock(10).await;
    let result = timeout(TIMEOUT, bifrost_task)
        .await
        .expect("Bifrost did not detect the stalled Z2M proxy")
        .unwrap();
    assert!(matches!(result, Err(ApiError::Z2mHeartbeatTimeout)));
}

async fn receive_off(z2m_stream: DuplexStream, bifrost_resources: &Mutex<Resources>) {
    let mut z2m_socket = timeout(TIMEOUT, accept_async(z2m_stream))
        .await
        .unwrap()
        .unwrap();
    let groups = json!({
        "topic": "bridge/groups",
        "payload": [{"id": 1, "friendly_name": "bedroom", "members": [], "scenes": []}]
    });
    z2m_socket
        .send(Message::text(groups.to_string()))
        .await
        .unwrap();

    // Wait for Bifrost to process the group before sending OFF
    wait_for_bifrost(&mut z2m_socket).await;

    advance_clock(30).await;
    assert!(next_frame(&mut z2m_socket).await.is_ping());
    wait_for_bifrost(&mut z2m_socket).await;

    set_bedroom(bifrost_resources, false).await;
    assert_bedroom_command(next_frame(&mut z2m_socket).await, "OFF");
}

async fn set_bedroom(bifrost_resources: &Mutex<Resources>, on: bool) {
    let group = GroupedLight::resource_link("test", 1);
    let update = GroupedLightUpdate::new().with_on(On::new(on));
    bifrost_resources
        .lock()
        .await
        .backend_request(BackendRequest::GroupedLightUpdate(group, update))
        .unwrap();
}

fn assert_bedroom_command(frame: Message, state: &str) {
    let command: Value = serde_json::from_slice(&frame.into_data()).unwrap();
    assert_eq!(command["topic"], "bedroom/set");
    assert_eq!(command["payload"]["state"], state);
}
