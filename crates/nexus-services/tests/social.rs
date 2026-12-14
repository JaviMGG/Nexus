//! Tests del módulo Social con varios usuarios reales (cada uno con su base, su bóveda y su nodo)
//! sobre una red en memoria que puede dejar nodos offline.

use std::path::PathBuf;
use std::sync::Arc;

use nexus_core::*;
use nexus_db::Db;
use nexus_services::Services;
use nexus_transport::{node_id_from_secret, Inbound, MemoryNetwork, MemoryTransport};
use tokio::sync::mpsc::UnboundedReceiver;

const PASSPHRASE: &str = "contraseña-social-123";

struct User {
    s: Services,
    rx: UnboundedReceiver<Inbound>,
    id: String,
    dir: PathBuf,
}

impl Drop for User {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn user(net: &Arc<MemoryNetwork>, name: &str) -> User {
    let dir = std::env::temp_dir().join(format!("nexus-social-{}", new_id()));
    let s = Services::with_data_dir(Db::connect_memory().await.unwrap(), &dir);
    s.social.setup(name, PASSPHRASE).await.unwrap();
    let id = node_id_from_secret(&s.social.node_secret().await.unwrap());
    let (transport, rx): (MemoryTransport, _) = net.join(&id);
    s.social.attach_transport(Arc::new(transport));
    User { s, rx, id, dir }
}

/// Entrega todo lo pendiente en la red hasta que no quede nada por procesar.
async fn settle(users: &mut [&mut User]) {
    loop {
        let mut any = false;
        for u in users.iter_mut() {
            while let Ok(msg) = u.rx.try_recv() {
                any = true;
                u.s.social
                    .handle_inbound(&msg.from, &msg.bytes)
                    .await
                    .unwrap();
            }
        }
        if !any {
            break;
        }
    }
}

async fn connect(a: &mut User, b: &mut User) {
    let code = a.s.social.create_invite().await.unwrap();
    b.s.social.accept_invite(&code).await.unwrap();
    settle(&mut [a, b]).await;
}

fn texts(messages: &[SocialMessage]) -> Vec<String> {
    messages
        .iter()
        .filter_map(|m| match &m.payload {
            SocialPayload::Text { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn invite_then_text_is_delivered_and_stored_encrypted() {
    let net = MemoryNetwork::new();
    let mut alice = user(&net, "Alicia").await;
    let mut bob = user(&net, "Bob").await;
    connect(&mut alice, &mut bob).await;

    let contacts = bob.s.social.list_contacts().await.unwrap();
    assert_eq!(contacts.len(), 1);
    assert_eq!(contacts[0].id, alice.id);
    assert_eq!(contacts[0].name, "Alicia");

    let dm = format!("dm:{}", alice.id);
    bob.s
        .social
        .send_text(&dm, "contraseña secreta 4242")
        .await
        .unwrap();
    settle(&mut [&mut alice, &mut bob]).await;

    let received = alice
        .s
        .social
        .list_messages(&format!("dm:{}", bob.id), 50)
        .await
        .unwrap();
    assert_eq!(
        texts(&received),
        vec!["contraseña secreta 4242".to_string()]
    );
    assert!(!received[0].mine);

    let sent = bob.s.social.list_messages(&dm, 50).await.unwrap();
    assert_eq!(sent[0].status, "delivered");

    let bodies: Vec<Vec<u8>> = sqlx::query_scalar("SELECT body FROM social_messages")
        .fetch_all(&bob.s.db.pool)
        .await
        .unwrap();
    assert!(!bodies.is_empty());
    let contains = |haystack: &[u8], needle: &str| {
        haystack
            .windows(needle.len())
            .any(|w| w == needle.as_bytes())
    };
    for body in bodies {
        assert!(!contains(&body, "contraseña secreta 4242"));
        assert!(!contains(&body, "secreta"));
    }
    let pending: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM social_outbox")
        .fetch_one(&bob.s.db.pool)
        .await
        .unwrap();
    assert_eq!(pending, 0);
}

#[tokio::test]
async fn message_waits_while_recipient_is_offline_and_arrives_later() {
    let net = MemoryNetwork::new();
    let mut alice = user(&net, "Alicia").await;
    let mut bob = user(&net, "Bob").await;
    connect(&mut alice, &mut bob).await;

    let dm = format!("dm:{}", alice.id);
    net.set_online(&alice.id, false);
    bob.s
        .social
        .send_text(&dm, "te lo envío cuando estés")
        .await
        .unwrap();
    settle(&mut [&mut alice, &mut bob]).await;

    assert!(texts(
        &alice
            .s
            .social
            .list_messages(&format!("dm:{}", bob.id), 50)
            .await
            .unwrap()
    )
    .is_empty());
    let waiting = bob.s.social.list_messages(&dm, 50).await.unwrap();
    assert_eq!(waiting[0].status, "pending");

    net.set_online(&alice.id, true);
    bob.s.social.sync_now().await.unwrap();
    settle(&mut [&mut alice, &mut bob]).await;

    assert_eq!(
        texts(
            &alice
                .s
                .social
                .list_messages(&format!("dm:{}", bob.id), 50)
                .await
                .unwrap()
        ),
        vec!["te lo envío cuando estés".to_string()]
    );
    assert_eq!(
        bob.s.social.list_messages(&dm, 50).await.unwrap()[0].status,
        "delivered"
    );
}

#[tokio::test]
async fn replies_flow_both_ways_across_a_session() {
    let net = MemoryNetwork::new();
    let mut alice = user(&net, "Alicia").await;
    let mut bob = user(&net, "Bob").await;
    connect(&mut alice, &mut bob).await;

    let to_alice = format!("dm:{}", alice.id);
    let to_bob = format!("dm:{}", bob.id);
    bob.s.social.send_text(&to_alice, "uno").await.unwrap();
    bob.s.social.send_text(&to_alice, "dos").await.unwrap();
    settle(&mut [&mut alice, &mut bob]).await;
    alice
        .s
        .social
        .send_text(&to_bob, "respuesta")
        .await
        .unwrap();
    settle(&mut [&mut alice, &mut bob]).await;
    bob.s.social.send_text(&to_alice, "tres").await.unwrap();
    settle(&mut [&mut alice, &mut bob]).await;

    assert_eq!(
        texts(&alice.s.social.list_messages(&to_bob, 50).await.unwrap()),
        ["uno", "dos", "respuesta", "tres"]
    );
    assert_eq!(
        texts(&bob.s.social.list_messages(&to_alice, 50).await.unwrap()),
        ["uno", "dos", "respuesta", "tres"]
    );
}

#[tokio::test]
async fn invitation_is_single_use_and_self_invite_is_rejected() {
    let net = MemoryNetwork::new();
    let mut alice = user(&net, "Alicia").await;
    let mut bob = user(&net, "Bob").await;
    let code = alice.s.social.create_invite().await.unwrap();

    assert!(alice.s.social.accept_invite(&code).await.is_err());
    bob.s.social.accept_invite(&code).await.unwrap();
    settle(&mut [&mut alice, &mut bob]).await;
    assert!(matches!(
        bob.s.social.accept_invite(&code).await,
        Err(NexusError::Conflict(_))
    ));
    assert!(bob.s.social.accept_invite("basura").await.is_err());
}

#[tokio::test]
async fn group_messages_reach_every_member_through_the_creator() {
    let net = MemoryNetwork::new();
    let mut alice = user(&net, "Alicia").await;
    let mut bob = user(&net, "Bob").await;
    let mut carol = user(&net, "Carol").await;
    connect(&mut alice, &mut bob).await;
    connect(&mut alice, &mut carol).await;

    let group = alice
        .s
        .social
        .create_group("Amigos", &[bob.id.clone(), carol.id.clone()])
        .await
        .unwrap();
    settle(&mut [&mut alice, &mut bob, &mut carol]).await;
    assert_eq!(group.members.len(), 3);
    assert_eq!(
        bob.s
            .social
            .get_conversation(&group.id)
            .await
            .unwrap()
            .members
            .len(),
        3
    );

    bob.s
        .social
        .send_text(&group.id, "hola grupo")
        .await
        .unwrap();
    settle(&mut [&mut alice, &mut bob, &mut carol]).await;
    carol
        .s
        .social
        .send_text(&group.id, "hola desde carol")
        .await
        .unwrap();
    settle(&mut [&mut alice, &mut bob, &mut carol]).await;

    let expected = ["hola grupo", "hola desde carol"];
    assert_eq!(
        texts(&alice.s.social.list_messages(&group.id, 50).await.unwrap()),
        expected
    );
    assert_eq!(
        texts(&bob.s.social.list_messages(&group.id, 50).await.unwrap()),
        expected
    );
    assert_eq!(
        texts(&carol.s.social.list_messages(&group.id, 50).await.unwrap()),
        expected
    );
}

#[tokio::test]
async fn member_added_later_can_read_new_messages_from_everyone() {
    let net = MemoryNetwork::new();
    let mut alice = user(&net, "Alicia").await;
    let mut bob = user(&net, "Bob").await;
    let mut carol = user(&net, "Carol").await;
    connect(&mut alice, &mut bob).await;
    connect(&mut alice, &mut carol).await;

    let group = alice
        .s
        .social
        .create_group("Piso", &[bob.id.clone()])
        .await
        .unwrap();
    settle(&mut [&mut alice, &mut bob, &mut carol]).await;
    bob.s
        .social
        .send_text(&group.id, "antes de Carol")
        .await
        .unwrap();
    settle(&mut [&mut alice, &mut bob, &mut carol]).await;

    alice
        .s
        .social
        .add_member(&group.id, &carol.id)
        .await
        .unwrap();
    settle(&mut [&mut alice, &mut bob, &mut carol]).await;
    bob.s
        .social
        .send_text(&group.id, "bienvenida Carol")
        .await
        .unwrap();
    carol
        .s
        .social
        .send_text(&group.id, "gracias")
        .await
        .unwrap();
    settle(&mut [&mut alice, &mut bob, &mut carol]).await;

    let seen_by_carol = texts(&carol.s.social.list_messages(&group.id, 50).await.unwrap());
    assert!(seen_by_carol.contains(&"bienvenida Carol".to_string()));
    assert!(seen_by_carol.contains(&"gracias".to_string()));
    assert_eq!(
        texts(&bob.s.social.list_messages(&group.id, 50).await.unwrap())
            .last()
            .unwrap(),
        "gracias"
    );
}

#[tokio::test]
async fn only_creator_adds_members_and_only_contacts() {
    let net = MemoryNetwork::new();
    let mut alice = user(&net, "Alicia").await;
    let mut bob = user(&net, "Bob").await;
    let mut carol = user(&net, "Carol").await;
    connect(&mut alice, &mut bob).await;
    connect(&mut alice, &mut carol).await;
    let group = alice
        .s
        .social
        .create_group("G", &[bob.id.clone()])
        .await
        .unwrap();
    settle(&mut [&mut alice, &mut bob, &mut carol]).await;

    assert!(matches!(
        bob.s.social.add_member(&group.id, &carol.id).await,
        Err(NexusError::PermissionDenied(_))
    ));
    assert!(alice
        .s
        .social
        .create_group("Sin contacto", &["desconocido".to_string()])
        .await
        .is_err());
}

#[tokio::test]
async fn files_travel_and_land_in_the_receiver_files_store() {
    let net = MemoryNetwork::new();
    let mut alice = user(&net, "Alicia").await;
    let mut bob = user(&net, "Bob").await;
    connect(&mut alice, &mut bob).await;

    let bytes = b"\x89PNG datos binarios de prueba".to_vec();
    let file = alice
        .s
        .files
        .save("foto.png", "image/png", &bytes)
        .await
        .unwrap();
    let dm = format!("dm:{}", bob.id);
    alice.s.social.send_file(&dm, &file.id).await.unwrap();
    settle(&mut [&mut alice, &mut bob]).await;

    let received = bob
        .s
        .social
        .list_messages(&format!("dm:{}", alice.id), 50)
        .await
        .unwrap();
    let SocialPayload::File {
        name,
        file_id,
        data,
        ..
    } = &received[0].payload
    else {
        panic!("se esperaba un archivo");
    };
    assert_eq!(name, "foto.png");
    assert!(data.is_empty());
    let (_, stored) = bob.s.files.read(file_id).await.unwrap();
    assert_eq!(stored, bytes);
}

#[tokio::test]
async fn note_is_shared_as_item_and_imported_on_request() {
    let net = MemoryNetwork::new();
    let mut alice = user(&net, "Alicia").await;
    let mut bob = user(&net, "Bob").await;
    connect(&mut alice, &mut bob).await;

    let note = alice
        .s
        .notes
        .create(
            CreateNote {
                title: "Lista de la compra".into(),
                content: "pan, leche".into(),
                kind: None,
                url: None,
                project_id: None,
                tags: vec!["casa".into()],
                pinned: None,
            },
            "user",
        )
        .await
        .unwrap();
    let dm = format!("dm:{}", bob.id);
    alice
        .s
        .social
        .send_item(&dm, "note", &note.id)
        .await
        .unwrap();
    settle(&mut [&mut alice, &mut bob]).await;

    let inbox = bob
        .s
        .social
        .list_messages(&format!("dm:{}", alice.id), 50)
        .await
        .unwrap();
    let imported = bob.s.social.import_item(&inbox[0].id).await.unwrap();
    let copy = bob
        .s
        .notes
        .get(imported["id"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(copy.title, "Lista de la compra");
    assert_eq!(copy.content, "pan, leche");
}

#[tokio::test]
async fn locked_social_blocks_operations_until_passphrase() {
    let net = MemoryNetwork::new();
    let mut alice = user(&net, "Alicia").await;
    let mut bob = user(&net, "Bob").await;
    connect(&mut alice, &mut bob).await;

    alice.s.social.lock().unwrap();
    assert!(!alice.s.social.status().await.unwrap().unlocked);
    assert!(matches!(
        alice
            .s
            .social
            .list_messages(&format!("dm:{}", bob.id), 10)
            .await,
        Err(NexusError::PermissionDenied(_))
    ));
    assert!(alice
        .s
        .social
        .unlock("contraseña equivocada")
        .await
        .is_err());
    alice.s.social.unlock(PASSPHRASE).await.unwrap();
    assert!(alice.s.social.status().await.unwrap().unlocked);
}

#[tokio::test]
async fn member_leaves_and_the_rest_keep_talking_with_rotated_keys() {
    let net = MemoryNetwork::new();
    let mut alice = user(&net, "Alicia").await;
    let mut bob = user(&net, "Bob").await;
    let mut carol = user(&net, "Carol").await;
    connect(&mut alice, &mut bob).await;
    connect(&mut alice, &mut carol).await;
    let group = alice
        .s
        .social
        .create_group("Trío", &[bob.id.clone(), carol.id.clone()])
        .await
        .unwrap();
    settle(&mut [&mut alice, &mut bob, &mut carol]).await;
    bob.s
        .social
        .send_text(&group.id, "antes de irme")
        .await
        .unwrap();
    settle(&mut [&mut alice, &mut bob, &mut carol]).await;

    bob.s.social.leave_group(&group.id).await.unwrap();
    settle(&mut [&mut alice, &mut bob, &mut carol]).await;

    assert!(matches!(
        bob.s.social.get_conversation(&group.id).await,
        Err(NexusError::NotFound(_))
    ));
    assert!(bob
        .s
        .social
        .list_conversations()
        .await
        .unwrap()
        .iter()
        .all(|c| c.id != group.id));

    let members_alice: Vec<String> = alice
        .s
        .social
        .get_conversation(&group.id)
        .await
        .unwrap()
        .members
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert!(!members_alice.contains(&bob.id));
    assert!(members_alice.contains(&carol.id));

    alice
        .s
        .social
        .send_text(&group.id, "tras la salida")
        .await
        .unwrap();
    settle(&mut [&mut alice, &mut bob, &mut carol]).await;
    carol
        .s
        .social
        .send_text(&group.id, "carol sigue aquí")
        .await
        .unwrap();
    settle(&mut [&mut alice, &mut bob, &mut carol]).await;

    let expected = ["antes de irme", "tras la salida", "carol sigue aquí"];
    assert_eq!(
        texts(&alice.s.social.list_messages(&group.id, 50).await.unwrap()),
        expected
    );
    assert_eq!(
        texts(&carol.s.social.list_messages(&group.id, 50).await.unwrap()),
        expected
    );
    assert!(bob.s.social.list_messages(&group.id, 50).await.is_err());
}

#[tokio::test]
async fn creator_cannot_leave_and_leaving_twice_fails() {
    let net = MemoryNetwork::new();
    let mut alice = user(&net, "Alicia").await;
    let mut bob = user(&net, "Bob").await;
    connect(&mut alice, &mut bob).await;
    let group = alice
        .s
        .social
        .create_group("Dúo", &[bob.id.clone()])
        .await
        .unwrap();
    settle(&mut [&mut alice, &mut bob]).await;

    assert!(matches!(
        alice.s.social.leave_group(&group.id).await,
        Err(NexusError::Validation(_))
    ));

    bob.s.social.leave_group(&group.id).await.unwrap();
    settle(&mut [&mut alice, &mut bob]).await;
    assert!(bob.s.social.leave_group(&group.id).await.is_err());
    assert!(alice
        .s
        .social
        .get_conversation(&group.id)
        .await
        .unwrap()
        .members
        .iter()
        .all(|m| m.id != bob.id));
}
