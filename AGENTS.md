# AGENTS.md — Guía para agentes que trabajan en NEXUS

Este documento es el punto de entrada para cualquier agente (IA o humano) que se conecte al
repositorio. Explica **dónde está cada cosa, cómo se construye y cómo se verifica** antes de
tocar código. La UI, los prompts y los mensajes de dominio están en **español**; mantén ese
idioma.

## Visión general

NEXUS es una app de escritorio (Tauri 2) con backend **Rust** (workspace de crates, monolito
modular) y frontend **React 18 + TypeScript + Vite + Tailwind 4**. La persistencia es SQLite
con SQLx y migraciones versionadas. La app funciona sin IA (modo degradado); la IA es opcional.

- Un único punto de entrada backend: `dispatch(command, payload) -> Result<Value>`.
- El frontend invoca comandos por nombre con `invoke("modulo.accion", { ... })`.
- Los eventos de cambio viajan por SSE (`AppEvent::DataChanged`) e invalidan queries de
  TanStack Query.

## Comandos de verificación

```bash
cargo test --workspace                 # tests de todos los crates
cargo clippy --workspace --all-targets
cargo fmt --all --check
cd frontend && npm run typecheck       # tsc -b --noEmit
cd frontend && npm run build           # typecheck + build de producción
```

Desarrollo:

```bash
cargo run -p nexus-desktop             # app de escritorio
cargo run -p nexus-api                 # backend web (API + SSE)
cd frontend && npm run dev             # Vite dev server
```

## Mapa del repositorio

```
.
├── Cargo.toml                 # workspace Rust (10 crates)
├── README.md                  # documentación de producto y uso
├── AGENTS.md                  # este documento
├── docs/
│   ├── ARCHITECTURE.md        # arquitectura, capas, multiagente, automatizaciones
│   └── CANVAS.md              # módulo Canvas: modelo, tipos, plantillas, actores
├── crates/
│   ├── nexus-e2ee/            # cripto del módulo Social (vodozemac: Olm/Megolm, seal/open); sin IO
│   ├── nexus-transport/       # trait Transport + IrohTransport + MemoryNetwork (módulo Social)
│   ├── nexus-core/            # dominio puro: entidades, DTOs, errores, eventos
│   │   └── src/{types,canvas,databases,meals,automation,error,lib}.rs
│   ├── nexus-db/              # SQLite/SQLx: repos y migraciones
│   │   ├── src/lib.rs
│   │   ├── src/repos/*.rs
│   │   └── migrations/0001…0009_*.sql
│   ├── nexus-services/        # lógica de aplicación y validación
│   │   └── src/{tasks,projects,notes,inbox,chat,activity,settings,dashboard,
│   │            backup,capture,events,files,canvas,databases,meals,mail,validate}.rs
│   ├── nexus-ai/              # proveedores compatibles OpenAI, streaming, health
│   ├── nexus-tools/           # herramientas (Tool trait + JSON Schema + riesgo)
│   │   └── src/{builtins,lib,schema,tools_canvas,tools_databases,
│   │            tools_meals,tools_automations}.rs
│   ├── nexus-agents/          # AgentRegistry + ExecutionEngine (bucle agéntico)
│   │   └── src/{registry,engine,lib,tests}.rs
│   ├── nexus-automation/      # motor de automatizaciones (triggers, condiciones, flujos)
│   │   └── src/{templates,triggers,conditions,actions,flow,runner,manager,dispatcher}.rs
│   ├── nexus-app/             # composition root + dispatch por prefijo
│   │   └── src/{dispatch,dispatch_canvas,dispatch_databases,dispatch_meals,
│   │            context,ai_json,capture_ai}.rs
│   ├── nexus-api/             # transporte HTTP (Axum) + SSE
│   └── nexus-desktop/         # transporte Tauri 2 (comandos, bandeja)
├── frontend/
│   └── src/
│       ├── App.tsx            # rutas
│       ├── pages/             # una página por módulo (Canvas, Tasks, Databases…)
│       ├── components/
│       │   ├── ui/            # primitivas estilo shadcn/ui
│       │   ├── layout/        # shell, sidebar, topbar
│       │   ├── chat/          # chat IA
│       │   ├── canvas/        # editor de pizarras (ver abajo)
│       │   └── {tasks,projects,knowledge,calendar,automations,databases,meals,…}
│       ├── lib/{api,types,events,utils}.ts
│       ├── hooks/
│       └── stores/{theme,ui}.ts
├── scripts/e2e.mjs            # prueba E2E contra el servidor real
└── install.sh                 # instalación de dependencias del sistema
```

## Reglas de dependencia (no romper)

- `nexus-core` no depende de nada del workspace (dominio puro).
- `nexus-db` solo conoce `core`; convierte errores de SQLx a `NexusError`.
- `nexus-services` orquesta repos, valida reglas y registra auditoría. No conoce IA.
- `nexus-ai` conoce `core` y `services`.
- `nexus-tools` conoce `services`; cada tool es un adaptador fino con esquema y riesgo.
- `nexus-agents` conoce `ai + tools + services`; es el único lugar del bucle agéntico.
- `nexus-automation` conoce `agents + ai + services`.
- `nexus-app` ensambla todo y expone `dispatch`.
- `nexus-api` y `nexus-desktop` son transportes intercambiables.

## Añadir un comando/caso de uso

1. DTO y validación de dominio en `nexus-core`.
2. Repositorio SQL en `nexus-db/src/repos` (+ migración nueva si hace falta; nunca edites
   migraciones ya aplicadas).
3. Método en el servicio de `nexus-services` (si muta, registra actividad con `undo_json`).
4. Ruta en `nexus-app/src/dispatch*.rs` (por prefijo de módulo).
5. Llamada en el frontend con `invoke` y, si muta, invalidación de query/evento.
6. Tests en `crates/nexus-services/tests` o en el crate correspondiente.

## Módulo Canvas (resumen)

Detalle completo en [`docs/CANVAS.md`](docs/CANVAS.md).

- Modelo: `crates/nexus-core/src/canvas.rs` (`CanvasElementType`, `CanvasElement`,
  `CanvasEdge`, `CanvasDocument`).
- Servicio y plantillas: `crates/nexus-services/src/canvas.rs`
  (`CANVAS_TEMPLATES`, `template_document`, `validate_document`, `Builder`).
- Comandos: `crates/nexus-app/src/dispatch_canvas.rs` y
  `frontend/src/pages/Canvas.tsx`.
- Editor: `frontend/src/components/canvas/`
  - `types.ts`, `utils.ts` (tipos, etiquetas, tamaños, contenido por defecto).
  - `CanvasEditor.tsx` (React Flow, autoguardado, undo/redo, atajos).
  - `CanvasNode.tsx` (render de cada tipo de elemento; aquí vive la figura de **actor**).
  - `CanvasToolbar.tsx` (herramientas, plantillas, export/import).
  - `PropertiesPanel.tsx`, `InsertDialog.tsx`, `AiDialogs.tsx`.
- Herramientas de agentes: `crates/nexus-tools/src/tools_canvas.rs`
  (`canvas.create`, `canvas.add_card`, `canvas.save_document`).
- Prompts de agentes: `crates/nexus-agents/src/registry.rs`.

### Plantillas disponibles

`mind_map`, `flowchart`, `use_cases` (casos de uso), `brainstorming`, `concept_map`,
`architecture`, `freeform`. La plantilla **casos de uso** incluye actores (figura de palo),
límite del sistema, casos de uso en elipses, asociaciones y relaciones `<<include>>`.

Las etiquetas `<<include>>`, `<<extends>>` y `<<extend>>` (también con «») fuerzan
automáticamente `arrow: true` y `style: "dashed"` en backend y frontend. Los agentes pueden
delegar el formato en la etiqueta sin fijar `arrow`/`style` manualmente.

### Añadir una plantilla nueva

1. Registra `(id, nombre, descripción)` en `CANVAS_TEMPLATES`.
2. Añade la rama en `template_document(id)` y una función constructora con `Builder`.
3. Añade el id al `enum_prop` de `canvas.create` en `nexus-tools/src/tools_canvas.rs`.
4. Menciona la plantilla/elementos en los prompts de `nexus-agents/src/registry.rs` si los
   agentes deben usarla.
5. Amplía `crates/nexus-services/tests/canvas.rs` (la plantilla debe validar y, si aplica,
   tener conexiones).
6. Actualiza contadores/descripciones en `README.md` y `frontend/src/pages/About.tsx`.

### Añadir un tipo de elemento al canvas

1. Variante en `CanvasElementType` (`nexus-core/src/canvas.rs`).
2. Miembro en `CanvasElementType` (`frontend/src/components/canvas/types.ts`).
3. `ELEMENT_LABEL`, `defaultSize`, `defaultContent`, `defaultStyle` en `utils.ts`.
4. Render en `CanvasNode.tsx` y estilo del contenedor (fondo, borde, overflow).
5. Darlo de alta como herramienta en `CanvasToolbar.tsx` (`Tool` + `TOOLS`).
6. Revisar listas de tipos en `CanvasEditor.tsx` (`placeAt`, coercion IA) y
   `PropertiesPanel.tsx` (`hasText`).
7. Si requiere campos obligatorios, amplía `validate_content` en
   `nexus-services/src/canvas.rs`.
8. Añade tests de validación.

La figura de **actor** (`type: "actor"`) se dibuja con SVG en `CanvasNode.tsx`; su nombre se
edita con doble clic y se guarda en `content.text`.

## Módulo Social (resumen)

Detalle en [`docs/SOCIAL.md`](docs/SOCIAL.md). Cripto en `nexus-e2ee`, transporte en `nexus-transport`,
servicio en `nexus-services/src/social.rs`, comandos `social.*` en `nexus-app/src/dispatch_social.rs`.
Sin herramientas de agente (igual que la bóveda). No pide contraseña ni se bloquea; las claves
en reposo se cifran con una clave aleatoria por instalación (`social_key`). No uses `unwrap` sobre datos recibidos de otros nodos.

## Agentes y herramientas

- Registro de agentes y allowlists: `crates/nexus-agents/src/registry.rs`.
  Agentes: `orchestrator`, `planner`, `project_manager`, `knowledge`, `researcher`, `executor`.
- El orquestador solo lee y delega (`agents.delegate`); el ejecutor hace las mutaciones.
- Registrar una herramienta: crear el `define_tool!` en `nexus-tools`, añadirla a `tools()` del
  módulo y enlazarla en `ToolRegistry::with_defaults`, y añadirla a la allowlist del agente.
- Riesgos: `Read`, `Write`, `Destructive`; las acciones sensibles piden aprobación.

## Convenciones

- Español en UI, prompts, validaciones y mensajes de error.
- No añadas comentarios obvios; el código ya documenta la intención.
- Valida en backend (nunca confíes en el frontend ni en la IA).
- No inventes datos ni ids: lee primero con `get`/`list`.
- Las mutaciones auditables registran actividad; el autoguardado de canvas no audita.
- Migraciones append-only y numeradas.
