import { useEffect, useState } from "react";
import { Eye, EyeOff, RefreshCw, Star } from "lucide-react";
import { invoke, ApiError } from "@/lib/api";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import type { PasswordOptions, PasswordStrength, VaultEntry } from "./types";

const DEFAULT_OPTIONS: PasswordOptions = { length: 20, upper: true, lower: true, digits: true, symbols: true };
const STRENGTH_COLOR = ["bg-destructive", "bg-destructive", "bg-warning", "bg-success", "bg-success"];

export function EntryDialog({
  entry,
  onClose,
  onSaved,
}: {
  entry: VaultEntry | null;
  onClose: () => void;
  onSaved: () => void;
}) {
  const [title, setTitle] = useState(entry?.title ?? "");
  const [username, setUsername] = useState(entry?.username ?? "");
  const [password, setPassword] = useState(entry?.password ?? "");
  const [url, setUrl] = useState(entry?.url ?? "");
  const [tags, setTags] = useState((entry?.tags ?? []).join(", "));
  const [notes, setNotes] = useState(entry?.notes ?? "");
  const [favorite, setFavorite] = useState(entry?.favorite ?? false);
  const [show, setShow] = useState(false);
  const [options, setOptions] = useState<PasswordOptions>(DEFAULT_OPTIONS);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [strength, setStrength] = useState<PasswordStrength | null>(null);
  useEffect(() => {
    if (!password) {
      setStrength(null);
      return;
    }
    let cancelled = false;
    const t = setTimeout(() => {
      invoke<PasswordStrength>("vault.strength", { password })
        .then((r) => !cancelled && setStrength(r))
        .catch(() => undefined);
    }, 150);
    return () => {
      cancelled = true;
      clearTimeout(t);
    };
  }, [password]);

  const generate = async () => {
    try {
      const r = await invoke<{ password: string }>("vault.generate", { options });
      setPassword(r.password);
      setShow(true);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "No se pudo generar la contraseña");
    }
  };

  const save = async () => {
    setBusy(true);
    setError(null);
    const data = {
      title: title.trim(),
      username,
      password,
      url: url.trim(),
      notes,
      tags: tags.split(",").map((t) => t.trim()).filter(Boolean),
      favorite,
    };
    try {
      if (entry) {
        await invoke("vault.update", { id: entry.id, data });
      } else {
        await invoke("vault.create", { data });
      }
      onSaved();
      onClose();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "No se pudo guardar");
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-lg">
        <DialogHeader>
          <DialogTitle>{entry ? "Editar entrada" : "Nueva entrada"}</DialogTitle>
        </DialogHeader>
        <div className="space-y-3">
          <div className="grid grid-cols-2 gap-3">
            <div className="space-y-1.5">
              <Label>Título</Label>
              <Input autoFocus value={title} onChange={(e) => setTitle(e.target.value)} placeholder="p. ej. Banco" />
            </div>
            <div className="space-y-1.5">
              <Label>Usuario o correo</Label>
              <Input value={username} onChange={(e) => setUsername(e.target.value)} />
            </div>
          </div>

          <div className="space-y-1.5">
            <Label>Contraseña</Label>
            <div className="flex gap-2">
              <Input
                type={show ? "text" : "password"}
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                className="font-mono"
              />
              <Button variant="outline" size="icon-sm" title={show ? "Ocultar" : "Mostrar"} onClick={() => setShow((v) => !v)}>
                {show ? <EyeOff /> : <Eye />}
              </Button>
            </div>
            {password && strength && (
              <div className="flex items-center gap-2 text-[11px] text-muted-foreground">
                <div className="flex h-1.5 flex-1 gap-1">
                  {[0, 1, 2, 3].map((i) => (
                    <span
                      key={i}
                      className={cn("flex-1 rounded-full", i < strength.score ? STRENGTH_COLOR[strength.score] : "bg-muted")}
                    />
                  ))}
                </div>
                <span>{strength.label}</span>
              </div>
            )}
            <div className="flex flex-wrap items-center gap-2 rounded-lg border border-border bg-muted/40 p-2 text-xs">
              <span className="text-muted-foreground">Generar:</span>
              <Input
                type="number"
                min={8}
                max={128}
                value={options.length}
                onChange={(e) => setOptions((o) => ({ ...o, length: Number(e.target.value) || 8 }))}
                className="h-7 w-16 text-xs"
              />
              {(["upper", "lower", "digits", "symbols"] as const).map((k) => (
                <label key={k} className="flex items-center gap-1 cursor-pointer">
                  <input type="checkbox" checked={options[k]} onChange={(e) => setOptions((o) => ({ ...o, [k]: e.target.checked }))} />
                  {{ upper: "Mayús.", lower: "Minús.", digits: "Números", symbols: "Símbolos" }[k]}
                </label>
              ))}
              <Button size="sm" variant="outline" className="ml-auto h-7 text-xs" onClick={() => void generate()}>
                <RefreshCw /> Generar
              </Button>
            </div>
          </div>

          <div className="grid grid-cols-2 gap-3">
            <div className="space-y-1.5">
              <Label>Web o servicio</Label>
              <Input value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://…" />
            </div>
            <div className="space-y-1.5">
              <Label>Etiquetas</Label>
              <Input value={tags} onChange={(e) => setTags(e.target.value)} placeholder="trabajo, banco" />
            </div>
          </div>
          <div className="space-y-1.5">
            <Label>Notas</Label>
            <Textarea rows={3} value={notes} onChange={(e) => setNotes(e.target.value)} />
          </div>
          <button
            type="button"
            onClick={() => setFavorite((v) => !v)}
            className={cn("flex items-center gap-1.5 text-xs cursor-pointer", favorite ? "text-warning" : "text-muted-foreground")}
          >
            <Star className={cn("h-3.5 w-3.5", favorite && "fill-current")} /> {favorite ? "Favorita" : "Marcar como favorita"}
          </button>
          {error && <p className="rounded-lg bg-destructive/10 px-3 py-2 text-xs text-destructive">{error}</p>}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>Cancelar</Button>
          <Button onClick={() => void save()} disabled={busy || !title.trim()}>
            {busy ? "Guardando…" : "Guardar"}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
