use nexus_e2ee::{E2eeError, GroupReceiver, GroupSender, Identity, PairSession, PickleKey};

const KEY: PickleKey = [7u8; 32];

fn pair() -> (Identity, Identity, PairSession, Vec<u8>) {
    let alice = Identity::new();
    let mut bob = Identity::new();
    let bob_otk = bob.generate_one_time_keys(1).remove(0);
    let bob_pub = bob.public_identity();
    let mut alice_session = PairSession::outbound(&alice, &bob_pub, &bob_otk).unwrap();
    let first = alice_session.encrypt(b"hola").unwrap();
    (alice, bob, alice_session, first)
}

#[test]
fn one_to_one_roundtrip_both_directions() {
    let (alice, mut bob, mut alice_session, first) = pair();
    let (mut bob_session, plain) =
        PairSession::inbound(&mut bob, &alice.public_identity(), &first).unwrap();
    assert_eq!(plain, b"hola");

    let reply = bob_session.encrypt(b"que tal").unwrap();
    assert_eq!(alice_session.decrypt(&reply).unwrap(), b"que tal");

    let next = alice_session.encrypt(b"bien").unwrap();
    assert_eq!(bob_session.decrypt(&next).unwrap(), b"bien");
}

#[test]
fn one_to_one_tolerates_out_of_order_delivery() {
    let (alice, mut bob, mut alice_session, first) = pair();
    let (mut bob_session, _) =
        PairSession::inbound(&mut bob, &alice.public_identity(), &first).unwrap();
    let m2 = alice_session.encrypt(b"dos").unwrap();
    let m3 = alice_session.encrypt(b"tres").unwrap();
    assert_eq!(bob_session.decrypt(&m3).unwrap(), b"tres");
    assert_eq!(bob_session.decrypt(&m2).unwrap(), b"dos");
}

#[test]
fn tampered_ciphertext_is_rejected() {
    let (alice, mut bob, mut alice_session, first) = pair();
    let (mut bob_session, _) =
        PairSession::inbound(&mut bob, &alice.public_identity(), &first).unwrap();
    let mut msg = alice_session.encrypt(b"segundo").unwrap();
    let last = msg.len() - 1;
    msg[last] ^= 0x01;
    assert!(matches!(
        bob_session.decrypt(&msg),
        Err(E2eeError::Decryption)
    ));
}

#[test]
fn inbound_from_unexpected_identity_fails() {
    let (_alice, _bob, _s, first) = pair();
    let mallory = Identity::new();
    let mut bob = Identity::new();
    bob.generate_one_time_keys(1);
    assert!(PairSession::inbound(&mut bob, &mallory.public_identity(), &first).is_err());
}

#[test]
fn ciphertext_does_not_contain_plaintext() {
    let (alice, mut bob, mut alice_session, first) = pair();
    let _ = PairSession::inbound(&mut bob, &alice.public_identity(), &first).unwrap();
    let secret = b"contrasena-super-secreta-123";
    let wire = alice_session.encrypt(secret).unwrap();
    assert!(!wire.windows(secret.len()).any(|w| w == secret));
}

#[test]
fn malformed_wire_is_rejected_without_panic() {
    let (_alice, _bob, mut alice_session, _first) = pair();
    assert!(matches!(
        alice_session.decrypt(&[]),
        Err(E2eeError::InvalidMessage)
    ));
    assert!(matches!(
        alice_session.decrypt(&[9, 1, 2, 3]),
        Err(E2eeError::InvalidMessage)
    ));
}

#[test]
fn group_roundtrip_with_out_of_order_messages() {
    let mut sender = GroupSender::new();
    let mut receiver = GroupReceiver::from_session_key(&sender.session_key()).unwrap();
    let a = sender.encrypt(b"uno");
    let b = sender.encrypt(b"dos");
    assert_eq!(receiver.decrypt(&b).unwrap(), b"dos");
    assert_eq!(receiver.decrypt(&a).unwrap(), b"uno");
}

#[test]
fn group_receiver_from_other_sender_cannot_decrypt() {
    let mut sender = GroupSender::new();
    let other = GroupSender::new();
    let mut receiver = GroupReceiver::from_session_key(&other.session_key()).unwrap();
    let msg = sender.encrypt(b"secreto de grupo");
    assert!(receiver.decrypt(&msg).is_err());
}

#[test]
fn identity_pickle_roundtrip_keeps_keys_and_sessions_working() {
    let (alice, mut bob, mut alice_session, first) = pair();
    let restored_bob = Identity::unpickle(&bob.pickle(&KEY), &KEY).unwrap();
    assert_eq!(restored_bob.public_identity(), bob.public_identity());

    let (bob_session, _) =
        PairSession::inbound(&mut bob, &alice.public_identity(), &first).unwrap();
    let restored = PairSession::unpickle(&bob_session.pickle(&KEY), &KEY).unwrap();
    let mut restored = restored;
    let wire = alice_session.encrypt(b"tras reinicio").unwrap();
    assert_eq!(restored.decrypt(&wire).unwrap(), b"tras reinicio");
}

#[test]
fn pickles_are_unreadable_with_wrong_key() {
    let identity = Identity::new();
    let encrypted = identity.pickle(&KEY);
    assert!(!encrypted.contains(&identity.public_identity().curve25519));
    assert!(Identity::unpickle(&encrypted, &[1u8; 32]).is_err());
}

#[test]
fn group_receiver_pickle_keeps_decrypting() {
    let mut sender = GroupSender::new();
    let key = sender.session_key();
    let mut receiver = GroupReceiver::from_session_key(&key).unwrap();
    let first = sender.encrypt(b"uno");
    assert_eq!(receiver.decrypt(&first).unwrap(), b"uno");
    let encrypted = receiver.pickle(&KEY);
    let mut restored = GroupReceiver::unpickle(&encrypted, &KEY).unwrap();
    let second = sender.encrypt(b"dos");
    assert_eq!(restored.decrypt(&second).unwrap(), b"dos");
    assert!(GroupReceiver::unpickle(&encrypted, &[2u8; 32]).is_err());
}

#[test]
fn group_key_distributed_before_messages_decrypts_all_of_them() {
    let mut sender = GroupSender::new();
    let key = sender.session_key();
    let first = sender.encrypt(b"uno");
    let second = sender.encrypt(b"dos");
    let mut late_joiner = GroupReceiver::from_session_key(&key).unwrap();
    assert_eq!(late_joiner.decrypt(&second).unwrap(), b"dos");
    assert_eq!(late_joiner.decrypt(&first).unwrap(), b"uno");
}
