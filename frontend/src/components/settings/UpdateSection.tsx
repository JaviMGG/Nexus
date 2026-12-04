import { useEffect, useState } from "react";
import { toast } from "sonner";
import { CheckCircle2, Loader2, RefreshCw, TriangleAlert } from "lucide-react";
import { getVersion } from "@tauri-apps/api/app";
import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { invoke, ApiError } from "@/lib/api";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";

type Status =
  | { kind: "idle" }
  | { kind: "checking" }
  | { kind: "current" }
  | { kind: "available"; update: Update }
  | { kind: "error"; message: string };

type Progress = { downloaded: number; total: number | null };

function isDesktop(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function errorText(e: unknown): string {
  if (e instanceof ApiError || e instanceof Error) return e.message;
  if (typeof e === "string") return e;
  return "Error desconocido";
}

export function UpdateSection() {
  const [currentVersion, setCurrentVersion] = useState<string | null>(null);
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [canSelfUpdate, setCanSelfUpdate] = useState(true);

  useEffect(() => {
    if (!isDesktop()) return;
    getVersion().then(setCurrentVersion).catch(() => setCurrentVersion(null));
    tauriInvoke<boolean>("can_self_update").then(setCanSelfUpdate).catch(() => setCanSelfUpdate(true));
  }, []);

  const searchUpdates = async () => {
    setStatus({ kind: "checking" });
    try {
      const update = await check();
      setStatus(update ? { kind: "available", update } : { kind: "current" });
    } catch (e) {
      setStatus({ kind: "error", message: errorText(e) });
    }
  };

  const install = async (update: Update) => {
    setConfirmOpen(false);
    setInstalling(true);
    setProgress({ downloaded: 0, total: null });
    try {
      await invoke<{ path: string }>("backup.create");
    } catch (e) {
      setInstalling(false);
      setProgress(null);
      toast.error("No se instaló la actualización", {
        description: `No se pudo crear la copia de seguridad previa: ${errorText(e)}`,
      });
      return;
    }
    try {
      let downloaded = 0;
      let total: number | null = null;
      await update.downloadAndInstall((event) => {
        if (event.event === "Started") {
          total = event.data.contentLength ?? null;
          setProgress({ downloaded: 0, total });
        } else if (event.event === "Progress") {
          downloaded += event.data.chunkLength;
          setProgress({ downloaded, total });
        }
      });
      toast.success("Actualización instalada", { description: "Reiniciando NEXUS…" });
      await relaunch();
    } catch (e) {
      setInstalling(false);
      setProgress(null);
      toast.error("No se pudo instalar la actualización", { description: errorText(e) });
    }
  };

  const percent =
    progress && progress.total ? Math.min(100, Math.round((progress.downloaded / progress.total) * 100)) : null;

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center gap-3">
        <Button
          size="sm"
          variant="outline"
          onClick={searchUpdates}
          disabled={!isDesktop() || status.kind === "checking" || installing}
        >
          {status.kind === "checking" ? <Loader2 className="animate-spin" /> : <RefreshCw />}
          Buscar actualizaciones
        </Button>
        {currentVersion && <span className="text-xs text-muted-foreground">Versión instalada: {currentVersion}</span>}
      </div>

      {!isDesktop() && (
        <p className="text-xs text-muted-foreground">
          Las actualizaciones solo están disponibles en la aplicación de escritorio.
        </p>
      )}

      {status.kind === "current" && (
        <p className="flex items-center gap-2 text-xs text-muted-foreground">
          <CheckCircle2 className="h-4 w-4 text-primary" /> Tienes la última versión de NEXUS.
        </p>
      )}

      {status.kind === "error" && (
        <p className="flex items-start gap-2 text-xs text-destructive">
          <TriangleAlert className="mt-px h-4 w-4 shrink-0" />
          <span>No se pudo buscar actualizaciones: {status.message}</span>
        </p>
      )}

      {status.kind === "available" && (
        <div className="max-w-2xl space-y-3 rounded-lg border border-border bg-card p-4 shadow-sm">
          <div>
            <p className="text-sm font-medium">Nueva versión disponible: {status.update.version}</p>
            {status.update.body && (
              <p className="mt-1 whitespace-pre-line text-[11px] text-muted-foreground">{status.update.body}</p>
            )}
          </div>
          {!canSelfUpdate ? (
            <p className="text-[11px] text-muted-foreground">
              Esta copia de NEXUS está instalada desde un paquete (.deb/.rpm) y no puede actualizarse desde la
              app. Descarga la versión nueva desde{" "}
              <span className="font-mono">github.com/JaviMGG/Nexus/releases</span> o usa la AppImage.
            </p>
          ) : installing ? (
            <div className="space-y-1.5">
              <div className="h-1.5 w-full overflow-hidden rounded-full bg-muted">
                <div
                  className="h-full bg-primary transition-all"
                  style={{ width: percent != null ? `${percent}%` : "100%" }}
                />
              </div>
              <p className="text-[11px] text-muted-foreground">
                {progress?.total == null || progress.downloaded < progress.total
                  ? `Descargando${percent != null ? ` (${percent}%)` : "…"}`
                  : "Instalando…"}
              </p>
            </div>
          ) : (
            <Button size="sm" onClick={() => setConfirmOpen(true)}>
              Instalar {status.update.version}
            </Button>
          )}
        </div>
      )}

      <p className="text-[11px] text-muted-foreground">
        Antes de instalar se crea una copia de seguridad de tus datos. La actualización sustituye solo el programa:
        tus tareas, proyectos, notas, conversaciones y ajustes se conservan.
      </p>

      {status.kind === "available" && canSelfUpdate && (
        <Dialog open={confirmOpen} onOpenChange={(o) => !installing && setConfirmOpen(o)}>
          <DialogContent className="max-w-md">
            <DialogHeader>
              <DialogTitle>Instalar NEXUS {status.update.version}</DialogTitle>
              <DialogDescription>
                NEXUS creará una copia de seguridad de tus datos, descargará la actualización y se reiniciará.
                Tus datos no se borran. Las automatizaciones se detendrán unos segundos durante el reinicio.
              </DialogDescription>
            </DialogHeader>
            <DialogFooter>
              <Button variant="outline" onClick={() => setConfirmOpen(false)}>Cancelar</Button>
              <Button onClick={() => install(status.update)}>Instalar y reiniciar</Button>
            </DialogFooter>
          </DialogContent>
        </Dialog>
      )}
    </div>
  );
}
