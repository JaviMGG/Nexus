import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router-dom";
import {
  AlertTriangle,
  BookOpen,
  Bot,
  CheckCircle2,
  ChevronDown,
  CookingPot,
  Database,
  HelpCircle,
  Info,
  KeyRound,
  Keyboard,
  Mail,
  PenTool,
  RefreshCw,
  ShieldCheck,
  Sparkles,
  Table2,
  Wifi,
  WifiOff,
  Workflow,
  XCircle,
  Zap,
} from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { invoke, ApiError, apiUrl } from "@/lib/api";
import type { AiStatus, MailAccount, SettingsPayload } from "@/lib/types";
import { cn } from "@/lib/utils";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";

const APP_VERSION = "0.1.6";

// ---------------------------------------------------------------------------
// Piezas reutilizables
// ---------------------------------------------------------------------------

function Section({ icon: Icon, title, children, id }: { icon: LucideIcon; title: string; children: React.ReactNode; id?: string }) {
  return (
    <section id={id} className="scroll-mt-6">
      <h2 className="mb-3 flex items-center gap-2 text-base font-semibold tracking-tight">
        <span className="flex h-7 w-7 items-center justify-center rounded-lg bg-primary/15">
          <Icon className="h-4 w-4 text-primary" />
        </span>
        {title}
      </h2>
      <div className="space-y-3 pl-9 text-sm leading-relaxed text-muted-foreground">{children}</div>
    </section>
  );
}

function Faq({ q, children }: { q: string; children: React.ReactNode }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="rounded-lg border border-border bg-card">
      <button
        className="flex w-full items-center gap-2 px-3 py-2.5 text-left text-sm font-medium text-foreground cursor-pointer"
        onClick={() => setOpen((v) => !v)}
      >
        <HelpCircle className="h-4 w-4 shrink-0 text-muted-foreground" />
        <span className="flex-1">{q}</span>
        <ChevronDown className={cn("h-4 w-4 shrink-0 text-muted-foreground transition-transform", open && "rotate-180")} />
      </button>
      {open && <div className="border-t border-border/60 px-3 py-2.5 text-sm leading-relaxed text-muted-foreground animate-fade-in">{children}</div>}
    </div>
  );
}

function Feature({ icon: Icon, title, children, to }: { icon: LucideIcon; title: string; children: React.ReactNode; to: string }) {
  return (
    <Link to={to} className="block rounded-xl border border-border bg-card p-3 shadow-sm transition-colors hover:bg-muted/50">
      <p className="flex items-center gap-2 text-sm font-semibold text-foreground">
        <Icon className="h-4 w-4 text-primary" /> {title}
      </p>
      <p className="mt-1 text-xs leading-relaxed text-muted-foreground">{children}</p>
    </Link>
  );
}

// ---------------------------------------------------------------------------
// Diagnóstico en vivo
// ---------------------------------------------------------------------------

function Diagnostics() {
  const settings = useQuery({ queryKey: ["settings"], queryFn: () => invoke<SettingsPayload>("settings.get") });
  const mailAccounts = useQuery({ queryKey: ["mail-accounts"], queryFn: () => invoke<MailAccount[]>("mail.accounts.list") });
  const health = useQuery({
    queryKey: ["about-health"],
    queryFn: async () => {
      const url = await apiUrl("/api/health");
      const res = await fetch(url);
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      return res.json() as Promise<{ service: string; status: string; version: string }>;
    },
    refetchInterval: 30000,
    retry: 1,
  });

  const ai: AiStatus | undefined = settings.data?.ai_status;
  const providers = settings.data?.providers ?? [];
  const enabledProviders = providers.filter((p) => p.enabled);

  const Row = ({ ok, warn, label, detail }: { ok?: boolean; warn?: boolean; label: string; detail: string }) => (
    <li className="flex items-start gap-2.5 rounded-lg border border-border bg-card px-3 py-2.5">
      {ok ? (
        <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0 text-success" />
      ) : warn ? (
        <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-warning" />
      ) : (
        <XCircle className="mt-0.5 h-4 w-4 shrink-0 text-destructive" />
      )}
      <div className="min-w-0">
        <p className="text-sm font-medium text-foreground">{label}</p>
        <p className="text-xs text-muted-foreground">{detail}</p>
      </div>
    </li>
  );

  return (
    <div className="space-y-2">
      {settings.isLoading || health.isLoading || mailAccounts.isLoading ? (
        <>
          <Skeleton className="h-14 rounded-lg" />
          <Skeleton className="h-14 rounded-lg" />
          <Skeleton className="h-14 rounded-lg" />
          <Skeleton className="h-14 rounded-lg" />
          <Skeleton className="h-14 rounded-lg" />
        </>
      ) : (
        <ul className="space-y-2">
          <Row
            ok={health.isSuccess}
            label="Servicio local de NEXUS"
            detail={
              health.isSuccess
                ? `Funcionando correctamente (versión ${health.data.version}). Tus datos se guardan en este equipo.`
                : "No responde. Cierra y vuelve a abrir NEXUS; si usas el modo web, comprueba que el servicio esté arrancado."
            }
          />
          <Row
            ok={ai?.state === "connected"}
            warn={ai?.state !== "connected"}
            label="Inteligencia artificial"
            detail={
              ai?.state === "connected"
                ? `Conectada a ${ai.provider ?? "proveedor"} (${ai.model ?? "modelo"}). Los agentes y el modo IA están disponibles.`
                : ai?.state === "error"
                  ? `El proveedor respondió con error: ${ai.message ?? "sin detalle"}. Revisa la API key y el modelo en Ajustes → Inteligencia Artificial.`
                  : "Sin proveedor conectado. No pasa nada: todo lo manual — incluidas automatizaciones locales, Canvas, Bases de datos y Comidas — sigue funcionando. Para activar la IA, ve a Ajustes → Inteligencia Artificial."
            }
          />
          <Row
            ok={enabledProviders.length > 0 && enabledProviders.every((p) => p.api_key_set)}
            warn={enabledProviders.length === 0}
            label={`Proveedores configurados (${providers.length})`}
            detail={
              enabledProviders.length === 0
                ? "No hay ningún proveedor activo. Puedes añadir uno compatible OpenAI (Qwen, OpenAI, etc.) con su API key."
                : enabledProviders.map((p) => `${p.name}${p.api_key_set ? "" : " (falta API key)"}`).join(", ")
            }
          />
          <Row
            ok={settings.data?.app.automations.enabled !== false}
            warn={settings.data?.app.automations.enabled === false}
            label="Automatizaciones"
            detail={
              settings.data?.app.automations.enabled === false
                ? "Pausadas: ninguna automatización se ejecutará hasta que se reactiven."
                : `En marcha, con disparadores temporales y de evento (incluido «Correo recibido»). Límite diario de IA: ${(settings.data?.app.automations.daily_token_limit ?? 0).toLocaleString("es-ES")} tokens. ${settings.data?.app.automations.run_in_background ? "Aunque cierres la ventana, NEXUS sigue trabajando desde el iconito junto al reloj y sus avisos llegan como notificaciones del sistema." : "Solo trabajan con la ventana abierta. Si quieres que sigan al cerrar, activa «Que NEXUS siga trabajando aunque cierres la ventana» en Ajustes → Automatizaciones."}`
            }
          />
          <Row
            ok={(mailAccounts.data?.length ?? 0) > 0}
            warn={(mailAccounts.data?.length ?? 0) === 0}
            label={`Correo (${mailAccounts.data?.length ?? 0} cuentas)`}
            detail={
              (mailAccounts.data?.length ?? 0) === 0
                ? "No hay cuentas conectadas. Añade una cuenta IMAP/SMTP con contraseña de aplicación en Ajustes → Correo para usar el disparador «Correo recibido» y las acciones enviar/responder."
                : `Conectadas: ${mailAccounts.data?.map((a) => a.name).join(", ")}. El motor comprueba los buzones en segundo plano y guarda contraseñas y estado IMAP solo en este equipo.`
            }
          />
          <Row
            ok
            label="Herramientas (Canvas · Bases de datos · Comidas · Contraseñas)"
            detail="Disponibles y 100% locales: no dependen de Internet ni de la IA. Sus datos e imágenes se guardan en este equipo y se incluyen en las copias de seguridad (la bóveda de contraseñas va cifrada; la exportación JSON no la incluye)."
          />
        </ul>
      )}
      <div className="flex items-center gap-2">
        <Button
          size="sm"
          variant="outline"
          onClick={() => {
            settings.refetch();
            health.refetch();
          }}
        >
          <RefreshCw /> Volver a comprobar
        </Button>
        <Button size="sm" variant="outline" asChild>
          <Link to="/settings"><Zap /> Ir a Ajustes</Link>
        </Button>
      </div>
    </div>
  );
}

// ---------------------------------------------------------------------------
// Página
// ---------------------------------------------------------------------------

export function AboutPage() {
  return (
    <div className="mx-auto max-w-[900px] space-y-8 p-6 animate-fade-in">
      <header>
        <div className="flex items-center gap-3">
          <img src="/logo.png" alt="NEXUS" className="h-11 w-11 rounded-xl object-cover shadow-sm" />
          <div>
            <h1 className="text-xl font-semibold tracking-tight">NEXUS</h1>
            <p className="text-xs text-muted-foreground">
              Centro de control personal · versión {APP_VERSION} ·{" "}
              <Badge variant="secondary">100% local</Badge>{" "}
              <Badge variant="success">Funciona sin IA</Badge>
            </p>
          </div>
        </div>
        <p className="mt-3 text-sm leading-relaxed text-muted-foreground">
          NEXUS es tu <b className="text-foreground">segundo cerebro</b>: reúne tareas, proyectos, calendario y notas
          en un solo sitio, añade herramientas potentes — <b className="text-foreground">Canvas</b> (pizarra infinita),{" "}
          <b className="text-foreground">Bases de datos</b> personalizadas, <b className="text-foreground">Comidas</b>{" "}
          (recetas, menús y compra), <b className="text-foreground">Correo</b> (IMAP/SMTP) y un{" "}
          <b className="text-foreground">Gestor de contraseñas</b> (bóveda cifrada) — y puede trabajar por ti
          gracias a agentes de IA y al <b className="text-foreground">Centro de Automatizaciones</b>: varios
          disparadores, nodos visuales y reglas que respetan tus permisos.
          Todo vive en <b className="text-foreground">tu equipo</b>: no hay servidores de NEXUS ni cuentas que crear,
          y tus datos no salen del ordenador salvo cuando tú conectas un proveedor de IA o una cuenta de correo.
          La IA es opcional: sin ella, NEXUS sigue funcionando al 100% en modo manual.
        </p>
        <div className="mt-3 rounded-xl border border-primary/20 bg-primary/5 px-4 py-3 text-sm leading-relaxed text-muted-foreground">
          <p>
            <b className="text-foreground">Actualización reciente · Bases de datos y contraseñas:</b> las bases de
            datos ahora se organizan por <b className="text-foreground">bases</b> que agrupan tablas relacionadas,
            con vista <b className="text-foreground">Esquema</b> para ver y conectar tablas (PK/FK) e
            importación/exportación de una base completa desde JSON, SQL (dump) o SQLite (los SQL se interpretan, nunca
            se ejecutan; los SQLite se abren en solo lectura). Además, NEXUS incorpora el{" "}
            <Link to="/vault" className="text-primary underline-offset-2 hover:underline font-medium text-foreground">
              Gestor de contraseñas
            </Link>{" "}
            (bóveda local): acceso con contraseña maestra, cifrado en tu equipo (Argon2id + XChaCha20-Poly1305),
            generador, bloqueo automático por inactividad y auditoría sin exponer secretos. Las contraseñas no se
            envían a la IA ni a servidores externos. <span className="text-xs">(La vista Esquema de bases de datos
            sigue recibiendo ajustes menores.)</span>
          </p>
        </div>
      </header>

      <Section icon={Sparkles} title="Qué puedes hacer" id="funciones">
        <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
          <Feature icon={CheckCircle2} title="Tareas y proyectos" to="/tasks">
            Organiza pendientes con prioridades, fechas, etiquetas y subtareas; agrúpalas en proyectos con progreso
            automático. Vista lista o tablero Kanban.
          </Feature>
          <Feature icon={BookOpen} title="Notas" to="/knowledge">
            Notas, ideas, documentos y enlaces con editor Markdown y búsqueda instantánea de texto completo.
          </Feature>
          <Feature icon={Database} title="Calendario" to="/calendar">
            Vista mensual de eventos con horas, colores y ubicación; superposición opcional de tareas con fecha límite.
          </Feature>
          <Feature icon={Keyboard} title="Captura rápida (Ctrl/⌘ + K)" to="/inbox">
            Escribe cualquier cosa desde cualquier pantalla: NEXUS detecta si es una tarea o una nota y la guarda.
            Con IA, extrae fecha y prioridad; sin IA, usa reglas locales en español.
          </Feature>
          <Feature icon={Bot} title="Chat y agentes de IA" to="/agents">
            Conversa con un asistente o lanza agentes especializados (planificador, gestor de proyectos, conocimiento,
            investigador, ejecutor) que usan herramientas reales sobre tus datos.
          </Feature>
          <Feature icon={Workflow} title="Automatizaciones" to="/automations">
            Varios disparadores por flujo: horarios (diario, semanal, mensual, intervalo, una vez) y eventos como
            tarea creada/completada/vencida, proyecto, nota, idea o agente terminado. Lienzo de nodos con acciones,
            agente IA, IF/ELSE, espera, notificación y fin; plantillas y modos Local / IA / Híbrido.
          </Feature>
          <Feature icon={Mail} title="Correo conectado" to="/settings">
            Añade cuentas IMAP/SMTP con contraseña de aplicación. El disparador «Correo recibido» filtra por cuenta,
            carpeta, remitente o asunto, y los nodos pueden enviar o responder correos usando plantillas con
            {" {{campos}} "} del evento. Contraseñas y estado de buzón se guardan solo en tu equipo.
          </Feature>
          <Feature icon={ShieldCheck} title="Control total" to="/activity">
            Cada cambio queda auditado y se puede deshacer. Las acciones sensibles piden tu autorización explícita.
            Copias de seguridad y exportación completas desde Ajustes.
          </Feature>
          <Feature icon={PenTool} title="Canvas" to="/canvas">
            Pizarra infinita para organizar ideas: notas adhesivas, formas, flechas, imágenes y figuras de actor,
            con referencias vivas a tus tareas, proyectos, notas, bases de datos y recetas. Grupos, capas,
            deshacer/rehacer, autoguardado, 7 plantillas (incluye casos de uso) y exportación PNG/SVG/JSON.
          </Feature>
          <Feature icon={Table2} title="Bases de datos" to="/databases">
            Crea tus propias bases tipo Airtable sin programar: bases que agrupan tablas relacionadas, 17 tipos de
            campo, relaciones, fórmulas seguras, 5 vistas (tabla, kanban, galería, calendario, lista), vista{" "}
            <b>Esquema</b> con tablas y relaciones, e import/export CSV/JSON y de bases completas (JSON, SQL o SQLite).
            8 plantillas.
          </Feature>
          <Feature icon={CookingPot} title="Comidas" to="/meals">
            Recetario con fotos y raciones ajustables, menú semanal con drag&drop, lista de la compra automática
            que suma ingredientes y agrupa por categorías, y despensa con caducidades y «¿qué puedo cocinar?».
          </Feature>
        </div>
      </Section>

      <Separator />

      <Section icon={Wifi} title="Diagnóstico: por qué puede fallar algo" id="diagnostico">
        <p>
          Este panel comprueba en vivo el estado de tu instalación. Si algo no funciona como esperas, empieza por aquí:
        </p>
        <Diagnostics />
      </Section>

      <Separator />

      <Section icon={HelpCircle} title="Preguntas frecuentes y problemas típicos" id="faq">
        <div className="space-y-2">
          <Faq q="Pone «Sin IA». ¿La app está rota?">
            No. Significa que no hay ningún proveedor de IA conectado, y es un estado perfectamente normal:
            tareas, proyectos, notas, calendario, búsqueda, copias de seguridad y automatizaciones en modo{" "}
            <b>Local</b> funcionan igual. Para activar la IA: <Link to="/settings" className="text-primary underline-offset-2 hover:underline">Ajustes → Inteligencia Artificial</Link>,
            añade un proveedor compatible OpenAI (por ejemplo Qwen vía DashScope) con su API key y pulsa{" "}
            <b>Probar conexión</b>.
          </Faq>
          <Faq q="El chat no responde o un agente falla con error de proveedor">
            Casi siempre es una de estas causas: API key incorrecta o caducada, nombre de modelo mal escrito
            (debe ser el identificador exacto que te da tu proveedor), o falta de conexión a Internet. Ve a{" "}
            <Link to="/settings" className="text-primary underline-offset-2 hover:underline">Ajustes</Link> y usa{" "}
            <b>Probar conexión</b>: te dirá el error real (por ejemplo, 401 = clave inválida). Tus datos nunca se
            pierden por un fallo de IA: la operación simplemente no se ejecuta.
          </Faq>
          <Faq q="Una automatización no se ejecuta">
            Comprueba en este orden: 1) que esté <b>activada</b> (interruptor en Mis automatizaciones); 2) que NEXUS
            esté <b>en marcha</b> — con la ventana abierta, o en la bandeja del sistema si activaste
            «Que NEXUS siga trabajando aunque cierres la ventana» (Ajustes → Automatizaciones); 3) su <b>modo</b>: si es IA o
            Híbrido y no hay proveedor, los pasos inteligentes se omiten o quedan pendientes (el modo Local nunca
            necesita IA); 4) el <b>disparador</b>: los eventos ocurren al crear/completar cosas, y los horarios usan la
             zona horaria configurada; 5) el <b>historial</b>: cada intento queda registrado con su error exacto.
          </Faq>
          <Faq q="¿Qué disparadores y nodos puedo usar en una automatización?">
            Puedes añadir varios disparadores a la vez: <b>Programación temporal</b> (diaria, semanal, mensual,
            intervalo o una vez) y eventos de dominio — tarea creada/completada/modificada/vencida, proyecto creado
            o con estado cambiado, nota o idea guardada, objetivo creado, agente terminado y <b>Correo recibido</b>.
            Todos llevan al mismo punto de entrada del flujo. En el lienzo tienes una sola paleta <b>Nodos</b>: el
            desplegable de triggers y los nodos <b>Acción</b>, <b>Agente IA</b>, <b>IF/ELSE</b>, <b>Espera</b>,
            <b>Notificación</b> y <b>Fin</b>. Para quitar un disparador, elimina su nodo: sus conexiones no se guardan
            como aristas borrables.
          </Faq>
          <Faq q="¿Cómo conecto mi correo y qué puedo hacer con él?">
            Ve a <Link to="/settings" className="text-primary underline-offset-2 hover:underline">Ajustes → Correo</Link>
            y añade servidor IMAP/SMTP, usuario y <b>contraseña de aplicación</b> (no OAuth). Después puedes usar el
            disparador <b>Correo recibido</b> con filtros exactos — cuenta, carpeta, asunto, fecha — o contiene para
            remitente/asunto, y las acciones <b>enviar</b> o <b>responder</b>. Los mensajes se comprueban
            periódicamente en segundo plano; la contraseña se guarda como secreto local y nunca se muestra ni se
            exporta. Para Gmail u Outlook usa una contraseña de aplicación específica, no la contraseña web.
          </Faq>
          <Faq q="Escribí una fecha límite y me sale un error de formato">
            Los campos de fecha de los nodos (por ejemplo <b>Fecha límite</b> en crear tarea) aceptan{" "}
            <b>YYYY-MM-DD</b> —p. ej. <code className="rounded bg-muted px-1 text-[11px]">2026-12-31</code>— o
            RFC3339 con hora y zona. Si escribes <code className="rounded bg-muted px-1 text-[11px]">31/12/2026</code>,
            verás el error en rojo y la automatización no se guardará. Si usas {"{{due_date}}"} para tomar la fecha
            del evento, se permite: se validará al ejecutarse con el dato real.
          </Faq>
          <Faq q="Una automatización se quedó «Esperando autorización»">
            Es una acción sensible (borrar, encadenar, o marcada como «pedir autorización») esperando tu decisión.
            Ve a <Link to="/automations" className="text-primary underline-offset-2 hover:underline">Automatizaciones → Historial</Link>{" "}
            y pulsa <b>Autorizar</b> o <b>Rechazar</b>. Si nadie decide en 48 horas, caduca sola y la ejecución continúa
            sin esa acción. Nada se ejecuta a tus espaldas.
          </Faq>
          <Faq q="Creé una tarea/nota y la automatización no saltó">
            Los disparadores de evento reaccionan a las operaciones hechas desde la app (crear tarea, completar,
            crear proyecto, guardar idea, recibir correo…). Si la automatización se activó <i>después</i> del evento,
            no se ejecuta retroactivamente. Puedes lanzarla manualmente con <b>Ejecutar</b> o <b>Probar</b> (la prueba
            no modifica datos).
          </Faq>
          <Faq q="¿Dónde están mis datos? ¿Se suben a algún sitio?">
            Todo se guarda en un archivo SQLite <b>en tu equipo</b> (con permisos restringidos). Nada se envía a
            servidores de NEXUS: no existen. Lo único que puede salir de tu ordenador son las peticiones al proveedor
            de IA que tú configures, y solo cuando usas funciones de IA. Las API keys se guardan únicamente en el
            backend local y nunca se muestran ni se exportan.
          </Faq>
          <Faq q="¿Cómo hago una copia de seguridad o muevo mis datos a otro equipo?">
            <Link to="/settings" className="text-primary underline-offset-2 hover:underline">Ajustes → Datos</Link>:
            crea copias consistentes en caliente, expórtalas o restaura una copia. También hay exportación JSON
            completa (sin credenciales). En modo escritorio los datos están en{" "}
            <code className="rounded bg-muted px-1 text-[11px]">~/.local/share/app.nexus.desktop/</code>; en modo web,
            en <code className="rounded bg-muted px-1 text-[11px]">~/.local/share/nexus/</code>.
          </Faq>
          <Faq q="La ventana se ve en blanco o no carga">
            Si usas la app de escritorio, ciérrala y vuelve a abrirla (el servicio local arranca con ella). Si usas el
            modo web, comprueba que el servicio esté corriendo (<code className="rounded bg-muted px-1 text-[11px]">nexus-server</code>)
            y abre <code className="rounded bg-muted px-1 text-[11px]">http://127.0.0.1:47800</code>. El panel de
            diagnóstico de arriba te dice si el servicio responde.
          </Faq>
          <Faq q="¿Puedo usar otro modelo que no sea Qwen?">
            Sí. NEXUS habla el protocolo compatible OpenAI: sirve Qwen (DashScope), OpenAI y cualquier endpoint
            compatible (incluidos modelos locales tipo Ollama/LM Studio con pasarela compatible). Solo cambia la
            base URL, el modelo y la clave en Ajustes.
          </Faq>
          <Faq q="¿Las automatizaciones funcionan con la ventana cerrada?">
            Sí, si activas <b>Ajustes → Automatizaciones → «Que NEXUS siga trabajando aunque cierres la ventana»</b>: al cerrar la
            ventana, NEXUS queda en la bandeja del sistema (junto al reloj) y el motor sigue ejecutando
            automatizaciones. Clic en el icono de la bandeja para reabrir; clic derecho → Salir para cerrar de
            verdad. En Linux la bandeja necesita el paquete <code className="rounded bg-muted px-1 text-[11px]">libayatana-appindicator3</code>.
            En modo web, el servicio <code className="rounded bg-muted px-1 text-[11px]">nexus-server</code> ya corre
            en segundo plano por naturaleza. Si NEXUS estuvo completamente cerrado, los disparos perdidos se
            descartan de forma segura y se reprograman (nunca se ejecutan en tromba al abrir).
          </Faq>
          <Faq q="¿Qué es el modo Híbrido de una automatización?">
            Ejecuta primero todo lo que se puede hacer con reglas locales (sin gastar tokens) y usa la IA solo en los
            pasos que la necesitan. Si el proveedor no está disponible, lo local se ejecuta igual y lo inteligente
            queda registrado como «pendiente de IA» en el historial. La falta de IA nunca bloquea el motor.
          </Faq>
          <Faq q="Un agente hizo algo que no quería. ¿Puedo deshacerlo?">
            Sí. Cada modificación de un agente o automatización queda en{" "}
            <Link to="/activity" className="text-primary underline-offset-2 hover:underline">Actividad → Auditoría</Link>{" "}
            con un botón <b>Deshacer</b> que restaura el estado anterior. Además, puedes restringir los permisos
            (Ajustes → Permisos) o poner las automatizaciones en «pedir autorización» para que nada se ejecute sin tu visto bueno.
          </Faq>
          <Faq q="¿Canvas, Bases de datos y Comidas necesitan IA?">
            No. Los tres módulos funcionan al 100% sin proveedor y sin conexión: crear, editar, organizar,
            importar/exportar y planificar es todo local. La IA solo añade extras opcionales (generar mapas
            mentales, proponer estructuras de base de datos, sugerir recetas o menús) y siempre como{" "}
            <b>propuestas que tú revisas y confirmas</b>: nunca modifica nada por su cuenta. Si no hay
            proveedor, verás un aviso claro y el resto sigue funcionando.
          </Faq>
          <Faq q="En la lista de la compra, ¿por qué no se suman gramos con kilos?">
            Es deliberado: NEXUS <b>nunca convierte ni mezcla unidades distintas</b> (g ≠ kg, ml ≠ l, ud ≠ g)
            para no darte cantidades erróneas. Los ingredientes con el mismo nombre y la misma unidad se suman;
            si las unidades difieren, aparecen como líneas separadas. Puedes editar las cantidades a mano.
            Lo mismo aplica al escalado de raciones: multiplica cantidades, no cambia unidades.
          </Faq>
          <Faq q="¿Dónde se guardan las imágenes que subo a recetas, canvas o bases de datos?">
            En tu equipo: los archivos viven en la carpeta de datos de NEXUS (<code className="rounded bg-muted px-1 text-[11px]">files/</code>,
            permisos restringidos) y la base de datos solo guarda la referencia. Máximo 25 MB por archivo.
            Se incluyen en las copias de seguridad SQLite; la exportación JSON incluye los metadatos.
          </Faq>
          <Faq q="Cerré el canvas y al volver no puedo deshacer. ¿Se perdió algo?">
            No se perdió nada: el canvas se <b>autoguarda</b> mientras trabajas (verás «Guardado» arriba).
            Lo que no persiste entre sesiones es la <b>pila de deshacer/rehacer</b>: al reabrir, el contenido
            está tal cual lo dejaste, pero Ctrl+Z empieza de cero. Si exportaste el JSON, puedes reimportarlo
            como canvas nuevo en cualquier momento.
          </Faq>
          <Faq q="¿Qué es la vista «Esquema» de las bases de datos?">
            Un diagrama de tus tablas y cómo se conectan: cada base aparece con sus campos, la clave primaria
            (<b>PK</b>, el id único de cada registro) y las claves ajenas (<b>FK</b>, campos de relación que
            apuntan a otra base). Las flechas muestran la cardinalidad: 1:1 (un registro con uno), 1:N (uno con
            varios) y N:M (varios con varios). Clic en la cabecera de una tabla para abrir esa base. Si no ves
            flechas, es que aún no has creado campos de tipo Relación.
          </Faq>
          <Faq q="Las notificaciones de automatizaciones no aparecen con la ventana cerrada">
            Con «Que NEXUS siga trabajando aunque cierres la ventana» activo, los avisos de las automatizaciones
            se envían como <b>notificaciones del sistema</b> (las mismas que usan otras apps). Si no las ves:
            comprueba que tu sistema no tenga las notificaciones desactivadas o en «no molestar», y que NEXUS
            siga en la bandeja (iconito junto al reloj). Con la ventana abierta, los avisos aparecen dentro de
            la app, abajo a la derecha.
          </Faq>
          <Faq q="Borré un campo de mi base de datos. ¿Perdí los datos?">
            No: al eliminar un campo, sus valores <b>se conservan</b> internamente (borrado lógico). Si vuelves
            a crear un campo con el mismo nombre exacto, los datos antiguos no se recuperan automáticamente,
            pero siguen en la base y en tus copias de seguridad. Al borrar registros, las relaciones que
            apuntaban a ellos se limpian solas para no dejar enlaces rotos.
          </Faq>
          <Faq q="¿Qué fórmulas puedo usar en las bases de datos?">
            Aritmética (<code className="rounded bg-muted px-1 text-[11px]">+ - * / %</code>), comparaciones
            (<code className="rounded bg-muted px-1 text-[11px]">= != &lt; &gt; &lt;= &gt;=</code>), concatenación
            con <code className="rounded bg-muted px-1 text-[11px]">&amp;</code>, referencias a campos entre llaves
            (<code className="rounded bg-muted px-1 text-[11px]">{"{Precio}"} * {"{Cantidad}"}</code>) y funciones:
            IF, CONCAT, ROUND, ABS, LEN, UPPER, LOWER, TODAY y DAYS entre fechas. Se calculan al vuelo y es
            imposible que ejecuten código: el motor es un intérprete propio, cerrado y seguro.
          </Faq>
        </div>
      </Section>

      <Separator />

      <Section icon={Keyboard} title="Atajos y detalles útiles" id="atajos">
        <ul className="list-disc space-y-1 pl-4">
          <li><b className="text-foreground">Ctrl/⌘ + K</b>: captura rápida desde cualquier pantalla.</li>
          <li><b className="text-foreground">Supr</b> con una flecha seleccionada en el constructor: desconecta dos nodos de flujo. Las líneas de los disparadores no se pueden borrar: elimina el nodo del disparador para quitarlo.</li>
          <li>En el constructor de automatizaciones, tens <b>Nodos</b> con un desplegable de triggers y botones para Acción, Agente IA, IF/ELSE, Espera, Notificación y Fin. Conecta los nodos de izquierda a derecha; las condiciones tienen salida «sí» y «no».</li>
          <li><b className="text-foreground">Canvas</b>: Ctrl+Z / Ctrl+Y deshacer y rehacer · Ctrl+C/V copiar y pegar · Ctrl+D duplicar ·
            Ctrl+G agrupar (Ctrl+Shift+G desagrupar) · Supr eliminar · doble clic para escribir · Shift+clic o arrastrar para selección múltiple.</li>
          <li><b className="text-foreground">Comidas</b>: arrastra recetas de la tira lateral a cualquier día; el selector de raciones recalcula los ingredientes al momento.</li>
          <li>El selector de paleta del sidebar cambia el tema al instante (19 paletas × claro/oscuro, incluidas Vice City, Blackwall y Fiera Deidad).</li>
          <li>Las búsquedas de Notas usan el índice de texto completo de SQLite: encuentran palabras dentro de tus notas al momento.</li>
        </ul>
      </Section>

      <Separator />

      <Section icon={Database} title="Arquitectura y límites (para curiosos)" id="arquitectura">
        <p>
          NEXUS es un monolito modular en <b className="text-foreground">Rust</b> (Tokio + Axum + SQLx/SQLite) con una
          interfaz <b className="text-foreground">React + TypeScript</b> y shell de escritorio Tauri 2. El frontend
          habla con un servicio HTTP local protegido por token (solo escucha en 127.0.0.1) y recibe eventos en vivo
          por SSE. Los agentes usan un catálogo cerrado de herramientas tipadas: nunca ejecutan SQL libre, comandos
          de terminal ni código arbitrario.
        </p>
        <p>
          El módulo de correo usa IMAP/SMTP con contraseña de aplicación (no OAuth) y comprueba los buzones
          periódicamente desde el motor de automatizaciones. Las credenciales se guardan como secretos locales y las
          acciones de correo se tratan como sensibles.
        </p>
        <p>
          Límites conocidos de esta versión: el segundo plano usa la bandeja del sistema (no un servicio del
           sistema operativo que arranque solo con el equipo); el correo se consulta cada ~30 segundos (no es push
           instantáneo) y necesita contraseña de aplicación; la búsqueda web del agente investigador requiere un
          proveedor de búsqueda configurado (si no, lo dice explícitamente y no inventa fuentes); no hay sesiones
          de concentración todavía; la app es monousuario y local. En las herramientas: el deshacer del canvas no
          persiste entre sesiones; las fórmulas de bases de datos no se pueden usar como filtro (sí para ordenar);
          la importación CSV no crea relaciones ni adjuntos; las unidades de cocina nunca se convierten entre sí
          (g ≠ kg) y la nutrición de las recetas solo existe si tú la introduces — la IA jamás la estima.
        </p>
        <p className="flex items-center gap-1.5 text-xs">
          <Info className="h-3.5 w-3.5" />
          Documentación técnica completa en el repositorio: <code className="rounded bg-muted px-1">README.md</code> y{" "}
          <code className="rounded bg-muted px-1">docs/ARCHITECTURE.md</code>. Licencia MIT.
        </p>
      </Section>

      <footer className="flex items-center gap-2 pb-4 text-xs text-muted-foreground">
        <WifiOff className="h-3.5 w-3.5" />
        Sin telemetría, sin cuentas, sin nube: NEXUS es tuyo.
      </footer>
    </div>
  );
}
