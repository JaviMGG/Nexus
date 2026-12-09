import { useState } from "react";
import { invoke } from "@/lib/api";
import type { Id } from "@/lib/types";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { DB_COLORS, DB_ICONS, DbIcon, dbColor } from "./shared";

export interface MetaItem {
  id: Id;
  name: string;
  description: string;
  icon: string;
  color: string;
}

/** Alta/edición de una base (contenedor) o de una tabla dentro de una base. */
export function MetaFormDialog({
  target,
  item,
  baseId,
  onClose,
  onSaved,
}: {
  target: "base" | "table";
  item?: MetaItem;
  baseId?: Id;
  onClose: () => void;
  onSaved: (id: Id) => void;
}) {
  const [name, setName] = useState(item?.name ?? "");
  const [description, setDescription] = useState(item?.description ?? "");
  const [icon, setIcon] = useState(item?.icon ?? "database");
  const [color, setColor] = useState(item?.color ?? "blue");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const noun = target === "base" ? "base de datos" : "tabla";

  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      const data = { name: name.trim(), description, icon, color };
      let savedId: Id;
      if (target === "base") {
        const saved = item
          ? await invoke<{ id: Id }>("databases.bases.update", { id: item.id, data })
          : await invoke<{ id: Id }>("databases.bases.create", { data });
        savedId = saved.id;
      } else {
        const saved = item
          ? await invoke<{ id: Id }>("databases.update", { id: item.id, data })
          : await invoke<{ id: Id }>("databases.create", { data: { ...data, base_id: baseId } });
        savedId = saved.id;
      }
      onSaved(savedId);
      onClose();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Error desconocido");
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>{item ? `Editar ${noun}` : `Nueva ${noun}`}</DialogTitle>
        </DialogHeader>
        <div className="space-y-3">
          <div className="space-y-1.5">
            <Label>Nombre</Label>
            <Input
              autoFocus
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder={target === "base" ? "p. ej. Cine" : "p. ej. Actores"}
            />
          </div>
          <div className="space-y-1.5">
            <Label>Descripción</Label>
            <Input value={description} onChange={(e) => setDescription(e.target.value)} placeholder="Opcional" />
          </div>
          <div className="space-y-1.5">
            <Label>Icono</Label>
            <div className="flex flex-wrap gap-1.5">
              {Object.keys(DB_ICONS).map((k) => (
                <button
                  key={k}
                  onClick={() => setIcon(k)}
                  className={cn(
                    "flex h-8 w-8 items-center justify-center rounded-lg border cursor-pointer",
                    icon === k ? "border-primary bg-primary/15 text-primary" : "border-border text-muted-foreground hover:bg-muted",
                  )}
                  title={k}
                >
                  <DbIcon icon={k} />
                </button>
              ))}
            </div>
          </div>
          <div className="space-y-1.5">
            <Label>Color</Label>
            <div className="flex gap-1.5">
              {DB_COLORS.map((c) => (
                <button
                  key={c}
                  onClick={() => setColor(c)}
                  className={cn(
                    "h-6 w-6 rounded-full border-2 cursor-pointer",
                    dbColor(c).dot,
                    color === c ? "border-foreground" : "border-transparent",
                  )}
                  title={c}
                />
              ))}
            </div>
          </div>
          {error && <p className="rounded-lg bg-destructive/10 px-3 py-2 text-xs text-destructive">{error}</p>}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>Cancelar</Button>
          <Button onClick={() => void save()} disabled={busy || !name.trim()}>
            {busy ? "Guardando…" : item ? "Guardar" : `Crear ${noun}`}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
