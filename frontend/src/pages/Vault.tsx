import { useEffect, useMemo, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { Copy, KeyRound, Lock, Pencil, Plus, Search, Star, Trash2, UserRound } from "lucide-react";
import { invoke, ApiError } from "@/lib/api";
import { cn, relativeTime } from "@/lib/utils";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import { EmptyState } from "@/components/ui/empty-state";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { EntryDialog } from "@/components/vault/EntryDialog";
import { VaultSetupForm, VaultUnlockForm } from "@/components/vault/VaultGate";
import type { VaultEntry, VaultEntryView, VaultStatus } from "@/components/vault/types";

const CLIPBOARD_CLEAR_MS = 20_000;
const IDLE_LOCK_MS = 15 * 60_000;

/** Copia un secreto y lo borra del portapapeles pasado un rato (si no se ha copiado otra cosa). */
let clipboardToken = 0;
async function copySecret(text: string, label: string) {
  await navigator.clipboard.writeText(text);
  const token = ++clipboardToken;
  toast.success(`${label} copiado`, { description: "Se borrará del portapapeles en 20 s" });
  setTimeout(() => {
    if (token === clipboardToken) void navigator.clipboard.writeText("").catch(() => undefined);
  }, CLIPBOARD_CLEAR_MS);
}

export function VaultPage() {
  const qc = useQueryClient();
  const status = useQuery({
    queryKey: ["vault", "status"],
    queryFn: () => invoke<VaultStatus>("vault.status"),
  });

  if (status.isLoading) {
    return (
      <div className="mx-auto max-w-[1000px] space-y-3 p-6">
        <Skeleton className="h-10 w-64 rounded-xl" />
        <Skeleton className="h-40 w-full rounded-xl" />
      </div>
    );
  }
  const refresh = () => qc.invalidateQueries({ queryKey: ["vault"] });

  if (!status.data?.initialized) {
    return <div className="p-6"><VaultSetupForm onDone={refresh} /></div>;
  }
  if (!status.data.unlocked) {
    return <div className="p-6"><VaultUnlockForm onDone={refresh} /></div>;
  }
  return <VaultUnlocked onLocked={refresh} />;
}

function VaultUnlocked({ onLocked }: { onLocked: () => void }) {
  const qc = useQueryClient();
  const [search, setSearch] = useState("");
  const [editing, setEditing] = useState<VaultEntry | "new" | null>(null);
  const [deleting, setDeleting] = useState<VaultEntryView | null>(null);
  const lastActivity = useRef(Date.now());

  const list = useQuery({
    queryKey: ["vault", "list"],
    queryFn: () => invoke<VaultEntryView[]>("vault.list"),
  });

  const lockNow = async () => {
    try {
      await invoke("vault.lock");
    } finally {
      onLocked();
    }
  };

  // Bloqueo por inactividad en la interfaz (el backend también expira la sesión).
  useEffect(() => {
    const bump = () => (lastActivity.current = Date.now());
    const events = ["pointerdown", "keydown", "wheel"] as const;
    events.forEach((ev) => window.addEventListener(ev, bump));
    const timer = setInterval(() => {
      if (Date.now() - lastActivity.current > IDLE_LOCK_MS) void lockNow();
    }, 30_000);
    return () => {
      events.forEach((ev) => window.removeEventListener(ev, bump));
      clearInterval(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const handleError = (e: unknown, fallback: string) => {
    if (e instanceof ApiError && e.code === "vault_locked") {
      toast.error("La bóveda se ha bloqueado");
      onLocked();
      return;
    }
    toast.error(e instanceof ApiError ? e.message : fallback);
  };

  const toggleFavorite = useMutation({
    mutationFn: (e: VaultEntryView) => invoke("vault.update", { id: e.id, data: { favorite: !e.favorite } }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ["vault", "list"] }),
    onError: (e) => handleError(e, "No se pudo actualizar"),
  });

  const remove = useMutation({
    mutationFn: (id: string) => invoke("vault.delete", { id }),
    onSuccess: () => {
      toast.success("Entrada eliminada");
      setDeleting(null);
      qc.invalidateQueries({ queryKey: ["vault", "list"] });
    },
    onError: (e) => handleError(e, "No se pudo eliminar"),
  });

  const openForEdit = async (e: VaultEntryView) => {
    try {
      const full = await invoke<VaultEntry>("vault.get", { id: e.id });
      setEditing(full);
    } catch (err) {
      handleError(err, "No se pudo abrir la entrada");
    }
  };

  const copyPassword = async (e: VaultEntryView) => {
    try {
      const full = await invoke<VaultEntry>("vault.get", { id: e.id });
      await copySecret(full.password, "Contraseña");
    } catch (err) {
      handleError(err, "No se pudo copiar");
    }
  };

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    const items = (list.data ?? []).filter((e) =>
      !q ||
      e.title.toLowerCase().includes(q) ||
      e.username.toLowerCase().includes(q) ||
      e.url.toLowerCase().includes(q) ||
      e.tags.some((t) => t.toLowerCase().includes(q)),
    );
    return items.sort((a, b) => Number(b.favorite) - Number(a.favorite) || a.title.localeCompare(b.title));
  }, [list.data, search]);

  return (
    <div className="mx-auto max-w-[1000px] space-y-4 p-6 animate-fade-in">
      <div className="flex flex-wrap items-center gap-3">
        <div className="min-w-0 flex-1">
          <h1 className="flex items-center gap-2 text-lg font-semibold tracking-tight">
            <KeyRound className="h-5 w-5 text-primary" /> Contraseñas
          </h1>
          <p className="text-xs text-muted-foreground">
            {list.data?.length ?? 0} entrada(s) · cifradas en tu equipo · se bloquean tras 15 min sin uso
          </p>
        </div>
        <Button variant="outline" size="sm" onClick={() => void lockNow()}>
          <Lock className="h-3.5 w-3.5" /> Bloquear
        </Button>
        <Button size="sm" onClick={() => setEditing("new")}>
          <Plus className="h-3.5 w-3.5" /> Nueva entrada
        </Button>
      </div>

      <div className="relative">
        <Search className="absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-muted-foreground" />
        <Input value={search} onChange={(e) => setSearch(e.target.value)} placeholder="Buscar por título, usuario, web o etiqueta…" className="pl-8" />
      </div>

      {list.isLoading ? (
        <div className="space-y-2">
          {Array.from({ length: 4 }).map((_, i) => <Skeleton key={i} className="h-16 rounded-xl" />)}
        </div>
      ) : filtered.length === 0 ? (
        <EmptyState
          icon={KeyRound}
          title={search ? "Sin resultados" : "Todavía no tienes contraseñas guardadas"}
          description={search ? undefined : "Añade tu primera entrada; la contraseña se cifra antes de guardarse."}
          action={!search ? <Button size="sm" onClick={() => setEditing("new")}>Nueva entrada</Button> : undefined}
        />
      ) : (
        <ul className="divide-y divide-border overflow-hidden rounded-xl border border-border bg-card">
          {filtered.map((e) => (
            <li key={e.id} className="group flex items-center gap-3 px-4 py-3 hover:bg-muted/40">
              <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-primary/10 text-primary">
                <KeyRound className="h-4 w-4" />
              </span>
              <div className="min-w-0 flex-1">
                <p className="flex items-center gap-2 truncate text-sm font-medium">
                  {e.title}
                  {e.favorite && <Star className="h-3 w-3 fill-current text-warning" />}
                </p>
                <p className="flex flex-wrap items-center gap-2 truncate text-xs text-muted-foreground">
                  {e.username && <span className="flex items-center gap-1"><UserRound className="h-3 w-3" />{e.username}</span>}
                  {e.url && <span className="truncate">{e.url}</span>}
                  {e.tags.map((t) => <Badge key={t} variant="outline" className="px-1.5 py-0 text-[9px]">{t}</Badge>)}
                </p>
              </div>
              <span className="hidden shrink-0 text-[11px] text-muted-foreground sm:block">{relativeTime(e.updated_at)}</span>
              <div className={cn("flex shrink-0 items-center gap-1 opacity-0 transition-opacity group-hover:opacity-100 focus-within:opacity-100")}>
                <Button size="icon-sm" variant="ghost" title="Copiar usuario" disabled={!e.username} onClick={() => void copySecret(e.username, "Usuario")}>
                  <UserRound />
                </Button>
                <Button size="icon-sm" variant="ghost" title="Copiar contraseña" onClick={() => void copyPassword(e)}>
                  <Copy />
                </Button>
                <Button size="icon-sm" variant="ghost" title={e.favorite ? "Quitar de favoritas" : "Marcar como favorita"} onClick={() => toggleFavorite.mutate(e)}>
                  <Star className={cn(e.favorite && "fill-current text-warning")} />
                </Button>
                <Button size="icon-sm" variant="ghost" title="Editar" onClick={() => void openForEdit(e)}>
                  <Pencil />
                </Button>
                <Button size="icon-sm" variant="ghost" className="text-destructive" title="Eliminar" onClick={() => setDeleting(e)}>
                  <Trash2 />
                </Button>
              </div>
            </li>
          ))}
        </ul>
      )}

      {editing && (
        <EntryDialog
          entry={editing === "new" ? null : editing}
          onClose={() => setEditing(null)}
          onSaved={() => qc.invalidateQueries({ queryKey: ["vault", "list"] })}
        />
      )}

      {deleting && (
        <Dialog open onOpenChange={(o) => !o && setDeleting(null)}>
          <DialogContent className="max-w-md">
            <DialogHeader>
              <DialogTitle>¿Eliminar «{deleting.title}»?</DialogTitle>
            </DialogHeader>
            <p className="text-xs text-muted-foreground">Se borrará la contraseña guardada. Esta acción no se puede deshacer desde aquí.</p>
            <DialogFooter>
              <Button variant="ghost" onClick={() => setDeleting(null)}>Cancelar</Button>
              <Button variant="destructive" disabled={remove.isPending} onClick={() => remove.mutate(deleting.id)}>
                <Trash2 className="h-3.5 w-3.5" /> Eliminar
              </Button>
            </DialogFooter>
          </DialogContent>
        </Dialog>
      )}
    </div>
  );
}
