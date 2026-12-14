//! Prueba end-to-end con red real (iroh + relays públicos): dos usuarios de Social en el mismo proceso.
//! Requiere salida a internet; se omite si el transporte no puede abrirse.

use std::time::{Duration, Instant};

use nexus_core::*;
use nexus_db::Db;
use nexus_services::Services;
use nexus_transport::IrohTransport;
use tokio::sync::mpsc;

const PASSPHRASE: &str = "contraseña-social-123";

async fn real_user(name: &str) -> Services {
    let dir = std::env::temp_dir().join(format!("nexus-social-iroh-{}", new_id()));
    let s = Services::with_data_dir(Db::connect_memory().await.unwrap(), &dir);
    s.social.setup(name, PASSPHRASE).await.unwrap();
    let secret = s.social.node_secret().await.unwrap();
    let (tx, mut rx) = mpsc::channel(256);
    let transport = IrohTransport::bind(IrohTransport::secret_from_bytes(&secret), tx)
        .await
        .unwrap();
    s.social.attach_transport(transport);
    let consumer = s.clone();
    tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            let _ = consumer.social.handle_inbound(&msg.from, &msg.bytes).await;
        }
    });
    s
}

async fn wait_for<T, F, Fut>(mut check: F) -> Option<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Option<T>>,
{
    let deadline = Instant::now() + Duration::from_secs(120);
    while Instant::now() < deadline {
        if let Some(v) = check().await {
            return Some(v);
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    None
}

#[tokio::test]
async fn message_travels_over_real_p2p_network() {
    let alice = real_user("Alicia").await;
    let bob = real_user("Bob").await;

    let code = alice.social.create_invite().await.unwrap();
    bob.social.accept_invite(&code).await.unwrap();

    let alice_id = alice.social.status().await.unwrap().node_id.unwrap();
    let dm = format!("dm:{alice_id}");
    bob.social
        .send_text(&dm, "hola por red real")
        .await
        .unwrap();

    let bob_id = bob.social.status().await.unwrap().node_id.unwrap();
    let received = wait_for(|| {
        let alice = alice.clone();
        let bob = bob.clone();
        let bob_id = bob_id.clone();
        async move {
            let _ = bob.social.sync_now().await;
            alice
                .social
                .list_messages(&format!("dm:{bob_id}"), 20)
                .await
                .ok()?
                .into_iter()
                .find(|m| matches!(&m.payload, SocialPayload::Text { text } if text == "hola por red real"))
        }
    })
    .await;

    assert!(
        received.is_some(),
        "el mensaje no llegó por la red P2P a tiempo"
    );
    let delivered = wait_for(|| {
        let bob = bob.clone();
        let dm = dm.clone();
        async move {
            let m = bob.social.list_messages(&dm, 20).await.ok()?;
            m.into_iter().find(|m| m.status == "delivered")
        }
    })
    .await;
    assert!(
        delivered.is_some(),
        "el emisor no recibió el acuse de entrega"
    );
}
