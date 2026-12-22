//! Prueba de red real: dos nodos iroh en el mismo proceso, uno envía bytes al otro por su id.

use std::sync::Arc;
use std::time::Duration;

use nexus_transport::{node_id_from_secret, Inbound, IrohTransport, Transport};
use tokio::sync::mpsc;

#[tokio::test]
async fn bytes_travel_between_two_nodes_by_identity() {
    let secret_a = [11u8; 32];
    let secret_b = [22u8; 32];
    let id_b = node_id_from_secret(&secret_b);

    let (tx_a, _rx_a) = mpsc::channel::<Inbound>(16);
    let (tx_b, mut rx_b) = mpsc::channel::<Inbound>(16);
    let a: Arc<IrohTransport> =
        IrohTransport::bind(IrohTransport::secret_from_bytes(&secret_a), tx_a)
            .await
            .unwrap();
    let b: Arc<IrohTransport> =
        IrohTransport::bind(IrohTransport::secret_from_bytes(&secret_b), tx_b)
            .await
            .unwrap();
    assert_eq!(b.local_id(), id_b);
    tokio::time::timeout(Duration::from_secs(60), async {
        while !b.is_online() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("el nodo no llegó a estar online");

    let payload = b"cifrado-de-prueba".to_vec();
    tokio::time::timeout(Duration::from_secs(60), a.send(&id_b, payload.clone()))
        .await
        .expect("el envío no terminó a tiempo")
        .unwrap();
    let got = tokio::time::timeout(Duration::from_secs(60), rx_b.recv())
        .await
        .expect("no llegó el mensaje")
        .unwrap();
    assert_eq!(got.from, a.local_id());
    assert_eq!(got.bytes, payload);

    a.close().await;
    b.close().await;
}
