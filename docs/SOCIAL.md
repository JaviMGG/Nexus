# Social — mensajería cifrada entre NEXUS sin servidor

Módulo para chatear 1:1 y en grupos, compartir notas/canvas y archivos, sin servidor propio ni cuentas.
El contenido se cifra en el equipo del emisor y solo lo descifra el receptor.

## Piezas

| Capa | Ubicación | Responsabilidad |
|---|---|---|
| Criptografía | `crates/nexus-e2ee` | Olm (1:1, X3DH + Double Ratchet) y Megolm (sender keys) con `vodozemac`; cifrado en reposo `seal/open` (XChaCha20-Poly1305). Sin IO. |
| Transporte | `crates/nexus-transport` | Trait `Transport` (bytes opacos). `IrohTransport` (QUIC directo, relays públicos de n0 como apoyo) y `MemoryNetwork` para tests. |
| Dominio | `crates/nexus-core/src/social.rs` | `SocialPayload` (contenido), `InviteCard`, vistas. |
| Persistencia | `nexus-db/migrations/0014_social.sql`, `repos/social.rs` | Solo blobs y pickles cifrados. |
| Servicio | `crates/nexus-services/src/social.rs` | Identidad, contraseña propia, invitaciones, sesiones, grupos, cola de salida, acuses. |
| Comandos | `crates/nexus-app/src/dispatch_social.rs` (`social.*`) | Entrada desde la UI. |
| Worker | `crates/nexus-app/src/social_worker.rs` | Arranca el transporte al desbloquear Social, procesa lo recibido cada 5 s y vacía la cola de salida cada 15 s. |
| UI | `frontend/src/pages/Social.tsx`, `components/social/` | Activación/desbloqueo, lista, chat, invitaciones, grupos, compartir. |

## Identidad y contraseña propia

- Social tiene **su propia contraseña maestra**, independiente de la bóveda de contraseñas. No depende
  de que la bóveda exista ni esté desbloqueada.
- Al activar Social (`social.setup`) se genera una sal aleatoria (16 bytes), se deriva la clave con
  Argon2id y se guarda un verificador cifrado en `social_meta`. Con esa clave se cifran la clave de
  transporte de 32 bytes y la cuenta Olm (`social_identity`), con XChaCha20-Poly1305.
- La contraseña debe tener entre 8 y 256 caracteres. **Si se olvida no se puede recuperar**: habrá que
  crear una identidad nueva.
- La `node_id` es pública y se guarda en claro para poder mostrarla sin desbloquear.
- **Bloqueo**: `social.lock` o 15 minutos sin uso bloquean Social. Mientras está bloqueado no se
  procesan mensajes entrantes ni se envía nada; las operaciones devuelven `PermissionDenied`.
  `social.unlock` la desbloquea con la contraseña (`contraseña de Social incorrecta` si no coincide).
- Restaurar una copia de seguridad bloquea Social, igual que la bóveda.

## Alta de contactos (invitación de un solo uso)

1. A genera un código `NEXUS-SOCIAL:<base64url(json)>` con su `node_id`, nombre, claves Olm públicas y
   **una clave Olm de un solo uso**.
2. A lo envía por otro canal. B lo pega en "Aceptar" y crea un contacto con una sesión Olm saliente.
3. B envía un `Hello` cifrado. A lo acepta solo si el prekey usa una de sus claves de invitación.

Quien tenga el código puede crear el contacto una vez: trátalo como un secreto.

## 1:1

- Conversación `dm:<node_id>`. Cada mensaje va cifrado con el Double Ratchet de la sesión.
- Frame `direct`: `{msg_id, name, identity, bytes}` (bytes en base64). Un receptor que no conoce al
  emisor solo acepta un prekey de una invitación suya.
- Cada mensaje se guarda en `social_outbox` ya cifrado hasta recibir un `ack`. Si el contacto está
  offline, se reintenta con backoff exponencial de 10 s hasta un máximo de 60 s; `social.sync` fuerza
  el reintento inmediato.
- Lo recibido se deduplica por `msg_id` (`social_seen`): los reenvíos no duplican mensajes.

## Grupos

- Cada miembro tiene su **sender key** Megolm. Los mensajes del grupo se cifran una vez y se envían
  a cada miembro.
- Las claves se reparten por el canal 1:1 (Olm) y **el creador las reenvía** entre miembros: el
  creador ve las claves, igual que ve los mensajes como miembro, pero no puede leer nada fuera del
  grupo. Solo el creador añade miembros, y solo a sus contactos.
- Un miembro añadido recibe las claves existentes y puede leer el historial desde el inicio de la
  sesión de cada emisor.
- **Salir**: un miembro (no el creador) avisa al creador y borra su copia social. El creador quita
  al miembro, lo comunica a los demás y **todos rotan su clave de envío** (versión +1). Así quien se
  fue no puede descifrar lo posterior. Lo que ya tenía en memoria sigue siendo legible para él.
- El creador no puede salir: es quien reparte las claves. Transferir la administración está pendiente.

## Compartir

- **Archivos**: el contenido viaja en base64 dentro del cifrado; el receptor lo guarda en
  `files` y el mensaje queda con `file_id`. Límite 25 MB (`files`).
- **Elementos de NEXUS** (nota o canvas): se envía una copia. El receptor decide con
  "Importar a NEXUS", que vuelve a validar el contenido con los servicios habituales.

## Qué ve cada parte

- Relays de iroh: IPs y momentos de conexión. No ven contenido ni claves.
- El destinatario de un mensaje ve el remitente y el contenido.
- Los textos y metadatos de mensajes se guardan cifrados en SQLite (verificado en tests). Los archivos
  recibidos van al módulo Files, con el mismo tratamiento que el resto de adjuntos de NEXUS (0600, sin
  cifrado en reposo propio).

## Limitaciones conocidas

- **Entrega**: un mensaje sale cuando emisor y receptor coinciden online. El emisor reintenta
  durante 30 días como máximo; después se descarta sin avisar (el estado queda en "pendiente").
- **Bloqueo**: si Social se bloquea por inactividad (15 min), NEXUS deja de procesar lo entrante
  hasta desbloquearla. Los emisores reintentan, así que no se pierde nada salvo que pasen 30 días.
- **Contraseña**: no hay recuperación. Olvidarla obliga a crear una identidad nueva.
- **Grupos**: si el creador está apagado no se reparten claves nuevas ni se reenvían las existentes,
  incluidas las salidas. No hay expulsar miembros (solo salir) ni transferir la administración.
- Un mensaje enviado justo antes de una rotación puede no descifrarse en quien ya recibió la clave
  nueva; el emisor lo reintenta hasta 30 días, pero no se vuelve legible.
- **Identidad**: no hay verificación de "números de seguridad" todavía; el nombre lo declara cada uno.
- **Multidispositivo**: una identidad por instalación.
- **Metadatos**: el destinatario ve la IP del emisor al conectar (sin Tor).

## Verificación

```bash
cargo test -p nexus-e2ee                              # 12 tests de cifrado
cargo test -p nexus-services --test social            # 12 tests multiusuario con red en memoria
cargo test -p nexus-transport --test iroh_roundtrip   # red real (requiere internet)
cargo test -p nexus-services --test social_iroh       # chat completo sobre red real
cd frontend && npm run typecheck && npm run build
```
