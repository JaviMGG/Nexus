import { useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { Check, CheckCheck, Clock, Download, LogOut, Paperclip, Send, Share2, UserPlus } from "lucide-react";
import { invoke, ApiError } from "@/lib/api";
import { cn, relativeTime } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { Textarea } from "@/components/ui/textarea";
import { ShareItemDialog, AddMemberDialog } from "./SocialDialogs";
import type { SocialConversation, SocialMessage } from "./types";

function toBase64(bytes: Uint8Array): string {
  let binary = "";
  for (let i = 0; i < bytes.length; i += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(binary);
}

function errorText(e: unknown, fallback: string) {
  return e instanceof ApiError ? e.message : fallback;
}

export function SocialChat({
  conversation,
  myId,
  onLeft,
}: {
  conversation: SocialConversation;
  myId: string | null;
  onLeft: () => void;
}) {
  const qc = useQueryClient();
  const [text, setText] = useState("");
  const [shareOpen, setShareOpen] = useState(false);
  const [addOpen, setAddOpen] = useState(false);
  const fileRef = useRef<HTMLInputElement>(null);
  const messages = useQuery({
    queryKey: ["social", "messages", conversation.id],
    queryFn: () => invoke<SocialMessage[]>("social.messages", { conversation_id: conversation.id, limit: 300 }),
    refetchInterval: 4000,
  });
  const refresh = () => qc.invalidateQueries({ queryKey: ["social"] });

  const send = useMutation({
    mutationFn: (body: string) => invoke("social.send_text", { conversation_id: conversation.id, text: body }),
    onSuccess: () => {
      setText("");
      void refresh();
    },
    onError: (e) => toast.error(errorText(e, "No se pudo enviar")),
  });

  const attach = useMutation({
    mutationFn: async (file: File) => {
      const data_base64 = toBase64(new Uint8Array(await file.arrayBuffer()));
      const meta = await invoke<{ id: string }>("files.save", {
        name: file.name,
        mime: file.type || "application/octet-stream",
        data_base64,
      });
      return invoke("social.send_file", { conversation_id: conversation.id, file_id: meta.id });
    },
    onSuccess: () => void refresh(),
    onError: (e) => toast.error(errorText(e, "No se pudo enviar el archivo")),
  });

  const importItem = useMutation({
    mutationFn: (messageId: string) => invoke<{ kind: string }>("social.import_item", { message_id: messageId }),
    onSuccess: (res) => toast.success(res.kind === "note" ? "Nota importada" : "Canvas importado"),
    onError: (e) => toast.error(errorText(e, "No se pudo importar")),
  });

  const leave = useMutation({
    mutationFn: () => invoke("social.leave_group", { conversation_id: conversation.id }),
    onSuccess: () => {
      toast.success("Has salido del grupo");
      void qc.invalidateQueries({ queryKey: ["social"] });
      onLeft();
    },
    onError: (e) => toast.error(errorText(e, "No se pudo salir del grupo")),
  });

  const sync = useMutation({
    mutationFn: () => invoke("social.sync"),
    onSuccess: () => void refresh(),
  });

  const isCreator = myId !== null && conversation.creator_id === myId;

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex flex-wrap items-center gap-2 border-b border-border px-4 py-3">
        <div className="min-w-0 flex-1">
          <h2 className="truncate text-sm font-semibold">{conversation.name}</h2>
          <p className="truncate text-xs text-muted-foreground">
            {conversation.kind === "group"
              ? conversation.members.map((m) => m.name).join(", ")
              : "Conversación directa cifrada"}
          </p>
        </div>
        {conversation.kind === "group" && isCreator && (
          <Button size="sm" variant="outline" onClick={() => setAddOpen(true)}>
            <UserPlus className="mr-1 h-4 w-4" /> Añadir
          </Button>
        )}
        {conversation.kind === "group" && !isCreator && (
          <Button
            size="sm"
            variant="ghost"
            disabled={leave.isPending}
            onClick={() => {
              if (window.confirm("¿Salir del grupo? Se borrará tu copia social de la conversación.")) {
                leave.mutate();
              }
            }}
          >
            <LogOut className="mr-1 h-4 w-4" /> Salir
          </Button>
        )}
        <Button size="sm" variant="ghost" onClick={() => sync.mutate()} disabled={sync.isPending}>
          Sincronizar
        </Button>
      </header>

      <div className="min-h-0 flex-1 space-y-2 overflow-auto p-4">
        {(messages.data ?? []).map((m) => (
          <div key={m.id} className={cn("flex", m.mine ? "justify-end" : "justify-start")}>
            <div
              className={cn(
                "max-w-[75%] rounded-2xl px-3 py-2 text-sm",
                m.mine ? "bg-primary text-primary-foreground" : "bg-muted",
              )}
            >
              {!m.mine && conversation.kind === "group" && (
                <p className="mb-0.5 text-xs font-medium opacity-70">
                  {conversation.members.find((x) => x.id === m.sender_id)?.name ?? "Miembro"}
                </p>
              )}
              <MessageBody message={m} onImport={(id) => importItem.mutate(id)} importing={importItem.isPending} />
              <div className="mt-1 flex items-center justify-end gap-1 text-[10px] opacity-70">
                <span>{relativeTime(m.created_at)}</span>
                {m.mine && <DeliveryIcon status={m.status} />}
              </div>
            </div>
          </div>
        ))}
        {messages.data?.length === 0 && (
          <p className="pt-10 text-center text-xs text-muted-foreground">Aún no hay mensajes. Escribe el primero.</p>
        )}
      </div>

      <footer className="flex items-end gap-2 border-t border-border p-3">
        <input
          ref={fileRef}
          type="file"
          className="hidden"
          onChange={(e) => {
            const file = e.target.files?.[0];
            e.target.value = "";
            if (file) attach.mutate(file);
          }}
        />
        <Button variant="ghost" size="icon" title="Adjuntar archivo" onClick={() => fileRef.current?.click()} disabled={attach.isPending}>
          <Paperclip className="h-4 w-4" />
        </Button>
        <Button variant="ghost" size="icon" title="Compartir de NEXUS" onClick={() => setShareOpen(true)}>
          <Share2 className="h-4 w-4" />
        </Button>
        <Textarea
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && text.trim()) {
              e.preventDefault();
              send.mutate(text);
            }
          }}
          rows={1}
          placeholder="Escribe un mensaje cifrado…"
          className="min-h-[40px] resize-none"
        />
        <Button onClick={() => send.mutate(text)} disabled={!text.trim() || send.isPending}>
          <Send className="h-4 w-4" />
        </Button>
      </footer>

      <ShareItemDialog open={shareOpen} onOpenChange={setShareOpen} conversationId={conversation.id} />
      {conversation.kind === "group" && (
        <AddMemberDialog open={addOpen} onOpenChange={setAddOpen} conversation={conversation} />
      )}
    </div>
  );
}

function DeliveryIcon({ status }: { status: SocialMessage["status"] }) {
  if (status === "delivered") return <CheckCheck className="h-3 w-3" aria-label="Entregado" />;
  if (status === "pending") return <Clock className="h-3 w-3" aria-label="Pendiente de entrega" />;
  return <Check className="h-3 w-3" />;
}

function MessageBody({
  message,
  onImport,
  importing,
}: {
  message: SocialMessage;
  onImport: (id: string) => void;
  importing: boolean;
}) {
  const p = message.payload;
  if (p.type === "text") return <p className="whitespace-pre-wrap break-words">{p.text}</p>;
  if (p.type === "file") {
    return (
      <div className="flex items-center gap-2">
        <Download className="h-4 w-4 shrink-0" />
        <span className="truncate">{p.name}</span>
        <Badge variant="outline" className="shrink-0 text-[10px]">
          {message.mine ? "Enviado" : "Guardado en Archivos"}
        </Badge>
      </div>
    );
  }
  if (p.type === "item") {
    return (
      <div className="space-y-1">
        <p className="text-xs opacity-70">{p.item_kind === "note" ? "Nota compartida" : "Canvas compartido"}</p>
        <p className="font-medium">{p.title}</p>
        {!message.mine && (
          <Button size="sm" variant="outline" disabled={importing} onClick={() => onImport(message.id)}>
            Importar a NEXUS
          </Button>
        )}
      </div>
    );
  }
  return null;
}
