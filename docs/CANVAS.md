# Canvas — módulo de pizarras de NEXUS

Documento de referencia para trabajar en el módulo **Canvas** sin perder de vista dónde vive
cada pieza. Complementa a [`AGENTS.md`](../AGENTS.md) y
[`ARCHITECTURE.md`](ARCHITECTURE.md).

## Resumen

Canvas es una pizarra infinita (React Flow) cuyo documento completo se guarda como JSON
versionado en SQLite. El backend valida el documento y genera plantillas; el editor
(undo/redo, autoguardado, atajos) vive en el frontend. La IA es opcional y solo produce
**propuestas revisables**.

- Comandos con prefijo `canvas.` → `crates/nexus-app/src/dispatch_canvas.rs`.
- Modelo de dominio → `crates/nexus-core/src/canvas.rs`.
- Servicio, validación y plantillas → `crates/nexus-services/src/canvas.rs`.
- Persistencia → `crates/nexus-db/src/repos/canvas.rs` (migración `0005_canvas.sql`).
- Página → `frontend/src/pages/Canvas.tsx`.
- Editor y componentes → `frontend/src/components/canvas/`.
- Herramientas de agentes → `crates/nexus-tools/src/tools_canvas.rs`.
- Prompts/allowlists → `crates/nexus-agents/src/registry.rs`.

## Modelo de documento

```jsonc
{
  "version": 1,
  "elements": [
    {
      "id": "uuid",
      "type": "actor",
      "x": 40, "y": 170, "w": 120, "h": 170,
      "rotation": null,
      "z": 3,
      "group_id": null,
      "style": { "text": "#111827", "font_size": 14 },
      "content": { "text": "Cliente" }
    }
  ],
  "edges": [
    {
      "id": "uuid",
      "source": "id-actor",
      "target": "id-caso-de-uso",
      "source_handle": "right",
      "target_handle": "left",
      "arrow": false,
      "style": "solid",          // "solid" | "dashed"
      "color": null,
      "label": ""
    }
  ],
  "viewport": { "x": 0, "y": 0, "zoom": 1 }
}
```

### Tipos de elemento (`CanvasElementType`)

| `type` | Render | `content` relevante |
|---|---|---|
| `sticky` | Nota adhesiva | `text` |
| `text` | Texto libre | `text` |
| `rect` | Rectángulo | `text` |
| `ellipse` | Elipse (casos de uso) | `text` |
| `actor` | Figura de palo (actor UML) | `text` (nombre) |
| `line` / `arrow` | Línea / flecha dibujada | — |
| `image` | Imagen adjunta | `file_id`, `name`, `mime` |
| `link` | Enlace | `url`, `title` |
| `card` | Tarjeta | `title`, `body` |
| `task_ref` | Tarea viva | `ref_id`, `title`, `status` |
| `project_ref` | Proyecto vivo | `ref_id`, `title` |
| `note_ref` | Nota viva | `ref_id`, `title` |
| `database_ref` | Base de datos viva | `ref_id`, `title` |
| `recipe_ref` | Receta viva | `ref_id`, `title` |
| `document` | Documento adjunto | `file_id`, `name`, `mime` |

Los estilos son libres (`background`, `border`, `text`, `font_size`, `align`, …). Los colores
aceptan tokens del tema (`primary`, `card`, `success`, `warning`, `muted`, `accent`,
`destructive`, …) o hex.

### Validación (backend)

`validate_document` en `crates/nexus-services/src/canvas.rs` comprueba:

- `version == CANVAS_DOCUMENT_VERSION` (1).
- Límites: `CANVAS_MAX_ELEMENTS` (5000) y `CANVAS_MAX_EDGES` (10000).
- Viewport finito y `0 < zoom <= 16`.
- Ids únicos de elementos y conexiones; las conexiones deben apuntar a elementos existentes.
- Geometría finita, `0 < w/h <= 20000`.
- `image`/`document` requieren `content.file_id`; `link` requiere `url` válida; las `*_ref`
  requieren `ref_id`. El resto de tipos no exige campos extra.

`save_document` valida y **no** registra actividad (el autoguardado no debe inundar la
auditoría). Crear, actualizar, borrar y duplicar sí auditan.

## Plantillas

Se declaran en `CANVAS_TEMPLATES` (id, nombre, descripción) y se construyen en
`template_document(id)` con el helper `Builder`:

| id | Contenido |
|---|---|
| `mind_map` | Idea central + 4 ramas |
| `flowchart` | Inicio → paso → decisión → caminos → fin |
| `use_cases` | Actores, límite del sistema, casos de uso, asociaciones y `<<include>>` |
| `brainstorming` | Tablero de notas adhesivas de colores |
| `concept_map` | Conceptos con relaciones etiquetadas |
| `architecture` | Cliente → API → servicios → datos/archivos/IA |
| `freeform` | Documento vacío |

### Plantilla `use_cases` (casos de uso)

Generada por `fn use_cases()` en `nexus-services/src/canvas.rs`. Incluye:

- Título de texto y un **límite del sistema** (`rect` con `content.text = "Sistema"`).
- Dos **actores** (`type: "actor"`) a izquierda y derecha: `Cliente` y `Administrador`.
- Cuatro **casos de uso** como elipses: `Iniciar sesión`, `Consultar producto`,
  `Realizar compra`, `Gestionar inventario`.
- **Asociaciones** actor ↔ caso de uso (`arrow: false`, línea sólida).
- Relaciones **`<<include>>`** entre casos de uso (`arrow: true`, `style: "dashed"`).

`Builder` expone `el(...)` para añadir elementos, `edge(...)` para conexiones con handles
`right → left`, y `edge_with(...)` para elegir handles y estilo (usado por `use_cases`).

Las etiquetas `<<include>>`, `<<extends>>` y `<<extend>>` (también con «») fuerzan automáticamente
`arrow: true` y `style: "dashed"` al validar el documento y al renderizar el canvas.

### Añadir una plantilla

1. Añade `(id, nombre, descripción)` a `CANVAS_TEMPLATES`.
2. Añade la rama en `template_document(id)` y una función constructora con `Builder`.
3. Añade el id al `enum_prop` de `canvas.create` en `crates/nexus-tools/src/tools_canvas.rs`
   y a su descripción.
4. Si los agentes deben conocerla, menciónala en los prompts de
   `crates/nexus-agents/src/registry.rs`.
5. Añade/amplía el test `all_templates_are_valid_documents` en
   `crates/nexus-services/tests/canvas.rs`.
6. Actualiza contadores en `README.md` y `frontend/src/pages/About.tsx`.

## El elemento `actor` (figura de palo)

- Tipo en el enum Rust: `CanvasElementType::Actor => "actor"`.
- Tipo en TypeScript: `"actor"` en `frontend/src/components/canvas/types.ts`.
- Metadatos: `ELEMENT_LABEL`, `defaultSize` (120×170), `defaultContent` (`{ text: "Actor" }`)
  en `frontend/src/components/canvas/utils.ts`.
- Render SVG en `CanvasNode.tsx`: cabeza, tronco, brazos y piernas dibujados con
  `currentColor`; el nombre va debajo y se edita con doble clic (`content.text`).
- El contenedor fuerza fondo transparente y sin borde para que solo se vea la figura.
- Herramienta de la barra: `TOOLS` en `CanvasToolbar.tsx` con el icono `UserRound`.

Para crear un actor desde una herramienta de agente se usa `canvas.save_document` con un
elemento `{"type": "actor", "content": {"text": "Nombre del actor"}, ...}`. No requiere
campos adicionales de validación.

## Editor de frontend

`frontend/src/components/canvas/`:

| Archivo | Responsabilidad |
|---|---|
| `types.ts` | Tipos del documento, elementos, conexiones y propuestas IA |
| `utils.ts` | Etiquetas, tamaños/contenido/estilo por defecto, color, clonado, archivos |
| `CanvasEditor.tsx` | React Flow, estado, autoguardado, undo/redo, atajos, plantillas, IA |
| `CanvasNode.tsx` | Render de cada tipo de elemento (incluye la figura de actor) |
| `CanvasEdge.tsx` | Render de conexiones y edición de etiqueta |
| `CanvasToolbar.tsx` | Herramientas, plantillas, export/import, alineación, diálogos |
| `PropertiesPanel.tsx` | Edición de estilo, tamaño, capa y campos por tipo |
| `InsertDialog.tsx` | Insertar referencias vivas a tareas/proyectos/notas/bases/recetas |
| `AiDialogs.tsx` | Diálogos de propuestas IA (mapa mental, expandir, resumen, conexiones) |

Puntos a revisar al añadir un tipo nuevo:

1. Enum de dominio (`nexus-core`) y unión TS (`types.ts`).
2. `ELEMENT_LABEL`, `defaultSize`, `defaultContent`, `defaultStyle` (`utils.ts`).
3. Render y estilo del contenedor (`CanvasNode.tsx`).
4. Herramienta de la barra (`CanvasToolbar.tsx`: `Tool` + `TOOLS`).
5. Listas de tipos en `CanvasEditor.tsx` (`placeAt`, coerción de propuestas IA) y
   `PropertiesPanel.tsx` (`hasText`).
6. Validación en backend si el tipo exige campos (`validate_content`).
7. Tests.

## Comandos `canvas.*`

Expuestos en `dispatch_canvas.rs` e invocados desde el frontend:

- Gestión: `canvas.list`, `canvas.get`, `canvas.create`, `canvas.update`/`canvas.rename`,
  `canvas.delete`, `canvas.duplicate`.
- Documento: `canvas.save_document`, `canvas.export_json`, `canvas.import_json`.
- Plantillas: `canvas.templates`, `canvas.template_document`.
- IA opcional (propuestas): `canvas.ai_mindmap`, `canvas.ai_expand`, `canvas.ai_summarize`,
  `canvas.ai_organize`.

## Integración con agentes

- `canvas.create` acepta la plantilla `use_cases` (ver `enum_prop` en `tools_canvas.rs`).
- `canvas.add_card` añade tarjetas sin perder el resto del documento.
- `canvas.save_document` reemplaza el documento completo: **lee antes `canvas.get`**.
- Los prompts de `knowledge` y `executor` explican cómo modelar casos de uso: actores con
  `type: "actor"`, casos de uso con `ellipse`, asociaciones con `arrow: false` y
  `<<include>>`/`<<extends>>` con `arrow: true` + `style: "dashed"` (el canvas también lo
  aplica automáticamente a partir de la etiqueta).

## Verificación

```bash
cargo test -p nexus-services --test canvas
cargo test -p nexus-tools
cargo test -p nexus-agents
cargo clippy --workspace --all-targets
cd frontend && npm run typecheck
```

El test `all_templates_are_valid_documents` recorre `CANVAS_TEMPLATES`, valida cada documento
y comprueba que `use_cases` contiene actores, elipses y conexiones `<<include>>` discontinuas
con flecha. `uml_relation_labels_force_dashed_arrow` cubre las variantes de etiqueta.
