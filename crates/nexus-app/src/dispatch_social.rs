//! Comandos del módulo Social (mensajería E2E P2P). Todo el contenido se cifra antes de salir.

use nexus_core::{NexusError, Result};
use serde_json::{json, Value};

use crate::context::AppContext;
use crate::dispatch::{arg, ok, opt_arg};

const SOCIAL_ENTRY: &str = "Social";

async fn saved_passphrase(ctx: &AppContext) -> Result<Option<String>> {
    let vault = &ctx.services.vault;
    if !vault.status().await?.unlocked {
        return Ok(None);
    }
    let Some(entry) = vault
        .list()
        .await?
        .into_iter()
        .find(|e| e.title == SOCIAL_ENTRY)
    else {
        return Ok(None);
    };
    Ok(Some(vault.get(&entry.id).await?.password))
}

pub(crate) async fn sync_saved(ctx: &AppContext, current: &str) -> Result<()> {
    if let Some(saved) = saved_passphrase(ctx).await? {
        if saved != current {
            ctx.services.social.change_passphrase(&saved).await?;
        }
    }
    Ok(())
}

pub async fn dispatch(ctx: &AppContext, command: &str, payload: Value) -> Result<Value> {
    let l = &ctx.services.social;
    match command {
        "status" => ok(l.status().await?),
        "setup" => {
            let name = arg::<String>(&payload, "name")?;
            let passphrase = arg::<String>(&payload, "passphrase")?;
            let vault = &ctx.services.vault;
            let vs = vault.status().await?;
            if !vs.initialized {
                vault
                    .setup(&arg::<String>(&payload, "vault_master")?)
                    .await?;
                ctx.data_changed("vault");
            } else if !vs.unlocked {
                return Err(NexusError::VaultLocked(
                    "desbloquea Contraseñas para guardar la contraseña de Social".into(),
                ));
            }
            let status = l.setup(&name, &passphrase).await?;
            vault
                .create(
                    nexus_core::CreateVaultEntry {
                        title: SOCIAL_ENTRY.into(),
                        username: name,
                        password: passphrase,
                        notes: "Contraseña de Social (mensajería cifrada). Sin ella no se puede desbloquear Social.".into(),
                        ..Default::default()
                    },
                    "user",
                )
                .await?;
            ctx.data_changed("social");
            ctx.data_changed("vault");
            ok(status)
        }
        "saved_passphrase" => ok(json!({ "passphrase": saved_passphrase(ctx).await? })),
        "unlock" => {
            let typed = opt_arg::<String>(&payload, "passphrase")?.filter(|p| !p.is_empty());
            let from_vault = typed.is_none();
            let passphrase = match typed {
                Some(p) => p,
                None => {
                    let vault = &ctx.services.vault;
                    if !vault.status().await?.unlocked {
                        let master = opt_arg::<String>(&payload, "vault_master")?
                            .filter(|m| !m.is_empty())
                            .ok_or_else(|| {
                                NexusError::validation(
                                    "introduce la contraseña de Social o la de Contraseñas",
                                )
                            })?;
                        vault.unlock(&master).await?;
                        ctx.data_changed("vault");
                    }
                    saved_passphrase(ctx).await?.ok_or_else(|| {
                        NexusError::validation(
                            "no hay contraseña de Social guardada en Contraseñas",
                        )
                    })?
                }
            };
            let status = l.unlock(&passphrase).await.map_err(|e| {
                if from_vault {
                    NexusError::validation(
                        "la contraseña de Social cambió en Contraseñas: desbloquea Social con la anterior una vez para actualizarla",
                    )
                } else {
                    e
                }
            })?;
            if !from_vault {
                sync_saved(ctx, &passphrase).await?;
            }
            ctx.data_changed("social");
            ok(status)
        }
        "lock" => {
            l.lock()?;
            ctx.data_changed("social");
            ok(json!({ "locked": true }))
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

    const MAESTRA: &str = "maestra-bóveda-1";

    async fn entrada_social(ctx: &AppContext) -> String {
        ctx.services
            .vault
            .list()
            .await
            .unwrap()
            .into_iter()
            .find(|e| e.title == "Social")
            .expect("entrada Social")
            .id
    }

    #[tokio::test]
    async fn social_guarda_y_autocompleta_desde_contraseñas() {
        let dir = std::env::temp_dir().join(format!("nexus-social-{}", nexus_core::new_id()));
        let ctx = AppContext::new(dir.clone()).await.unwrap();
        let pass = "contraseña-social-456";

        let sin_maestra = json!({ "name": "Ana", "passphrase": pass });
        assert!(dispatch(&ctx, "social.setup", sin_maestra).await.is_err());

        dispatch(
            &ctx,
            "social.setup",
            json!({ "name": "Ana", "passphrase": pass, "vault_master": MAESTRA }),
        )
        .await
        .unwrap();
        let guardada = dispatch(&ctx, "social.saved_passphrase", json!({}))
            .await
            .unwrap();
        assert_eq!(guardada["passphrase"], pass);

        ctx.services.social.lock().unwrap();
        dispatch(&ctx, "social.unlock", json!({})).await.unwrap();

        ctx.services.social.lock().unwrap();
        ctx.services.vault.lock().unwrap();
        assert!(
            dispatch(&ctx, "social.unlock", json!({ "vault_master": "otra" }))
                .await
                .is_err()
        );
        dispatch(&ctx, "social.unlock", json!({ "vault_master": MAESTRA }))
            .await
            .expect("desbloquea Social con la maestra de Contraseñas");

        ctx.services.social.lock().unwrap();
        ctx.services.vault.lock().unwrap();
        dispatch(&ctx, "social.unlock", json!({ "passphrase": pass }))
            .await
            .expect("el chat se desbloquea con la bóveda bloqueada");
        dispatch(&ctx, "social.status", json!({})).await.unwrap();

        dispatch(&ctx, "vault.unlock", json!({ "master": MAESTRA }))
            .await
            .unwrap();
        let id = entrada_social(&ctx).await;
        let cambia = |pass: &'static str| json!({ "id": id, "data": { "password": pass } });
        dispatch(&ctx, "vault.update", cambia("contraseña-social-nueva-1"))
            .await
            .unwrap();
        ctx.services.social.lock().unwrap();
        dispatch(&ctx, "social.unlock", json!({}))
            .await
            .expect("Social sigue a la contraseña editada mientras estaba desbloqueado");

        ctx.services.social.lock().unwrap();
        dispatch(&ctx, "vault.update", cambia("contraseña-social-nueva-2"))
            .await
            .unwrap();
        assert!(dispatch(&ctx, "social.unlock", json!({})).await.is_err());
        dispatch(
            &ctx,
            "social.unlock",
            json!({ "passphrase": "contraseña-social-nueva-1" }),
        )
        .await
        .expect("desbloqueo con la anterior sincroniza la nueva");
        ctx.services.social.lock().unwrap();
        dispatch(&ctx, "social.unlock", json!({}))
            .await
            .expect("tras sincronizar, la contraseña de Contraseñas desbloquea Social");
        let _ = std::fs::remove_dir_all(dir);
    }
}
