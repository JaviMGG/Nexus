//! Transporte P2P del módulo Social.
//!
//! Solo mueve bytes opacos entre identidades. No sabe nada de cifrado ni de chats:
//! el contenido ya llega cifrado desde `nexus-e2ee`. Dos implementaciones:
//! - [`IrohTransport`]: conexiones QUIC directas entre NEXUS (iroh, relays públicos gratuitos).
//! - [`MemoryNetwork`]: red en memoria para tests, con nodos que pueden estar offline.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use iroh::endpoint::presets;
use iroh::{Endpoint, EndpointId, SecretKey};
use thiserror::Error;
use tokio::sync::mpsc;

pub const ALPN: &[u8] = b"nexus-social/1";
/// Tamaño máximo de un mensaje de transporte (archivos de hasta 25 MB en base64 + cabeceras).
pub const MAX_FRAME_BYTES: usize = 40 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum TransportError {
    #[error("el contacto no está disponible ahora mismo")]
    Unreachable,
    #[error("identidad de transporte inválida")]
    InvalidPeer,
    #[error("error de red: {0}")]
    Network(String),
}

#[derive(Debug, Clone)]
pub struct Inbound {
    pub from: String,
    pub bytes: Vec<u8>,
}

#[async_trait]
pub trait Transport: Send + Sync {
    /// Identidad de transporte de este nodo (EndpointId en iroh).
    fn local_id(&self) -> String;
    async fn send(&self, to: &str, bytes: Vec<u8>) -> Result<(), TransportError>;
    /// Si el nodo ya está alcanzable desde la red (relay conectado). Por defecto, sí.
    fn is_online(&self) -> bool {
        true
    }
}

pub struct IrohTransport {
    endpoint: Endpoint,
    connections: Mutex<HashMap<String, iroh::endpoint::Connection>>,
    online: Arc<AtomicBool>,
}

impl IrohTransport {
    /// Crea el endpoint con la clave persistente del nodo y arranca el bucle de aceptación.
    /// Cada mensaje recibido se entrega por `inbound`.
    pub async fn bind(
        secret: SecretKey,
        inbound: mpsc::Sender<Inbound>,
    ) -> Result<Arc<Self>, TransportError> {
        let endpoint = Endpoint::builder(presets::N0)
            .secret_key(secret)
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .map_err(|e| TransportError::Network(e.to_string()))?;
        let online = Arc::new(AtomicBool::new(false));
        let transport = Arc::new(Self {
            endpoint: endpoint.clone(),
            connections: Mutex::new(HashMap::new()),
            online: online.clone(),
        });
        let watcher = endpoint.clone();
        tokio::spawn(async move {
            watcher.online().await;
            online.store(true, Ordering::Relaxed);
        });
        tokio::spawn(accept_loop(endpoint, inbound));
        Ok(transport)
    }

    pub fn secret_from_bytes(bytes: &[u8; 32]) -> SecretKey {
        SecretKey::from_bytes(bytes)
    }

    pub async fn close(&self) {
        self.endpoint.close().await;
    }

    async fn connection(&self, to: &str) -> Result<iroh::endpoint::Connection, TransportError> {
        if let Some(conn) = self.connections.lock().unwrap().get(to).cloned() {
            if conn.close_reason().is_none() {
                return Ok(conn);
            }
        }
        let id = EndpointId::from_str(to).map_err(|_| TransportError::InvalidPeer)?;
        let conn = self
            .endpoint
            .connect(id, ALPN)
            .await
            .map_err(|_| TransportError::Unreachable)?;
        self.connections
            .lock()
            .unwrap()
            .insert(to.to_string(), conn.clone());
        Ok(conn)
    }
}

#[async_trait]
impl Transport for IrohTransport {
    fn local_id(&self) -> String {
        self.endpoint.id().to_string()
    }

    fn is_online(&self) -> bool {
        self.online.load(Ordering::Relaxed)
    }

    async fn send(&self, to: &str, bytes: Vec<u8>) -> Result<(), TransportError> {
        if bytes.len() > MAX_FRAME_BYTES {
            return Err(TransportError::Network("mensaje demasiado grande".into()));
        }
        let conn = self.connection(to).await?;
        let (mut tx, _rx) = conn
            .open_bi()
            .await
            .map_err(|e| TransportError::Network(e.to_string()))?;
        tx.write_all(&(bytes.len() as u32).to_be_bytes())
            .await
            .map_err(|e| TransportError::Network(e.to_string()))?;
        tx.write_all(&bytes)
            .await
            .map_err(|e| TransportError::Network(e.to_string()))?;
        tx.finish()
            .map_err(|e| TransportError::Network(e.to_string()))?;
        Ok(())
    }
}

async fn accept_loop(endpoint: Endpoint, inbound: mpsc::Sender<Inbound>) {
    while let Some(incoming) = endpoint.accept().await {
        let inbound = inbound.clone();
        tokio::spawn(async move {
            let Ok(accepting) = incoming.accept() else {
                return;
            };
            let Ok(conn) = accepting.await else { return };
            let from = conn.remote_id().to_string();
            loop {
                let Ok((_tx, mut rx)) = conn.accept_bi().await else {
                    break;
                };
                let from = from.clone();
                let inbound = inbound.clone();
                tokio::spawn(async move {
                    let Ok(bytes) = rx.read_to_end(MAX_FRAME_BYTES).await else {
                        return;
                    };
                    if let Some(bytes) = unframe(&bytes) {
                        let _ = inbound.send(Inbound { from, bytes }).await;
                    }
                });
            }
        });
    }
}

fn unframe(bytes: &[u8]) -> Option<Vec<u8>> {
    let len = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    let body = bytes.get(4..)?;
    (body.len() == len).then(|| body.to_vec())
}

/// Identidad de transporte (EndpointId) derivada de la clave secreta del nodo.
pub fn node_id_from_secret(secret: &[u8; 32]) -> String {
    SecretKey::from_bytes(secret).public().to_string()
}

/// Red en memoria para tests: nodos identificados por texto, con conmutación online/offline.
#[derive(Default)]
pub struct MemoryNetwork {
    nodes: Mutex<HashMap<String, Node>>,
}

struct Node {
    tx: mpsc::UnboundedSender<Inbound>,
    online: bool,
}

pub struct MemoryTransport {
    id: String,
    net: Arc<MemoryNetwork>,
}

impl MemoryNetwork {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn join(self: &Arc<Self>, id: &str) -> (MemoryTransport, mpsc::UnboundedReceiver<Inbound>) {
        let (tx, rx) = mpsc::unbounded_channel();
        self.nodes
            .lock()
            .unwrap()
            .insert(id.to_string(), Node { tx, online: true });
        (
            MemoryTransport {
                id: id.to_string(),
                net: self.clone(),
            },
            rx,
        )
    }

    pub fn set_online(&self, id: &str, online: bool) {
        if let Some(node) = self.nodes.lock().unwrap().get_mut(id) {
            node.online = online;
        }
    }
}

#[async_trait]
impl Transport for MemoryTransport {
    fn local_id(&self) -> String {
        self.id.clone()
    }

    async fn send(&self, to: &str, bytes: Vec<u8>) -> Result<(), TransportError> {
        let nodes = self.net.nodes.lock().unwrap();
        let me = nodes.get(&self.id).ok_or(TransportError::Unreachable)?;
        if !me.online {
            return Err(TransportError::Unreachable);
        }
        let peer = nodes.get(to).ok_or(TransportError::Unreachable)?;
        if !peer.online {
            return Err(TransportError::Unreachable);
        }
        peer.tx
            .send(Inbound {
                from: self.id.clone(),
                bytes,
            })
            .map_err(|_| TransportError::Unreachable)
    }
}
