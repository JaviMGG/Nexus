import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { Lock, MessageSquareLock } from "lucide-react";
import { invoke, ApiError } from "@/lib/api";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Card } from "@/components/ui/card";
import type { SocialStatus } from "./types";

type VaultState = { initialized: boolean; unlocked: boolean };

const MIN_PASSPHRASE = 8;

function errorText(e: unknown, fallback: string) {
  return e instanceof ApiError ? e.message : fallback;
}

function useVaultState() {
  return useQuery({
    queryKey: ["vault", "status"],
    queryFn: () => invoke<VaultState>("vault.status"),
  });
}

export function SocialSetupForm({ onDone }: { onDone: () => void }) {
  const [name, setName] = useState("");
  const [passphrase, setPassphrase] = useState("");
  const [confirm, setConfirm] = useState("");
  const [vaultMaster, setVaultMaster] = useState("");
  const vault = useVaultState();
  const creatingVault = vault.data !== undefined && !vault.data.initialized;
  const blockedByVault = vault.data?.initialized === true && !vault.data.unlocked;

  const setup = useMutation({
    mutationFn: () =>
      invoke<SocialStatus>("social.setup", {
        name,
        passphrase,
        ...(creatingVault ? { vault_master: vaultMaster } : {}),
      }),
    onSuccess: () => {
      toast.success("Social activado");
      onDone();
    },
    onError: (e) => toast.error(errorText(e, "No se pudo crear la identidad")),
  });

  const valid =
    name.trim() !== "" &&
    passphrase.length >= MIN_PASSPHRASE &&
    passphrase === confirm &&
    (!creatingVault || vaultMaster !== "") &&
    !blockedByVault;

  return (
    <Card className="mx-auto max-w-md space-y-4 p-6">
      <div className="flex items-center gap-3">
        <div className="flex h-10 w-10 items-center justify-center rounded-xl bg-muted">
          <MessageSquareLock className="h-5 w-5" />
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
      <div className="space-y-2">
        <Label htmlFor="social-passphrase">Contraseña de Social</Label>
        <Input
          id="social-passphrase"
          type="password"
          value={passphrase}
          onChange={(e) => setPassphrase(e.target.value)}
          placeholder="Mínimo 8 caracteres"
        />
        <Input
          type="password"
          aria-label="Repite la contraseña"
          value={confirm}
          onChange={(e) => setConfirm(e.target.value)}
          placeholder="Repítela"
        />
      </div>
      {creatingVault && (
        <div className="space-y-2">
          <Label htmlFor="social-vault-master">Contraseña de Contraseñas</Label>
          <Input
            id="social-vault-master"
            type="password"
            value={vaultMaster}
            onChange={(e) => setVaultMaster(e.target.value)}
          />
          <p className="text-xs text-muted-foreground">
            Aún no tienes bóveda de contraseñas: se creará con esta contraseña.
          </p>
        </div>
      )}
      {blockedByVault && (
        <p className="rounded-md bg-muted p-2 text-xs">
          Desbloquea Contraseñas para guardar la contraseña de Social en su bóveda.
        </p>
      )}
      <p className="text-xs text-muted-foreground">
        La contraseña de Social se guardará en Contraseñas (entrada «Social»), así que siempre podrás
        consultarla desde ahí y Social se desbloqueará sola.
      </p>
      <Button className="w-full" disabled={!valid || setup.isPending} onClick={() => setup.mutate()}>
        Crear identidad
      </Button>
    </Card>
  );
}

export function SocialUnlockForm({ onDone }: { onDone: () => void }) {
  const qc = useQueryClient();
  const [passphrase, setPassphrase] = useState("");
  const [vaultMaster, setVaultMaster] = useState("");
  const vault = useVaultState();
  const vaultLocked = vault.data?.initialized === true && !vault.data.unlocked;
  const saved = useQuery({
    queryKey: ["social", "saved-passphrase", vault.data?.unlocked],
    queryFn: () => invoke<{ passphrase: string | null }>("social.saved_passphrase"),
    enabled: vault.data?.unlocked === true,
  });

  useEffect(() => {
    if (saved.data?.passphrase) setPassphrase(saved.data.passphrase);
  }, [saved.data]);

  const unlock = useMutation({
    mutationFn: () =>
      invoke<SocialStatus>("social.unlock", {
        passphrase: passphrase || undefined,
        vault_master: vaultMaster || undefined,
      }),
    onSuccess: () => {
      setPassphrase("");
      setVaultMaster("");
      void qc.invalidateQueries({ queryKey: ["vault"] });
      onDone();
    },
    onError: (e) => toast.error(errorText(e, "No se pudo desbloquear")),
  });

  return (
    <Card className="mx-auto max-w-md space-y-4 p-6">
      <div className="flex items-center gap-3">
        <Lock className="h-6 w-6 text-muted-foreground" />
        <div>
          <h2 className="text-sm font-semibold">Social está bloqueado</h2>
          <p className="text-xs text-muted-foreground">Introduce la contraseña de Social para leer y enviar mensajes.</p>
        </div>
      </div>
      {vaultLocked && (
        <div className="space-y-2">
          <Label htmlFor="social-unlock-vault">Contraseña de Contraseñas</Label>
          <Input
            id="social-unlock-vault"
            type="password"
            value={vaultMaster}
            onChange={(e) => setVaultMaster(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && vaultMaster) unlock.mutate();
            }}
          />
          <p className="text-xs text-muted-foreground">
            Con ella se desbloquea Contraseñas y Social rellena su contraseña automáticamente.
          </p>
        </div>
      )}
      <Input
        type="password"
        aria-label="Contraseña de Social"
        value={passphrase}
        onChange={(e) => setPassphrase(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (passphrase || vaultMaster)) unlock.mutate();
        }}
      />
      <Button
        className="w-full"
        disabled={(!passphrase && !vaultMaster) || unlock.isPending}
        onClick={() => unlock.mutate()}
      >
        Desbloquear
      </Button>
    </Card>
  );
}
