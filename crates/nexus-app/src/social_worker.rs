//! Worker del módulo Social: arranca el transporte P2P cuando hay identidad y bóveda desbloqueada,
//! procesa lo recibido y reintenta la cola de salida. No se ejecuta sin identidad creada.

use std::sync::Arc;
use std::time::Duration;

use nexus_transport::IrohTransport;
use tokio::sync::mpsc;

use crate::context::AppContext;

const TICK: Duration = Duration::from_secs(5);
const FLUSH_EVERY_TICKS: u64 = 3;

pub fn spawn(ctx: AppContext) {
    tokio::spawn(async move {
        let mut bound: Option<(String, Arc<IrohTransport>)> = None;
        let mut ticks: u64 = 0;
        let mut interval = tokio::time::interval(TICK);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            ticks += 1;
            ensure_transport(&ctx, &mut bound).await;
            if ticks.is_multiple_of(FLUSH_EVERY_TICKS) {
                if let Err(e) = ctx.services.social.flush_all().await {
                    tracing::debug!("cola social: {e}");
                }
            }
        }
    });
}

async fn ensure_transport(ctx: &AppContext, bound: &mut Option<(String, Arc<IrohTransport>)>) {
    let Ok(status) = ctx.services.social.status().await else {
        return;
    };
    let (true, true, Some(node_id)) = (status.initialized, status.unlocked, status.node_id) else {
        return;
    };
    if bound.as_ref().is_some_and(|(id, _)| *id == node_id) {
        return;
    }
    let Ok(secret) = ctx.services.social.node_secret().await else {
        return;
    };
    let (tx, mut rx) = mpsc::channel(256);
    let transport = match IrohTransport::bind(IrohTransport::secret_from_bytes(&secret), tx).await {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!("no se pudo abrir el transporte social: {e}");
            return;
        }
    };
    if let Some((_, old)) = bound.take() {
        old.close().await;
    }
    ctx.services.social.attach_transport(transport.clone());
    *bound = Some((node_id, transport));

    let social = ctx.services.social.clone();
    let events = ctx.clone();
    tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            match social.handle_inbound(&msg.from, &msg.bytes).await {
                Ok(()) => events.data_changed("social"),
                Err(e) => tracing::debug!("mensaje social no procesado: {e}"),
            }
        }
    });
}
