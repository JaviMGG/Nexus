import { useState } from "react";
import { useMutation } from "@tanstack/react-query";
import { toast } from "sonner";
import { Users } from "lucide-react";
import { invoke, ApiError } from "@/lib/api";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Card } from "@/components/ui/card";
import type { SocialStatus } from "./types";

export function SocialSetupForm({ onDone }: { onDone: () => void }) {
  const [name, setName] = useState("");

  const setup = useMutation({
    mutationFn: () => invoke<SocialStatus>("social.setup", { name }),
    onSuccess: () => {
      toast.success("Social activado");
      onDone();
    },
    onError: (e) => toast.error(e instanceof ApiError ? e.message : "No se pudo crear la identidad"),
  });

  return (
    <Card className="mx-auto max-w-md space-y-4 p-6">
      <div className="flex items-center gap-3">
        <div className="flex h-10 w-10 items-center justify-center rounded-xl bg-muted">
          <Users className="h-5 w-5" />
        </div>
        <div>
          <h2 className="text-sm font-semibold">Activa Social</h2>
          <p className="text-xs text-muted-foreground">
            Mensajes cifrados de extremo a extremo entre NEXUS, sin servidor ni cuentas.
          </p>
        </div>
      </div>
      <div className="space-y-2">
        <Label htmlFor="social-name">Tu nombre para tus amigos</Label>
        <Input id="social-name" value={name} onChange={(e) => setName(e.target.value)} maxLength={60} />
      </div>
      <Button className="w-full" disabled={name.trim() === "" || setup.isPending} onClick={() => setup.mutate()}>
        Crear identidad
      </Button>
    </Card>
  );
}
