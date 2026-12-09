import { useRef, useState } from "react";
import { Download, Loader2 } from "lucide-react";
import { invoke, ApiError } from "@/lib/api";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import type { DbBaseDetail } from "./types";

type Format = "json" | "sql" | "sqlite";

const MAX_TEXT_BYTES = 5 * 1024 * 1024;
const MAX_SQLITE_BYTES = 25 * 1024 * 1024;

const FORMAT_LABEL: Record<Format, string> = {
  json: "JSON de base de NEXUS",
  sql: "Dump SQL (CREATE TABLE / INSERT)",
  sqlite: "Archivo SQLite (solo lectura)",
};

function formatOf(filename: string): Format | null {
  const ext = filename.split(".").pop()?.toLowerCase() ?? "";
  if (ext === "json") return "json";
  if (ext === "sql") return "sql";
  if (["sqlite", "sqlite3", "db"].includes(ext)) return "sqlite";
  return null;
}

/** Base64 en bloques para no exceder la pila con archivos grandes. */
function bytesToBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

export function ImportBaseDialog({ onClose, onImported }: { onClose: () => void; onImported: (baseId: string) => void }) {
  const inputRef = useRef<HTMLInputElement>(null);
  const [file, setFile] = useState<File | null>(null);
  const [format, setFormat] = useState<Format | null>(null);
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const pick = (f: File | null) => {
    setError(null);
    setFile(f);
    if (!f) return setFormat(null);
    const fmt = formatOf(f.name);
    setFormat(fmt);
    setName(f.name.replace(/\.[^.]+$/, ""));
    if (!fmt) setError("Formato no reconocido. Usa .json, .sql, .sqlite, .sqlite3 o .db");
    const limit = fmt === "sqlite" ? MAX_SQLITE_BYTES : MAX_TEXT_BYTES;
    if (f.size > limit) setError(`El archivo supera el máximo de ${limit / (1024 * 1024)} MB`);
  };

  const submit = async () => {
    if (!file || !format) return;
    setBusy(true);
    setError(null);
    try {
      const params: Record<string, unknown> = { format, name: name.trim() || undefined };
      if (format === "sqlite") {
        params.content_base64 = bytesToBase64(new Uint8Array(await file.arrayBuffer()));
      } else {
        params.content = await file.text();
      }
      const detail = await invoke<DbBaseDetail>("databases.bases.import", params);
      onImported(detail.id);
      onClose();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "No se pudo importar el archivo");
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open onOpenChange={(o) => !o && !busy && onClose()}>
      <DialogContent className="max-w-lg">
        <DialogHeader>
          <DialogTitle>Importar base de datos</DialogTitle>
          <DialogDescription>
            Crea una base nueva con sus tablas, campos, relaciones y registros. Los SQL se leen sin ejecutarse:
            solo se interpretan CREATE TABLE e INSERT; los SQLite se abren en solo lectura.
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-3">
          <button
            type="button"
            onClick={() => inputRef.current?.click()}
            className="flex w-full cursor-pointer flex-col items-center gap-2 rounded-xl border border-dashed border-border px-4 py-6 text-center text-xs text-muted-foreground hover:bg-muted/40"
          >
            <Download className="h-5 w-5" />
            {file ? file.name : "Elige un archivo .json, .sql, .sqlite o .db"}
          </button>
          <input
            ref={inputRef}
            type="file"
            accept=".json,.sql,.sqlite,.sqlite3,.db"
            className="hidden"
            onChange={(e) => pick(e.target.files?.[0] ?? null)}
          />

          {format && (
            <p className="text-[11px] text-muted-foreground">Formato detectado: {FORMAT_LABEL[format]}</p>
          )}

          <div className="space-y-1.5">
            <Label>Nombre de la base</Label>
            <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="p. ej. Biblioteca" />
          </div>

          {error && <p className="rounded-lg bg-destructive/10 px-3 py-2 text-xs text-destructive">{error}</p>}
        </div>

        <DialogFooter>
          <Button variant="ghost" onClick={onClose} disabled={busy}>Cancelar</Button>
          <Button onClick={() => void submit()} disabled={busy || !file || !format || !!error || !name.trim()}>
            {busy && <Loader2 className="animate-spin" />} Importar
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
