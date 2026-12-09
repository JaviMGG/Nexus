import { useCallback, useEffect, useMemo, useState } from "react";
import { useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "react-router-dom";
import {
  ReactFlow,
  ReactFlowProvider,
  Background,
  BackgroundVariant,
  Controls,
  Handle,
  Position,
  MarkerType,
  useNodesState,
  useReactFlow,
  ConnectionMode,
  SelectionMode,
  type Connection,
  type Node,
  type NodeProps,
  type Edge,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { Hand, KeyRound, LayoutGrid, Link2, Maximize, MousePointer2, Table2 } from "lucide-react";
import { invoke, ApiError } from "@/lib/api";
import type { Id } from "@/lib/types";
import { cn } from "@/lib/utils";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import { Skeleton } from "@/components/ui/skeleton";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Input } from "@/components/ui/input";
import type { DatabaseDetail, DatabaseSummary, DbCardinality, DbField } from "./types";
import { CARDINALITY_LABEL, DbIcon, FIELD_KIND_ICON, FIELD_KIND_LABEL, dbColor } from "./shared";
import { MetaFormDialog } from "./MetaFormDialog";
import { toast } from "sonner";

const NODE_W = 260;
const HEADER_H = 44;
const ROW_H = 26;
const COLS = 3;

const CARDINALITY_SHORT: Record<string, { src: string; dst: string }> = {
  one_to_one: { src: "1", dst: "1" },
  one_to_many: { src: "1", dst: "N" },
  many_to_many: { src: "N", dst: "M" },
};

type Pos = { x: number; y: number };

const positionsKey = (baseId: Id) => `nexus.databases.schema.${baseId}`;

function loadPositions(baseId: Id): Record<Id, Pos> {
  try {
    return JSON.parse(localStorage.getItem(positionsKey(baseId)) ?? "{}") as Record<Id, Pos>;
  } catch {
    return {};
  }
}

type TableNodeData = {
  db: DatabaseSummary;
  fields: DbField[];
  external: boolean;
  onOpen: (id: Id) => void;
};

function TableNode({ data, selected }: NodeProps<Node<TableNodeData>>) {
  const { db, fields, external, onOpen } = data;
  const color = dbColor(db.color);
  return (
    <div
      className={cn(
        "group/table w-[260px] rounded-xl border bg-card",
        external ? "border-dashed border-border opacity-80" : "border-border",
        selected && "outline outline-2 outline-ring outline-offset-2",
      )}
    >
      <Handle
        type="target"
        position={Position.Left}
        id="table"
        className="!h-2.5 !w-2.5 !border-2 !border-card !bg-muted-foreground opacity-0 group-hover/table:opacity-100"
      />
      <Handle
        type="source"
        position={Position.Right}
        id="table-source"
        className="!h-2.5 !w-2.5 !border-2 !border-card !bg-primary opacity-0 group-hover/table:opacity-100"
      />
      <div
        className={cn("flex w-full items-center gap-2 rounded-t-xl px-3 py-2.5", color.bg)}
        title="Doble clic para abrir la tabla"
      >
        <DbIcon icon={db.icon} className={cn("h-4 w-4 shrink-0", color.text)} />
        <span className="min-w-0 flex-1 truncate text-xs font-semibold">{db.name}</span>
        {external ? (
          <Badge variant="outline" className="shrink-0 px-1.5 py-0 text-[9px]">otra base</Badge>
        ) : (
          <Badge variant="secondary" className="shrink-0 px-1.5 py-0 text-[9px]">{db.record_count} reg.</Badge>
        )}
      </div>
      <div className="relative">
        <div className="flex items-center gap-2 border-b border-border/60 bg-muted/40 px-3 py-1">
          <KeyRound className="h-3 w-3 shrink-0 text-warning" />
          <span className="min-w-0 flex-1 truncate text-[11px] font-medium">id</span>
          <span className="text-[9px] uppercase tracking-wide text-muted-foreground">PK · uuid</span>
        </div>
        {fields.map((f) => {
          const Icon = FIELD_KIND_ICON[f.kind];
          const isFk = f.kind === "relation";
          return (
            <div
              key={f.id}
              className={cn(
                "relative flex items-center gap-2 border-b border-border/40 px-3 py-1 last:border-0",
                isFk && "bg-primary/5",
              )}
            >
              {isFk ? (
                <Link2 className="h-3 w-3 shrink-0 text-primary" />
              ) : (
                <Icon className="h-3 w-3 shrink-0 text-muted-foreground" />
              )}
              <span className="min-w-0 flex-1 truncate text-[11px]">{f.name}</span>
              <span className="shrink-0 text-[9px] uppercase tracking-wide text-muted-foreground">
                {isFk ? "FK" : FIELD_KIND_LABEL[f.kind]}
              </span>
              {isFk && (
                <Handle
                  type="source"
                  position={Position.Right}
                  id={f.id}
                  className="!h-2 !w-2 !border-2 !border-card !bg-primary opacity-0 group-hover/table:opacity-100"
                  style={{ top: "50%" }}
                />
              )}
            </div>
          );
        })}
        {fields.length === 0 && (
          <p className="px-3 py-2 text-[10px] text-muted-foreground">Sin campos todavía</p>
        )}
      </div>
    </div>
  );
}

const nodeTypes = { table: TableNode };

interface SchemaGraph {
  nodes: Node[];
  edges: Edge[];
}

function buildGraph(
  baseId: Id,
  summaries: DatabaseSummary[],
  details: Map<Id, DatabaseDetail>,
  saved: Record<Id, Pos>,
  onOpen: (id: Id) => void,
): SchemaGraph {
  // Tablas de la base + las de otras bases alcanzables por relaciones (en cualquier dirección).
  const members = new Set<Id>(summaries.filter((s) => s.base_id === baseId).map((s) => s.id));
  const connected = new Set<Id>(members);
  let changed = true;
  while (changed) {
    changed = false;
    for (const d of details.values()) {
      for (const f of d.fields) {
        const target = f.config.target_database_id;
        if (f.kind !== "relation" || !target) continue;
        if (connected.has(d.id) && !connected.has(target)) {
          connected.add(target);
          changed = true;
        }
        if (connected.has(target) && !connected.has(d.id)) {
          connected.add(d.id);
          changed = true;
        }
      }
    }
  }

  const included = summaries.filter((s) => connected.has(s.id));
  const ordered = [...included.filter((s) => members.has(s.id)), ...included.filter((s) => !members.has(s.id))];

  // Distribución automática en columnas de COLS tablas; las posiciones guardadas la sustituyen.
  const COL_W = NODE_W + 140;
  const ROW_GAP = 40;
  const auto = new Map<Id, Pos>();
  let col = 0;
  let y = 0;
  ordered.forEach((s, i) => {
    const detail = details.get(s.id);
    const h = HEADER_H + ROW_H * ((detail?.fields.length ?? 0) + 1) + 8;
    if (i > 0 && i % COLS === 0) {
      col += 1;
      y = 0;
    }
    auto.set(s.id, { x: col * COL_W, y });
    y += h + ROW_GAP;
  });

  // Las tablas sin posición guardada se colocan junto a la tabla con la que se relacionan:
  // a la izquierda si apuntan a ella (origen → destino), a la derecha si ella apunta a ellas.
  const heightOf = (id: Id) => HEADER_H + ROW_H * ((details.get(id)?.fields.length ?? 0) + 1) + 8;
  const placed = new Map<Id, Pos>();
  for (const s of ordered) if (saved[s.id]) placed.set(s.id, saved[s.id]);
  const pointsTo = new Map<Id, Set<Id>>();
  const neighbors = new Map<Id, Id[]>();
  for (const d of details.values()) {
    if (!connected.has(d.id)) continue;
    for (const f of d.fields) {
      const target = f.config.target_database_id;
      if (f.kind !== "relation" || !target || !connected.has(target)) continue;
      pointsTo.set(d.id, (pointsTo.get(d.id) ?? new Set<Id>()).add(target));
      neighbors.set(d.id, [...(neighbors.get(d.id) ?? []), target]);
      neighbors.set(target, [...(neighbors.get(target) ?? []), d.id]);
    }
  }
  const settle = (id: Id, pos: Pos): Pos => {
    let { x, y } = pos;
    for (let guard = 0; guard < 500; guard++) {
      const hit = [...placed].find(
        ([o, q]) => o !== id && x < q.x + NODE_W && q.x < x + NODE_W && y < q.y + heightOf(o) && q.y < y + heightOf(id),
      );
      if (!hit) break;
      y = hit[1].y + heightOf(hit[0]) + ROW_GAP;
    }
    return { x, y };
  };
  let pending = ordered.filter((s) => !placed.has(s.id));
  let progress = true;
  while (progress && pending.length > 0) {
    progress = false;
    pending = pending.filter((s) => {
      const anchorId = (neighbors.get(s.id) ?? []).find((n) => placed.has(n));
      if (!anchorId) return true;
      const a = placed.get(anchorId)!;
      const left = pointsTo.get(s.id)?.has(anchorId) ?? false;
      placed.set(s.id, settle(s.id, { x: a.x + (left ? -COL_W : COL_W), y: a.y }));
      progress = true;
      return false;
    });
  }
  for (const s of pending) placed.set(s.id, settle(s.id, auto.get(s.id) ?? { x: 0, y: 0 }));

  const nodes: Node[] = ordered.map((s) => ({
    id: s.id,
    type: "table",
    position: placed.get(s.id) ?? { x: 0, y: 0 },
    data: {
      db: s,
      fields: details.get(s.id)?.fields ?? [],
      external: !members.has(s.id),
      onOpen,
    },
    draggable: true,
    selectable: members.has(s.id),
  }));

  const edges: Edge[] = [];
  for (const d of details.values()) {
    if (!connected.has(d.id)) continue;
    for (const f of d.fields) {
      const target = f.config.target_database_id;
      if (f.kind !== "relation" || !target || !connected.has(target)) continue;
      const card = CARDINALITY_SHORT[f.config.cardinality ?? "one_to_many"] ?? CARDINALITY_SHORT.one_to_many;
      edges.push({
        id: `${f.id}->${target}`,
        source: d.id,
        sourceHandle: f.id,
        target,
        targetHandle: "table",
        type: "smoothstep",
        label: `${f.name} · ${CARDINALITY_LABEL[f.config.cardinality ?? "one_to_many"] ?? ""}`,
        labelStyle: { fill: "var(--foreground)", fontSize: 10 },
        labelBgStyle: { fill: "var(--card)", fillOpacity: 0.9 },
        labelBgPadding: [4, 2] as [number, number],
        markerStart: { type: MarkerType.Arrow, width: 14, height: 14, color: "var(--primary)" },
        markerEnd: { type: MarkerType.ArrowClosed, width: 14, height: 14, color: "var(--primary)" },
        style: { stroke: "var(--primary)", strokeWidth: 1.5 },
        data: { cardinality: card },
      });
    }
  }
  return { nodes, edges };
}

function ToolSeparator() {
  return <div className="mx-0.5 h-5 w-px bg-border" />;
}

function SchemaToolbar({
  mode,
  onMode,
  onInsertTable,
  onNewRelation,
  onFit,
  onRelayout,
  tableCount,
  relationCount,
  selectedCount,
}: {
  mode: "select" | "hand";
  onMode: (m: "select" | "hand") => void;
  onInsertTable: () => void;
  onNewRelation: () => void;
  onFit: () => void;
  onRelayout: () => void;
  tableCount: number;
  relationCount: number;
  selectedCount: number;
}) {
  return (
    <div className="pointer-events-auto flex max-w-[calc(100vw-2rem)] flex-wrap items-center gap-0.5 rounded-xl border border-border bg-card px-2 py-1.5 shadow-lg">
      <Button
        size="icon-sm"
        variant="ghost"
        title="Seleccionar y mover tablas"
        className={cn(mode === "select" && "bg-primary/15 text-primary")}
        onClick={() => onMode("select")}
      >
        <MousePointer2 />
      </Button>
      <Button
        size="icon-sm"
        variant="ghost"
        title="Mover la vista (arrastrar en cualquier punto)"
        className={cn(mode === "hand" && "bg-primary/15 text-primary")}
        onClick={() => onMode("hand")}
      >
        <Hand />
      </Button>
      <ToolSeparator />
      <Button size="icon-sm" variant="ghost" title="Insertar una tabla nueva en esta base" onClick={onInsertTable}>
        <Table2 />
      </Button>
      <Button size="icon-sm" variant="ghost" title="Crear una relación entre dos tablas" onClick={onNewRelation}>
        <Link2 />
      </Button>
      <ToolSeparator />
      <Button size="icon-sm" variant="ghost" title="Ajustar a la pantalla" onClick={onFit}>
        <Maximize />
      </Button>
      <Button size="icon-sm" variant="ghost" title="Reorganizar las tablas automáticamente" onClick={onRelayout}>
        <LayoutGrid />
      </Button>
      <ToolSeparator />
      <span className="flex items-center gap-1.5 whitespace-nowrap px-1.5 text-[10px] text-muted-foreground">
        {tableCount} tabla(s) · {relationCount} relación(es)
        {selectedCount > 0 && <span className="font-medium text-primary">· {selectedCount} seleccionada(s)</span>}
      </span>
    </div>
  );
}

function RelationDialog({
  tables,
  defaultOrigin,
  defaultTarget,
  onClose,
  onCreated,
}: {
  tables: DatabaseSummary[];
  defaultOrigin: Id | null;
  defaultTarget?: Id | null;
  onClose: () => void;
  onCreated: () => void;
}) {
  const [origin, setOrigin] = useState<Id | null>(defaultOrigin ?? tables[0]?.id ?? null);
  const [target, setTarget] = useState<Id | null>(defaultTarget ?? null);
  const [name, setName] = useState("");
  const [cardinality, setCardinality] = useState<DbCardinality>("one_to_many");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const targetName = tables.find((t) => t.id === target)?.name ?? "";

  const save = async () => {
    if (!origin || !target) return;
    setBusy(true);
    setError(null);
    try {
      await invoke("databases.fields.create", {
        database_id: origin,
        data: {
          name: name.trim() || targetName,
          kind: "relation",
          config: { target_database_id: target, cardinality },
        },
      });
      toast.success("Relación creada");
      onCreated();
      onClose();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "No se pudo crear la relación");
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>Nueva relación</DialogTitle>
        </DialogHeader>
        <p className="text-xs text-muted-foreground">
          Crea un campo de relación en la tabla de origen que apunta a la tabla de destino.
        </p>
        <div className="space-y-3">
          <div className="grid grid-cols-2 gap-3">
            <div className="space-y-1.5">
              <Label>Tabla de origen</Label>
              <Select value={origin ?? undefined} onValueChange={setOrigin}>
                <SelectTrigger><SelectValue placeholder="Elegir tabla…" /></SelectTrigger>
                <SelectContent>
                  {tables.map((t) => (
                    <SelectItem key={t.id} value={t.id}>{t.name}</SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
            <div className="space-y-1.5">
              <Label>Tabla de destino</Label>
              <Select value={target ?? undefined} onValueChange={setTarget}>
                <SelectTrigger><SelectValue placeholder="Elegir tabla…" /></SelectTrigger>
                <SelectContent>
                  {tables.map((t) => (
                    <SelectItem key={t.id} value={t.id}>{t.name}</SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          </div>
          <div className="grid grid-cols-2 gap-3">
            <div className="space-y-1.5">
              <Label>Nombre del campo</Label>
              <Input value={name} onChange={(e) => setName(e.target.value)} placeholder={targetName || "p. ej. Película"} />
            </div>
            <div className="space-y-1.5">
              <Label>Cardinalidad</Label>
              <Select value={cardinality} onValueChange={(v) => setCardinality(v as DbCardinality)}>
                <SelectTrigger><SelectValue /></SelectTrigger>
                <SelectContent>
                  {Object.entries(CARDINALITY_LABEL).map(([k, l]) => (
                    <SelectItem key={k} value={k}>{l}</SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          </div>
          {error && <p className="rounded-lg bg-destructive/10 px-3 py-2 text-xs text-destructive">{error}</p>}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>Cancelar</Button>
          <Button onClick={() => void save()} disabled={busy || !origin || !target || origin === target}>
            {busy ? "Creando…" : "Crear relación"}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function SchemaInner({ baseId }: { baseId: Id }) {
  const navigate = useNavigate();
  const qc = useQueryClient();
  const { fitView } = useReactFlow();
  const [mode, setMode] = useState<"select" | "hand">("select");
  const [saved, setSaved] = useState<Record<Id, Pos>>(() => loadPositions(baseId));
  const [dialog, setDialog] = useState<"table" | "relation" | null>(null);
  const [relationDraft, setRelationDraft] = useState<{ origin: Id; target: Id } | null>(null);

  const list = useQuery({
    queryKey: ["databases", "list"],
    queryFn: () => invoke<DatabaseSummary[]>("databases.list"),
  });
  const summaries = useMemo(() => list.data ?? [], [list.data]);
  const details = useQueries({
    queries: summaries.map((s) => ({
      queryKey: ["databases", "detail", s.id],
      queryFn: () => invoke<DatabaseDetail>("databases.get", { id: s.id }),
      staleTime: 15_000,
    })),
  });

  const loading = list.isLoading || details.some((d) => d.isLoading);
  // useQueries devuelve un array nuevo en cada render: se memoiza por la marca de actualización de cada detalle.
  const detailsKey = details.map((d) => d.dataUpdatedAt).join(",");
  const detailMap = useMemo(() => {
    const map = new Map<Id, DatabaseDetail>();
    details.forEach((d) => {
      if (d.data) map.set(d.data.id, d.data);
    });
    return map;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [detailsKey]);
  const graph = useMemo<SchemaGraph>(() => {
    if (loading) return { nodes: [], edges: [] };
    return buildGraph(baseId, summaries, detailMap, saved, (id) => navigate(`/databases/${id}`));
  }, [loading, detailMap, summaries, baseId, saved, navigate]);

  const [nodes, setNodes, onNodesChange] = useNodesState<Node>([]);
  useEffect(() => {
    setNodes((prev) => {
      const prevById = new Map(prev.map((n) => [n.id, n]));
      return graph.nodes.map((n) => {
        const old = prevById.get(n.id);
        return old ? { ...n, selected: old.selected } : n;
      });
    });
  }, [graph.nodes, setNodes]);

  // Encuadra el diagrama cuando cambia el conjunto de tablas (carga inicial, alta o borrado).
  const tableIds = graph.nodes.map((n) => n.id).join(",");
  useEffect(() => {
    if (!tableIds) return;
    const t = setTimeout(() => void fitView({ padding: 0.15 }), 50);
    return () => clearTimeout(t);
  }, [tableIds, fitView]);

  const onDragStop = useCallback(
    (_: unknown, node: Node) => {
      setSaved((prev) => {
        const next = { ...prev, [node.id]: node.position };
        localStorage.setItem(positionsKey(baseId), JSON.stringify(next));
        return next;
      });
    },
    [baseId],
  );

  const relayout = () => {
    localStorage.removeItem(positionsKey(baseId));
    setSaved({});
    setTimeout(() => void fitView({ padding: 0.15, duration: 300 }), 50);
  };

  const refresh = () => {
    void qc.invalidateQueries({ queryKey: ["databases"] });
  };

  const onConnect = useCallback(
    (conn: Connection) => {
      if (!conn.source || !conn.target || conn.source === conn.target) return;
      setRelationDraft({ origin: conn.source, target: conn.target });
    },
    [],
  );

  if (loading) {
    return <Skeleton className="h-full w-full rounded-none" />;
  }

  const memberCount = graph.nodes.filter((n) => !(n.data as TableNodeData).external).length;
  const relationCount = graph.edges.length;
  const selectedCount = nodes.filter((n) => n.selected).length;

  return (
    <div className="schema-view relative h-full w-full overflow-hidden bg-background">
      <ReactFlow
        nodes={nodes}
        onNodesChange={onNodesChange}
        edges={graph.edges}
        nodeTypes={nodeTypes}
        fitView
        fitViewOptions={{ padding: 0.15 }}
        minZoom={0.1}
        maxZoom={2.5}
        nodesDraggable={mode === "select"}
        panOnDrag={mode === "hand" ? true : [1, 2]}
        nodesConnectable={mode === "select"}
        edgesFocusable={false}
        onNodeDragStop={onDragStop}
        onNodeDoubleClick={(_, n) => navigate(`/databases/${n.id}`)}
        onConnect={onConnect}
        connectionMode={ConnectionMode.Loose}
        selectionOnDrag={mode === "select"}
        selectionMode={SelectionMode.Partial}
        selectionKeyCode="Shift"
        multiSelectionKeyCode={["Shift", "Control", "Meta"]}
        deleteKeyCode={null}
        zIndexMode="manual"
        elevateNodesOnSelect={false}
        elevateEdgesOnSelect={false}
        zoomOnDoubleClick={false}
        proOptions={{ hideAttribution: true }}
        className={cn(mode === "hand" && "cursor-grab active:cursor-grabbing")}
      >
        <Background variant={BackgroundVariant.Dots} gap={20} size={1} color="var(--border)" />
        <Controls position="bottom-left" showInteractive={false} className="!shadow-lg" />
      </ReactFlow>

      <div className="pointer-events-none absolute left-1/2 top-3 z-20 -translate-x-1/2">
        <SchemaToolbar
          mode={mode}
          onMode={setMode}
          onInsertTable={() => setDialog("table")}
          onNewRelation={() => setDialog("relation")}
          onFit={() => void fitView({ padding: 0.15, duration: 300 })}
          onRelayout={relayout}
          tableCount={memberCount}
          relationCount={relationCount}
          selectedCount={selectedCount}
        />
      </div>

      <p className="pointer-events-none absolute bottom-3 right-3 z-10 flex items-center gap-1.5 rounded-md bg-card px-2 py-1 text-[10px] text-muted-foreground shadow-sm">
        <KeyRound className="h-3 w-3 text-warning" /> id = clave primaria (PK) · <Link2 className="h-3 w-3 text-primary" /> campo de relación = clave ajena (FK) · doble clic abre la tabla · arrastra de un punto a otro para relacionar
      </p>

      {graph.nodes.length === 0 && (
        <div className="pointer-events-none absolute inset-0 flex items-center justify-center p-6 text-center">
          <p className="flex items-center gap-2 text-xs text-muted-foreground">
            <Table2 className="h-4 w-4" /> Esta base todavía no tiene tablas. Usa el botón de tabla de la barra para insertar la primera.
          </p>
        </div>
      )}
      {relationCount === 0 && graph.nodes.length > 0 && (
        <p className="pointer-events-none absolute bottom-3 left-1/2 z-10 -translate-x-1/2 rounded-md bg-card px-3 py-1.5 text-xs text-muted-foreground shadow-sm">
          Aún no hay relaciones. Usa el botón de relación de la barra para unir dos tablas.
        </p>
      )}

      {dialog === "table" && (
        <MetaFormDialog
          target="table"
          baseId={baseId}
          onClose={() => setDialog(null)}
          onSaved={() => {
            refresh();
            toast.success("Tabla creada");
          }}
        />
      )}
      {dialog === "relation" && (
        <RelationDialog
          tables={summaries}
          defaultOrigin={summaries.find((s) => s.base_id === baseId)?.id ?? null}
          onClose={() => setDialog(null)}
          onCreated={refresh}
        />
      )}
      {relationDraft && (
        <RelationDialog
          tables={summaries}
          defaultOrigin={relationDraft.origin}
          defaultTarget={relationDraft.target}
          onClose={() => setRelationDraft(null)}
          onCreated={refresh}
        />
      )}
    </div>
  );
}

export function SchemaView({ baseId }: { baseId: Id }) {
  return (
    <ReactFlowProvider>
      <SchemaInner baseId={baseId} />
    </ReactFlowProvider>
  );
}
