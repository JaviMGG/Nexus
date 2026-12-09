import { useState } from "react";
import { KeyRound, Loader2, ShieldAlert } from "lucide-react";
import { invoke, ApiError } from "@/lib/api";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import type { VaultStatus } from "./types";

export function VaultSetupForm({ onDone }: { onDone: () => void }) {
  const [master, setMaster] = useState("");
  const [confirm, setConfirm] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const valid = master.length >= 8 && master === confirm;

  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      await invoke<VaultStatus>("vault.setup", { master });
      onDone();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "No se pudo crear la bóveda");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="mx-auto mt-10 max-w-md space-y-4 rounded-xl border border-border bg-card p-6 shadow-sm">
      <div className="flex items-center gap-3">
        <span className="flex h-10 w-10 items-center justify-center rounded-lg bg-primary/15 text-primary">
          <KeyRound className="h-5 w-5" />
        </span>
        <div>
          <h2 className="text-sm font-semibold">Crea tu bóveda</h2>
          <p className="text-xs text-muted-foreground">Elige una contraseña maestra para cifrar tus contraseñas.</p>
        </div>
      </div>
      <div className="flex gap-2 rounded-lg border border-warning/40 bg-warning/10 p-3 text-xs">
        <ShieldAlert className="mt-0.5 h-4 w-4 shrink-0 text-warning" />
        <span>
          NEXUS no guarda tu contraseña maestra ni puede recuperarla. Si la olvidas, las entradas
          cifradas no se podrán abrir.
        </span>
      </div>
      <div className="space-y-1.5">
        <Label>Contraseña maestra</Label>
        <Input type="password" autoFocus value={master} onChange={(e) => setMaster(e.target.value)} placeholder="Mínimo 8 caracteres" />
      </div>
      <div className="space-y-1.5">
        <Label>Repite la contraseña maestra</Label>
        <Input type="password" value={confirm} onChange={(e) => setConfirm(e.target.value)} />
      </div>
      {confirm && master !== confirm && <p className="text-xs text-destructive">Las contraseñas no coinciden.</p>}
      {error && <p className="rounded-lg bg-destructive/10 px-3 py-2 text-xs text-destructive">{error}</p>}
      <Button className="w-full" disabled={!valid || busy} onClick={() => void submit()}>
        {busy && <Loader2 className="animate-spin" />} Crear bóveda
      </Button>
    </div>
  );
}

export function VaultUnlockForm({ onDone }: { onDone: () => void }) {
  const [master, setMaster] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      await invoke<VaultStatus>("vault.unlock", { master });
      setMaster("");
      onDone();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "No se pudo desbloquear");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="mx-auto mt-10 max-w-md space-y-4 rounded-xl border border-border bg-card p-6 shadow-sm">
      <div className="flex items-center gap-3">
        <span className="flex h-10 w-10 items-center justify-center rounded-lg bg-primary/15 text-primary">
          <KeyRound className="h-5 w-5" />
        </span>
        <div>
          <h2 className="text-sm font-semibold">Bóveda bloqueada</h2>
          <p className="text-xs text-muted-foreground">Introduce tu contraseña maestra para ver tus contraseñas.</p>
        </div>
      </div>
      <form
        className="space-y-3"
        onSubmit={(e) => {
          e.preventDefault();
          if (master && !busy) void submit();
        }}
      >
        <Input type="password" autoFocus value={master} onChange={(e) => setMaster(e.target.value)} placeholder="Contraseña maestra" />
        {error && <p className="rounded-lg bg-destructive/10 px-3 py-2 text-xs text-destructive">{error}</p>}
        <Button type="submit" className="w-full" disabled={!master || busy}>
          {busy && <Loader2 className="animate-spin" />} Desbloquear
        </Button>
      </form>
    </div>
  );
}
