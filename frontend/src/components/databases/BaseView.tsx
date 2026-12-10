import { useState } from "react";
import { useMutation, useQuery } from "@tanstack/react-query";
import { useNavigate } from "react-router-dom";
import { toast } from "sonner";
import { ArrowLeft, Database as DatabaseIcon, Download, Network, Pencil, Plus, Table2, Trash2 } from "lucide-react";
import { invoke, ApiError } from "@/lib/api";
import type { Id } from "@/lib/types";
import { cn, relativeTime } from "@/lib/utils";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { EmptyState } from "@/components/ui/empty-state";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import type { DatabaseSummary, DbBaseDetail } from "./types";
import { DbIcon, dbColor, useInvalidateDatabases } from "./shared";
import { MetaFormDialog } from "./MetaFormDialog";
import { SchemaView } from "./SchemaView";

/** Página de una base de datos: sus tablas y el esquema (diagrama de tablas y relaciones). */
export function BaseView({ baseId }: { baseId: Id }) {
  const navigate = useNavigate();
  const invalidate = useInvalidateDatabases();
  const [tab, setTab] = useState<"tables" | "schema">("tables");
  const [creatingTable, setCreatingTable] = useState(false);
  const [editing, setEditing] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [deleteTableTarget, setDeleteTableTarget] = useState<DatabaseSummary | null>(null);

  const detail = useQuery({
    queryKey: ["databases", "bases", "detail", baseId],
    queryFn: () => invoke<DbBaseDetail>("databases.bases.get", { id: baseId }),
  });

  const exportBase = async () => {
    try {
      const data = await invoke<Record<string, unknown>>("databases.bases.export", { id: baseId });
      const blob = new Blob([JSON.stringify(data, null, 2)], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = `${(detail.data?.name ?? "base").replace(/[^\p{L}\p{N}]+/gu, "-")}.json`;
      a.click();
      URL.revokeObjectURL(url);
      toast.success("Base exportada");
    } catch (e) {
      toast.error(e instanceof ApiError ? e.message : "No se pudo exportar la base");
    }
  };

  const remove = useMutation({
    mutationFn: () => invoke("databases.bases.delete", { id: baseId }),
    onSuccess: () => {
      invalidate();
      toast.success("Base de datos eliminada");
      navigate("/databases");
    },
    onError: (e) => toast.error(e instanceof ApiError ? e.message : "No se pudo eliminar la base"),
  });

  const removeTable = useMutation({
    mutationFn: (id: string) => invoke("databases.delete", { id }),
    onSuccess: (_v, id) => {
      invalidate();
      toast.success("Tabla eliminada");
      if (deleteTableTarget?.id === id) setDeleteTableTarget(null);
    },
    onError: (e) => toast.error(e instanceof ApiError ? e.message : "No se pudo eliminar la tabla"),
  });

  if (detail.isLoading) {
    return (
      <div className="mx-auto max-w-[1200px] space-y-4 p-6">
        <Skeleton className="h-12 w-72 rounded-xl" />
        <Skeleton className="h-64 w-full rounded-xl" />
      </div>
    );
  }

  if (detail.isError || !detail.data) {
    return (
      <div className="mx-auto max-w-[1200px] p-6">
        <EmptyState
          icon={DatabaseIcon}
          title="Base de datos no encontrada"
          description={detail.error instanceof ApiError ? detail.error.message : undefined}
          action={<Button size="sm" variant="outline" onClick={() => navigate("/databases")}>Volver al listado</Button>}
        />
      </div>
    );
  }

  const base = detail.data;
  const c = dbColor(base.color);
  const tables = base.tables;

  return (
    <div className="flex h-full flex-col">
      <div className="mx-auto flex w-full max-w-[1200px] shrink-0 flex-wrap items-center gap-3 p-6 pb-0">
        <Button variant="ghost" size="sm" className="h-8 w-8 p-0" title="Volver a bases de datos" onClick={() => navigate("/databases")}>
          <ArrowLeft className="h-4 w-4" />
        </Button>
        <span className={cn("flex h-10 w-10 items-center justify-center rounded-lg", c.bg)}>
          <DbIcon icon={base.icon} className={cn("h-5 w-5", c.text)} />
        </span>
        <div className="min-w-0 flex-1">
          <h1 className="truncate text-lg font-semibold tracking-tight">{base.name}</h1>
          <p className="truncate text-xs text-muted-foreground">
            {base.description || "Sin descripción"} · {base.table_count} tabla(s) · {base.record_count} registro(s)
          </p>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button variant="outline" size="sm" onClick={() => void exportBase()}>
            <Download className="h-3.5 w-3.5" /> Exportar JSON
          </Button>
          <Button variant="outline" size="sm" onClick={() => setEditing(true)}>
            <Pencil className="h-3.5 w-3.5" /> Editar
          </Button>
          <Button variant="outline" size="sm" className="text-destructive" onClick={() => setDeleting(true)}>
            <Trash2 className="h-3.5 w-3.5" /> Eliminar
          </Button>
          <Button size="sm" onClick={() => setCreatingTable(true)}>
            <Plus className="h-3.5 w-3.5" /> Nueva tabla
          </Button>
        </div>
      </div>

      <Tabs value={tab} onValueChange={(v) => setTab(v as "tables" | "schema")} className="flex min-h-0 flex-1 flex-col">
        <div className="mx-auto w-full max-w-[1200px] shrink-0 px-6 pt-4">
          <TabsList>
            <TabsTrigger value="tables">
              <Table2 className="h-3.5 w-3.5" /> Tablas
            </TabsTrigger>
            <TabsTrigger value="schema">
              <Network className="h-3.5 w-3.5" /> Esquema
            </TabsTrigger>
          </TabsList>
        </div>

        <TabsContent value="tables" className="mt-0 min-h-0 flex-1 overflow-y-auto">
          <div className="mx-auto max-w-[1200px] p-6">
          {tables.length === 0 ? (
            <EmptyState
              icon={Table2}
              title="Esta base todavía no tiene tablas"
              description="Crea tablas como Actor o Película y añade sus registros. Después podrás relacionarlas en el esquema."
              action={<Button size="sm" onClick={() => setCreatingTable(true)}>Crear la primera tabla</Button>}
            />
          ) : (
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
              {tables.map((t) => {
                const tc = dbColor(t.color);
                return (
                  <div
                    key={t.id}
                    onClick={() => navigate(`/databases/${t.id}`)}
                    className="group flex cursor-pointer flex-col rounded-xl border border-border bg-card p-4 shadow-sm transition-all hover:shadow-md"
                  >
                    <div className="flex items-center gap-3">
                      <span className={cn("flex h-9 w-9 items-center justify-center rounded-lg", tc.bg)}>
                        <DbIcon icon={t.icon} className={cn("h-4 w-4", tc.text)} />
                      </span>
                      <div className="min-w-0 flex-1">
                        <p className="truncate text-sm font-semibold">{t.name}</p>
                        <p className="truncate text-xs text-muted-foreground">{t.description || "Sin descripción"}</p>
                      </div>
                    </div>
                    <div className="mt-3 flex items-center gap-2 text-[11px] text-muted-foreground">
                      <Badge variant="secondary" className="px-1.5 py-0 text-[10px]">{t.record_count} registro(s)</Badge>
                      <span>{t.field_count} campo(s)</span>
                      <span className="ml-auto">{relativeTime(t.updated_at)}</span>
                    </div>
                    <div className="mt-2 flex items-center gap-1 opacity-0 transition-opacity group-hover:opacity-100">
                      <Button
                        size="icon-sm"
                        variant="ghost"
                        className="text-destructive"
                        title="Eliminar tabla"
                        onClick={(e) => {
                          e.stopPropagation();
                          setDeleteTableTarget(t);
                        }}
                      >
                        <Trash2 />
                      </Button>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
          </div>
        </TabsContent>

        <TabsContent value="schema" className="mt-0 min-h-0 flex-1 p-3">
          <SchemaView baseId={baseId} />
        </TabsContent>
      </Tabs>

      {creatingTable && (
        <MetaFormDialog
          target="table"
          baseId={baseId}
          onClose={() => setCreatingTable(false)}
          onSaved={(newId) => {
            invalidate();
            navigate(`/databases/${newId}`);
          }}
        />
      )}
      {editing && (
        <MetaFormDialog
          target="base"
          item={base}
          onClose={() => setEditing(false)}
          onSaved={() => invalidate()}
        />
      )}
      {deleting && (
        <Dialog open onOpenChange={(o) => !o && setDeleting(false)}>
          <DialogContent className="max-w-md">
            <DialogHeader>
              <DialogTitle>¿Eliminar la base «{base.name}»?</DialogTitle>
              <DialogDescription>
                Se eliminarán sus {base.table_count} tabla(s) con todos sus registros, campos y vistas. Esta acción no se puede deshacer.
              </DialogDescription>
            </DialogHeader>
            <DialogFooter>
              <Button variant="ghost" onClick={() => setDeleting(false)}>Cancelar</Button>
              <Button variant="destructive" disabled={remove.isPending} onClick={() => remove.mutate()}>
                <Trash2 className="h-3.5 w-3.5" /> Eliminar definitivamente
              </Button>
            </DialogFooter>
          </DialogContent>
        </Dialog>
      )}

      <Dialog open={deleteTableTarget != null} onOpenChange={(o) => !o && setDeleteTableTarget(null)}>
        <DialogContent className="max-w-md">
          <DialogHeader>
            <DialogTitle>¿Eliminar la tabla «{deleteTableTarget?.name}»?</DialogTitle>
            <DialogDescription>
              Se eliminarán sus {deleteTableTarget?.record_count ?? 0} registro(s), campos y vistas. Las referencias desde otras tablas se limpiarán automáticamente. Esta acción no se puede deshacer.
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setDeleteTableTarget(null)}>Cancelar</Button>
            <Button
              variant="destructive"
              disabled={removeTable.isPending}
              onClick={() => deleteTableTarget && removeTable.mutate(deleteTableTarget.id)}
            >
              <Trash2 className="h-3.5 w-3.5" /> Eliminar definitivamente
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
