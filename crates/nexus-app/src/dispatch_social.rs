//! Comandos del módulo Social (mensajería E2E P2P). Todo el contenido se cifra antes de salir.

use nexus_core::{NexusError, Result};
use serde_json::{json, Value};

use crate::context::AppContext;
use crate::dispatch::{arg, ok, opt_arg};

pub async fn dispatch(ctx: &AppContext, command: &str, payload: Value) -> Result<Value> {
    let l = &ctx.services.social;
    match command {
        "status" => ok(l.status().await?),
        "setup" => {
            let status = l.setup(&arg::<String>(&payload, "name")?).await?;
            ctx.data_changed("social");
            ok(status)
        }
        "invite" => ok(json!({ "code": l.create_invite().await? })),
        "accept" => {
            let contact = l.accept_invite(&arg::<String>(&payload, "code")?).await?;
            ctx.data_changed("social");
            ok(contact)
        }
        "contacts" => ok(l.list_contacts().await?),
        "conversations" => ok(l.list_conversations().await?),
        "conversation" => ok(l.get_conversation(&arg::<String>(&payload, "id")?).await?),
        "messages" => {
            let limit = opt_arg::<i64>(&payload, "limit")?.unwrap_or(200);
            ok(
                l.list_messages(&arg::<String>(&payload, "conversation_id")?, limit)
                    .await?,
            )
        }
        "send_text" => {
            let message = l
                .send_text(
                    &arg::<String>(&payload, "conversation_id")?,
                    &arg::<String>(&payload, "text")?,
                )
                .await?;
            ctx.data_changed("social");
            ok(message)
        }
        "send_file" => {
            let message = l
                .send_file(
                    &arg::<String>(&payload, "conversation_id")?,
                    &arg::<String>(&payload, "file_id")?,
                )
                .await?;
            ctx.data_changed("social");
            ok(message)
        }
        "send_item" => {
            let message = l
                .send_item(
                    &arg::<String>(&payload, "conversation_id")?,
                    &arg::<String>(&payload, "item_kind")?,
                    &arg::<String>(&payload, "ref_id")?,
                )
                .await?;
            ctx.data_changed("social");
            ok(message)
        }
        "import_item" => {
            let imported = l
                .import_item(&arg::<String>(&payload, "message_id")?)
                .await?;
            if let Some(kind) = imported.get("kind").and_then(Value::as_str) {
                ctx.data_changed(kind);
            }
            ok(imported)
        }
        "create_group" => {
            let conversation = l
                .create_group(
                    &arg::<String>(&payload, "name")?,
                    &arg::<Vec<String>>(&payload, "member_ids")?,
                )
                .await?;
            ctx.data_changed("social");
            ok(conversation)
        }
        "add_member" => {
            let conversation = l
                .add_member(
                    &arg::<String>(&payload, "conversation_id")?,
                    &arg::<String>(&payload, "peer_id")?,
                )
                .await?;
            ctx.data_changed("social");
            ok(conversation)
        }
        "leave_group" => {
            l.leave_group(&arg::<String>(&payload, "conversation_id")?)
                .await?;
            ctx.data_changed("social");
            ok(json!({ "left": true }))
        }
        "sync" => {
            l.sync_now().await?;
            ctx.data_changed("social");
            ok(json!({ "synced": true }))
        }
        other => Err(NexusError::NotFound(format!(
            "comando desconocido: social.{other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch::dispatch;

    #[tokio::test]
    async fn social_no_pide_contraseña_ni_se_bloquea() {
        let dir = std::env::temp_dir().join(format!("nexus-social-{}", nexus_core::new_id()));
        let ctx = AppContext::new(dir.clone()).await.unwrap();

        assert!(dispatch(&ctx, "social.setup", json!({ "name": "" }))
            .await
            .is_err());
        let status = dispatch(&ctx, "social.setup", json!({ "name": "Ana" }))
            .await
            .unwrap();
        assert_eq!(status["initialized"], true);
        assert!(status.get("unlocked").is_none());
        dispatch(&ctx, "social.status", json!({})).await.unwrap();
        dispatch(&ctx, "social.conversations", json!({}))
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}
