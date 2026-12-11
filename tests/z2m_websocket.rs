use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use bifrost::backend::z2m::Z2mBackend;
use bifrost::config::AppConfig;
use bifrost::model::state::State;
use bifrost::resource::Resources;
use futures::{SinkExt, StreamExt};
use hue::version::SwVersion;
use serde_json::json;
use svc::traits::Service;
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use tokio::time::timeout;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message;

const TIMEOUT: Duration = Duration::from_secs(2);

/// `Zigbee2MQTT` sends websocket pings as keepalive. They must be answered, and
/// must not make the backend drop the connection.
#[tokio::test]
async fn websocket_ping_keeps_connection() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();

    let config: AppConfig = serde_json::from_value(json!({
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
        "z2m": {"test": {"url": format!("ws://{address}/api")}},
        "bifrost": {"state_file": "state.yaml", "cert_file": "cert.pem"}
    }))
    .unwrap();

    let server = config.z2m.servers["test"].clone();
    let resources = Resources::new(SwVersion::default(), State::new());
    let mut backend = Z2mBackend::new(
        "test".to_string(),
        server,
        Arc::new(config),
        Arc::new(Mutex::new(resources)),
    )
    .unwrap();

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
