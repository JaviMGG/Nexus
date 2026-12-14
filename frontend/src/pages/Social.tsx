import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { Lock, MessageSquareLock, Plus, UserPlus, Users, Wifi, WifiOff } from "lucide-react";
import { invoke } from "@/lib/api";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Skeleton } from "@/components/ui/skeleton";
import { SocialSetupForm, SocialUnlockForm } from "@/components/social/SocialSetup";
import { AcceptInviteDialog, InviteDialog, NewGroupDialog } from "@/components/social/SocialDialogs";
import { SocialChat } from "@/components/social/SocialChat";
import type { SocialConversation, SocialStatus } from "@/components/social/types";

export function SocialPage() {
  const qc = useQueryClient();
  const status = useQuery({
    queryKey: ["social", "status"],
    queryFn: () => invoke<SocialStatus>("social.status"),
    refetchInterval: 15_000,
  });

  if (status.isLoading) {
    return (
      <div className="mx-auto max-w-[1000px] space-y-3 p-6">
        <Skeleton className="h-10 w-64 rounded-xl" />
        <Skeleton className="h-40 w-full rounded-xl" />
      </div>
    );
  }
  const refresh = () => qc.invalidateQueries({ queryKey: ["social"] });

  if (!status.data?.initialized) {
    return (
      <div className="p-6">
        <SocialSetupForm onDone={refresh} />
      </div>
    );
  }
  if (!status.data.unlocked) {
    return (
      <div className="p-6">
        <SocialUnlockForm onDone={refresh} />
      </div>
    );
  }
  return <SocialWorkspace online={status.data.online} myId={status.data.node_id} />;
}

function SocialWorkspace({ online, myId }: { online: boolean; myId: string | null }) {
  const qc = useQueryClient();
  const lock = useMutation({
    mutationFn: () => invoke("social.lock"),
    onSuccess: () => void qc.invalidateQueries({ queryKey: ["social"] }),
  });
  const [selected, setSelected] = useState<string | null>(null);
  const [inviteOpen, setInviteOpen] = useState(false);
  const [acceptOpen, setAcceptOpen] = useState(false);
  const [groupOpen, setGroupOpen] = useState(false);
  const conversations = useQuery({
    queryKey: ["social", "conversations"],
    queryFn: () => invoke<SocialConversation[]>("social.conversations"),
  });
  const current = conversations.data?.find((c) => c.id === selected) ?? null;

  return (
    <div className="grid h-full min-h-0 grid-cols-1 md:grid-cols-[280px_1fr]">
      <aside className="flex min-h-0 flex-col border-r border-border">
        <div className="flex items-center gap-2 border-b border-border px-3 py-3">
          {online ? <Wifi className="h-4 w-4 text-emerald-500" /> : <WifiOff className="h-4 w-4 text-muted-foreground" />}
          <span className="flex-1 text-xs text-muted-foreground">{online ? "Conectado" : "Conectando…"}</span>
          <Button size="icon" variant="ghost" title="Bloquear Social" onClick={() => lock.mutate()}>
            <Lock className="h-4 w-4" />
          </Button>
        </div>
        <div className="flex flex-wrap gap-1 border-b border-border p-2">
          <Button size="sm" variant="ghost" onClick={() => setInviteOpen(true)}>
            <UserPlus className="mr-1 h-4 w-4" /> Invitar
          </Button>
          <Button size="sm" variant="ghost" onClick={() => setAcceptOpen(true)}>
            <Plus className="mr-1 h-4 w-4" /> Aceptar
          </Button>
          <Button size="sm" variant="ghost" onClick={() => setGroupOpen(true)}>
            <Users className="mr-1 h-4 w-4" /> Grupo
          </Button>
        </div>
        <div className="min-h-0 flex-1 overflow-auto">
          {conversations.isLoading && <Skeleton className="m-3 h-12 rounded-lg" />}
          {conversations.data?.length === 0 && (
            <EmptyState
              icon={MessageSquareLock}
              title="Sin conversaciones"
              description="Invita a un amigo o acepta un código para empezar."
            />
          )}
          {conversations.data?.map((c) => (
            <button
              key={c.id}
              onClick={() => setSelected(c.id)}
              className={cn(
                "flex w-full items-center gap-2 px-3 py-2.5 text-left text-sm hover:bg-muted",
                selected === c.id && "bg-muted",
              )}
            >
              {c.kind === "group" ? <Users className="h-4 w-4 shrink-0" /> : <MessageSquareLock className="h-4 w-4 shrink-0" />}
              <span className="truncate">{c.name}</span>
            </button>
          ))}
        </div>
      </aside>

      <section className="min-h-0">
        {current ? (
          <SocialChat key={current.id} conversation={current} myId={myId} onLeft={() => setSelected(null)} />
        ) : (
          <EmptyState icon={MessageSquareLock} title="Elige una conversación" description="Los mensajes se cifran en tu equipo antes de salir." />
        )}
      </section>

      <InviteDialog open={inviteOpen} onOpenChange={setInviteOpen} />
      <AcceptInviteDialog open={acceptOpen} onOpenChange={setAcceptOpen} />
      <NewGroupDialog
        open={groupOpen}
        onOpenChange={setGroupOpen}
        onCreated={(conv) => {
          setSelected(conv.id);
          toast.message(`Grupo «${conv.name}» listo`);
        }}
      />
    </div>
  );
}
