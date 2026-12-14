//! Módulo Social: mensajería cifrada de extremo a extremo entre NEXUS sin servidor.
//! Tipos de dominio, contenido de los mensajes y vistas para la interfaz.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Contenido de un mensaje antes de cifrarlo. Viaja dentro de Olm (1:1) o Megolm (grupos).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SocialPayload {
    /// Primer mensaje de una invitación aceptada: no se muestra en el chat.
    Hello,
    Text {
        text: String,
    },
    /// Elemento de NEXUS copiado (nota o canvas) que el receptor puede importar.
    Item {
        item_kind: String,
        title: String,
        data: Value,
    },
    /// Archivo. `data` (base64) solo viaja por la red; en la base de datos queda vacío y
    /// el contenido está en `file_id` (módulo Files).
    File {
        name: String,
        mime: String,
        #[serde(default)]
        data: String,
        #[serde(default)]
        file_id: String,
    },
    /// Reparto de la invitación de un grupo (solo por canal 1:1).
    GroupInvite {
        conversation_id: String,
        name: String,
        members: Vec<MemberCard>,
    },
    /// Clave de envío de un miembro del grupo (solo por canal 1:1). `version` sube al rotar.
    GroupKey {
        conversation_id: String,
        sender_id: String,
        session_key: String,
        #[serde(default)]
        version: i64,
    },
    /// Miembro → creador: quiero salir del grupo.
    GroupLeft {
        conversation_id: String,
    },
    /// Creador → miembros: rota tu clave de envío (alguien ha salido).
    GroupRotate {
        conversation_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberCard {
    pub id: String,
    pub name: String,
}

/// Código de invitación: lo que un usuario comparte fuera de NEXUS para añadir un contacto.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InviteCard {
    pub node_id: String,
    pub name: String,
    pub curve25519: String,
    pub ed25519: String,
    pub one_time_key: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SocialStatus {
    pub initialized: bool,
    pub unlocked: bool,
    pub node_id: Option<String>,
    pub name: Option<String>,
    pub online: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialContact {
    pub id: String,
    pub name: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialConversation {
    pub id: String,
    /// "direct" | "group"
    pub kind: String,
    pub name: String,
    pub creator_id: String,
    pub members: Vec<MemberCard>,
    pub last_message_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialMessage {
    pub id: String,
    pub conversation_id: String,
    pub sender_id: String,
    pub mine: bool,
    /// text | item | file
    pub kind: String,
    pub payload: SocialPayload,
    /// pending | delivered | received
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateGroup {
    pub name: String,
    pub member_ids: Vec<String>,
}
