import { useState } from "react";
import { Link2, Loader2 } from "lucide-react";
import { invoke, ApiError } from "@/lib/api";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import type { DbBaseDetail } from "./types";

type Engine = "sqlite" | "postgres" | "mysql";

const ENGINES: { id: Engine; label: string; placeholder: string; hint: string }[] = [
  {
    id: "sqlite",
    label: "SQLite",
    placeholder: "sqlite:///ruta/a/base.db",
    hint: "Archivo local existente. Se abre en solo lectura.",
  },
  {
    id: "postgres",
    label: "PostgreSQL",
    placeholder: "postgres://usuario:clave@servidor:5432/base",
    hint: "Servidor PostgreSQL accesible desde este equipo.",
  },
  {
    id: "mysql",
    label: "MySQL / MariaDB",
    placeholder: "mysql://usuario:clave@servidor:3306/base",
    hint: "Servidor MySQL o MariaDB accesible desde este equipo.",
  },
];

export function ConnectUrlDialog({ onClose, onConnected }: { onClose: () => void; onConnected: (baseId: string) => void }) {
  const [engine, setEngine] = useState<Engine>("postgres");
  const [url, setUrl] = useState("");
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const current = ENGINES.find((e) => e.id === engine) ?? ENGINES[0];

  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      const detail = await invoke<DbBaseDetail>("databases.bases.connect_url", {
        engine,
        url: url.trim(),
        name: name.trim() || undefined,
      });
      onConnected(detail.id);
      onClose();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "No se pudo conectar a la base de datos");
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open onOpenChange={(o) => !o && !busy && onClose()}>
      <DialogContent className="max-w-lg">
        <DialogHeader>
          <DialogTitle>Conectar por URL</DialogTitle>
          <DialogDescription>
            Elige el tipo de base y su URL de conexión. NEXUS copia el esquema y los datos (solo lectura) a una base nueva.
            La URL y la contraseña no se guardan.
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-4">
          <div className="space-y-1.5">
            <Label>Tipo de base de datos</Label>
            <div className="grid grid-cols-3 gap-2" role="group" aria-label="Tipo de base de datos">
              {ENGINES.map((e) => (
                <button
                  key={e.id}
                  type="button"
                  aria-pressed={engine === e.id}
                  disabled={busy}
                  onClick={() => {
                    setEngine(e.id);
                    setError(null);
                  }}
                  className={cn(
                    "rounded-lg border px-3 py-2 text-xs font-medium transition-colors",
                    engine === e.id
                      ? "border-primary bg-primary/10 text-foreground"
                      : "border-border text-muted-foreground hover:bg-muted/40",
                  )}
                >
                  {e.label}
                </button>
              ))}
            </div>
            <p className="text-[11px] text-muted-foreground">{current.hint}</p>
          </div>

          <div className="space-y-1.5">
            <Label htmlFor="db-url">URL de conexión</Label>
            <Input
              id="db-url"
              value={url}
              onChange={(e) => setUrl(e.target.value)}
              placeholder={current.placeholder}
              autoComplete="off"
              spellCheck={false}
            />
            <p className="text-[11px] text-muted-foreground">
              Formato: <code>{current.placeholder}</code>. Codifica como %XX los caracteres especiales de la contraseña.
            </p>
          </div>

          <div className="space-y-1.5">
            <Label htmlFor="db-url-name">Nombre de la base (opcional)</Label>
            <Input
              id="db-url-name"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="Por defecto, el nombre de la base o del fichero"
            />
          </div>

          {error && <p className="rounded-lg bg-destructive/10 px-3 py-2 text-xs text-destructive">{error}</p>}
        </div>

        <DialogFooter>
          <Button variant="ghost" onClick={onClose} disabled={busy}>Cancelar</Button>
          <Button onClick={() => void submit()} disabled={busy || !url.trim()}>
            {busy ? <Loader2 className="animate-spin" /> : <Link2 className="h-3.5 w-3.5" />} Conectar e importar
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
