import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { Copy } from "lucide-react";
import { invoke, ApiError } from "@/lib/api";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle, DialogDescription } from "@/components/ui/dialog";
import type { SocialContact, SocialConversation } from "./types";

type Props = { open: boolean; onOpenChange: (open: boolean) => void };

function errorText(e: unknown, fallback: string) {
  return e instanceof ApiError ? e.message : fallback;
}

export function InviteDialog({ open, onOpenChange }: Props) {
  const [code, setCode] = useState<string | null>(null);
  const create = useMutation({
    mutationFn: () => invoke<{ code: string }>("social.invite"),
    onSuccess: (res) => setCode(res.code),
    onError: (e) => toast.error(errorText(e, "No se pudo crear la invitación")),
  });
  const close = (next: boolean) => {
    if (!next) setCode(null);
    onOpenChange(next);
  };
  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Invitar a un amigo</DialogTitle>
          <DialogDescription>
            Envía este código por el medio que prefieras. Sirve una sola vez. Tu amigo debe tener NEXUS
            abierto cuando lo acepte.
          </DialogDescription>
        </DialogHeader>
        {code ? (
          <div className="space-y-2">
            <Textarea readOnly value={code} rows={4} className="font-mono text-xs" />
            <Button
              variant="outline"
              className="w-full"
              onClick={() => {
                void navigator.clipboard.writeText(code);
                toast.success("Código copiado");
              }}
            >
              <Copy className="mr-2 h-4 w-4" /> Copiar código
            </Button>
          </div>
        ) : (
          <DialogFooter>
            <Button onClick={() => create.mutate()} disabled={create.isPending}>
              Generar código
            </Button>
          </DialogFooter>
        )}
      </DialogContent>
    </Dialog>
  );
}

export function AcceptInviteDialog({ open, onOpenChange }: Props) {
  const qc = useQueryClient();
  const [code, setCode] = useState("");
  const accept = useMutation({
    mutationFn: () => invoke<SocialContact>("social.accept", { code: code.trim() }),
    onSuccess: (c) => {
      toast.success(`Ahora hablas con ${c.name}`);
      setCode("");
      void qc.invalidateQueries({ queryKey: ["social"] });
      onOpenChange(false);
    },
    onError: (e) => toast.error(errorText(e, "No se pudo aceptar la invitación")),
  });
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Aceptar invitación</DialogTitle>
          <DialogDescription>Pega el código que te ha enviado tu amigo.</DialogDescription>
        </DialogHeader>
        <Textarea value={code} onChange={(e) => setCode(e.target.value)} rows={4} className="font-mono text-xs" />
        <DialogFooter>
          <Button disabled={!code.trim() || accept.isPending} onClick={() => accept.mutate()}>
            Añadir contacto
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export function NewGroupDialog({
  open,
  onOpenChange,
  onCreated,
}: Props & { onCreated: (conv: SocialConversation) => void }) {
  const qc = useQueryClient();
  const [name, setName] = useState("");
  const [picked, setPicked] = useState<string[]>([]);
  const contacts = useQuery({
    queryKey: ["social", "contacts"],
    queryFn: () => invoke<SocialContact[]>("social.contacts"),
    enabled: open,
  });
  const create = useMutation({
    mutationFn: () => invoke<SocialConversation>("social.create_group", { name, member_ids: picked }),
    onSuccess: (conv) => {
      toast.success("Grupo creado");
      setName("");
      setPicked([]);
      void qc.invalidateQueries({ queryKey: ["social"] });
      onCreated(conv);
      onOpenChange(false);
    },
    onError: (e) => toast.error(errorText(e, "No se pudo crear el grupo")),
  });
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Nuevo grupo</DialogTitle>
          <DialogDescription>Solo puedes añadir a tus contactos.</DialogDescription>
        </DialogHeader>
        <div className="space-y-2">
          <Label htmlFor="group-name">Nombre</Label>
          <Input id="group-name" value={name} onChange={(e) => setName(e.target.value)} maxLength={60} />
        </div>
        <div className="space-y-2">
          <Label>Miembros</Label>
          {contacts.data?.length ? (
            contacts.data.map((c) => (
              <label key={c.id} className="flex items-center gap-2 text-sm">
                <input
                  type="checkbox"
                  checked={picked.includes(c.id)}
                  onChange={(e) =>
                    setPicked((p) => (e.target.checked ? [...p, c.id] : p.filter((id) => id !== c.id)))
                  }
                />
                {c.name}
              </label>
            ))
          ) : (
            <p className="text-xs text-muted-foreground">Todavía no tienes contactos.</p>
          )}
        </div>
        <DialogFooter>
          <Button disabled={!name.trim() || picked.length === 0 || create.isPending} onClick={() => create.mutate()}>
            Crear grupo
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export function AddMemberDialog({
  open,
  onOpenChange,
  conversation,
}: Props & { conversation: SocialConversation }) {
  const qc = useQueryClient();
  const contacts = useQuery({
    queryKey: ["social", "contacts"],
    queryFn: () => invoke<SocialContact[]>("social.contacts"),
    enabled: open,
  });
  const memberIds = new Set(conversation.members.map((m) => m.id));
  const candidates = (contacts.data ?? []).filter((c) => !memberIds.has(c.id));
  const add = useMutation({
    mutationFn: (peerId: string) =>
      invoke("social.add_member", { conversation_id: conversation.id, peer_id: peerId }),
    onSuccess: () => {
      toast.success("Miembro añadido");
      void qc.invalidateQueries({ queryKey: ["social"] });
      onOpenChange(false);
    },
    onError: (e) => toast.error(errorText(e, "No se pudo añadir al miembro")),
  });
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Añadir miembro</DialogTitle>
          <DialogDescription>Los miembros anteriores reciben la clave del nuevo y viceversa.</DialogDescription>
        </DialogHeader>
        <div className="space-y-2">
          {candidates.length ? (
            candidates.map((c) => (
              <Button key={c.id} variant="outline" className="w-full justify-start" onClick={() => add.mutate(c.id)}>
                {c.name}
              </Button>
            ))
          ) : (
            <p className="text-xs text-muted-foreground">No hay contactos que añadir.</p>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}

export function ShareItemDialog({
  open,
  onOpenChange,
  conversationId,
}: Props & { conversationId: string }) {
  const qc = useQueryClient();
  const notes = useQuery({
    queryKey: ["notes", "social-share"],
    queryFn: () => invoke<{ id: string; title: string }[]>("notes.list", { filter: {} }),
    enabled: open,
  });
  const canvases = useQuery({
    queryKey: ["canvases", "social-share"],
    queryFn: () => invoke<{ id: string; name: string }[]>("canvas.list"),
    enabled: open,
  });
  const share = useMutation({
    mutationFn: (item: { kind: "note" | "canvas"; id: string }) =>
      invoke("social.send_item", { conversation_id: conversationId, item_kind: item.kind, ref_id: item.id }),
    onSuccess: () => {
      toast.success("Elemento compartido");
      void qc.invalidateQueries({ queryKey: ["social"] });
      onOpenChange(false);
    },
    onError: (e) => toast.error(errorText(e, "No se pudo compartir")),
  });
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Compartir de NEXUS</DialogTitle>
          <DialogDescription>Tu amigo recibe una copia cifrada y decide si la importa.</DialogDescription>
        </DialogHeader>
        <div className="max-h-80 space-y-1 overflow-auto">
          <p className="text-xs font-medium text-muted-foreground">Notas</p>
          {(notes.data ?? []).slice(0, 50).map((n) => (
            <Button key={n.id} variant="ghost" className="w-full justify-start" onClick={() => share.mutate({ kind: "note", id: n.id })}>
              {n.title}
            </Button>
          ))}
          <p className="pt-2 text-xs font-medium text-muted-foreground">Canvas</p>
          {(canvases.data ?? []).map((c) => (
            <Button key={c.id} variant="ghost" className="w-full justify-start" onClick={() => share.mutate({ kind: "canvas", id: c.id })}>
              {c.name}
            </Button>
          ))}
        </div>
      </DialogContent>
    </Dialog>
  );
}
