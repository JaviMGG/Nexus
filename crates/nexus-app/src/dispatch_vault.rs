//! Comandos del gestor de contraseñas. Los secretos solo salen en las respuestas
//! de get/list/create/update con la bóveda desbloqueada; nunca se registran.

use nexus_core::{CreateVaultEntry, NexusError, PasswordOptions, Result, UpdateVaultEntry};
use nexus_services::vault::VaultService;
use serde_json::{json, Value};

use crate::context::AppContext;
use crate::dispatch::{arg, arg_or_default, ok};

pub async fn dispatch(ctx: &AppContext, command: &str, payload: Value) -> Result<Value> {
    let v = &ctx.services.vault;
    match command {
        "status" => ok(v.status().await?),
        "setup" => {
            let st = v.setup(&arg::<String>(&payload, "master")?).await?;
            ctx.data_changed("vault");
            ok(st)
        }
        "unlock" => {
            let st = v.unlock(&arg::<String>(&payload, "master")?).await?;
            ctx.data_changed("vault");
            ok(st)
        }
        "lock" => {
            v.lock()?;
            ctx.data_changed("vault");
            ok(json!({"locked": true}))
        }
        "list" => ok(v.list().await?),
        "get" => ok(v.get(&arg::<String>(&payload, "id")?).await?),
        "create" => {
            let e = v
                .create(arg::<CreateVaultEntry>(&payload, "data")?, "user")
                .await?;
            ctx.data_changed("vault");
            ok(e)
        }
        "update" => {
            let id: String = arg(&payload, "id")?;
            let e = v
                .update(&id, arg::<UpdateVaultEntry>(&payload, "data")?, "user")
                .await?;
            if e.title == "Social" && ctx.services.social.is_unlocked() {
                let password = v.get(&e.id).await?.password;
                ctx.services.social.change_passphrase(&password).await?;
                ctx.data_changed("social");
            }
            ctx.data_changed("vault");
            ok(e)
        }
        "delete" => {
            v.delete(&arg::<String>(&payload, "id")?, "user").await?;
            ctx.data_changed("vault");
            ok(json!({"deleted": true}))
        }
        "generate" => {
            let opts: PasswordOptions = arg_or_default(&payload, "options")?;
            ok(json!({"password": VaultService::generate(&opts)?}))
        }
        "strength" => ok(VaultService::strength(&arg::<String>(
            &payload, "password",
        )?)),
        other => Err(NexusError::NotFound(format!(
            "comando desconocido: vault.{other}"
        ))),
    }
}
