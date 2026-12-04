# Publicar una versión de NEXUS

Las versiones se publican con `.github/workflows/release.yml` para **Windows, macOS (Intel y Apple
Silicon) y Linux** en un único release. Cada instalación comprueba ese release desde
**Ajustes → Actualizaciones** y puede instalarlo sin perder datos.

## Clave de firma del actualizador (una sola vez)

Las actualizaciones van firmadas: la app solo instala lo que valida con la clave pública incluida en
`crates/nexus-desktop/tauri.conf.json` (`plugins.updater.pubkey`).

- La **clave privada** está en `~/.tauri/nexus-updater.key` (fuera del repo). **No la subas al repo**.
  Si la pierdes, las copias instaladas no podrán recibir más actualizaciones y habrá que
  cambiar la clave pública en una versión manual.
- Guárdala como secretos del repositorio de GitHub:
  - `TAURI_SIGNING_PRIVATE_KEY`: contenido de `~/.tauri/nexus-updater.key`
    (`gh secret set TAURI_SIGNING_PRIVATE_KEY < ~/.tauri/nexus-updater.key`).
  - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: vacío (la clave se generó sin contraseña).

Para generar otra clave: `npx @tauri-apps/cli@^2 signer generate -w <ruta>` y actualizar la pública.

## Publicar

1. Sube la versión en `Cargo.toml` (`workspace.package.version`), `crates/nexus-desktop/tauri.conf.json`
   y `frontend/package.json`. Deben coincidir: el workflow falla si no coinciden con el tag.
2. Crea y empuja el tag: `git tag v0.1.5 && git push origin v0.1.5`
   (o lanza el workflow a mano con `version = 0.1.5`).
3. El workflow compila y firma los cuatro paquetes de actualización, genera `latest.json`
   con `scripts/make-latest-json.mjs` y publica el release.

El endpoint de actualizaciones es
`https://github.com/JaviMGG/Nexus/releases/latest/download/latest.json`: apunta siempre al último
release publicado (no a borradores ni prereleases).

## Notas por plataforma

- **Linux**: la actualización automática solo funciona con la **AppImage**. Una instalación desde
  `.deb`/`.rpm` muestra un aviso para descargar la versión nueva manualmente.
- **Windows y macOS**: los instaladores no están firmados con certificado de código (SmartScreen y
  Gatekeeper avisan la primera vez). La firma del actualizador es independiente y sí es obligatoria.
