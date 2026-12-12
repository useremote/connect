import { render } from "preact";
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { CSPProvider } from "@cloudflare/kumo/primitives/csp-provider";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { InputGroup } from "@cloudflare/kumo/components/input-group";
import { LayerCard } from "@cloudflare/kumo/components/layer-card";
import { Text } from "@cloudflare/kumo/components/text";
import {
  ArrowCounterClockwiseIcon,
  CloudIcon,
  CopySimpleIcon,
  CpuIcon,
  DesktopIcon,
  DeviceMobileIcon,
  DeviceTabletIcon,
  GameControllerIcon,
  HardDrivesIcon,
  LaptopIcon,
  LinkIcon,
  MinusIcon,
  MonitorIcon,
  PencilSimpleIcon,
  PowerIcon,
  SquareIcon,
  TelevisionSimpleIcon,
  XIcon,
  type Icon,
} from "@phosphor-icons/react";

/** What the Rust side reports. */
type DeviceType = "desktop" | "laptop" | "server" | "mini-pc" | "monitor" | "tv" | "console" | "tablet" | "phone" | "vm";
type Device = { name: string; type: DeviceType; synced: boolean };
type Status = { device: Device; systemName: string; running: boolean };
type Problem = { title: string; message: string };

const appWindow = getCurrentWindow();

/** The same icon set, order and labels as the dashboard's Edit device dialog. */
const deviceIcons: { type: DeviceType; label: string; icon: Icon }[] = [
  { type: "desktop", label: "Desktop", icon: DesktopIcon },
  { type: "laptop", label: "Laptop", icon: LaptopIcon },
  { type: "server", label: "Server", icon: HardDrivesIcon },
  { type: "mini-pc", label: "Mini PC", icon: CpuIcon },
  { type: "monitor", label: "Monitor", icon: MonitorIcon },
  { type: "tv", label: "TV", icon: TelevisionSimpleIcon },
  { type: "console", label: "Console", icon: GameControllerIcon },
  { type: "tablet", label: "Tablet", icon: DeviceTabletIcon },
  { type: "phone", label: "Phone", icon: DeviceMobileIcon },
  { type: "vm", label: "VM", icon: CloudIcon },
];

const deviceIcon = (type: DeviceType) => deviceIcons.find((d) => d.type === type)?.icon ?? DesktopIcon;

/** Rust answers at once; keep a spinner up long enough to be seen. */
/** Keep in step with NAME_LIMIT in src/main.rs. */
const NAME_LIMIT = 32;

const MIN_BUSY_MS = 600;
async function atLeast<T>(work: Promise<T>): Promise<T> {
  const [result] = await Promise.allSettled([work, new Promise((r) => setTimeout(r, MIN_BUSY_MS))]);
  if (result.status === "rejected") throw result.reason;
  return result.value;
}

function message(error: unknown) {
  return typeof error === "string" ? error : error instanceof Error ? error.message : "Something went wrong.";
}

function BrandMark() {
  return (
    <span className="inline-flex size-6 shrink-0 items-center justify-center rounded-md bg-kumo-brand text-white" aria-hidden>
      <MonitorIcon size={14} />
    </span>
  );
}

/** One size and shape for all three controls. Close turns into Kumo's destructive button only while hovered. */
function WindowButton({ label, icon, danger, onClick }: { label: string; icon: ReactNode; danger?: boolean; onClick: () => void }) {
  const [hover, setHover] = useState(false);
  return (
    <Button
      variant={danger && hover ? "destructive" : "ghost"}
      shape="square"
      size="sm"
      aria-label={label}
      icon={icon}
      onClick={onClick}
      onPointerEnter={() => setHover(true)}
      onPointerLeave={() => setHover(false)}
    />
  );
}

/** The window has no system title bar, so the header drags the window and holds its controls. */
function TitleBar() {
  const [maximized, setMaximized] = useState(false);
  useEffect(() => {
    const sync = () => void appWindow.isMaximized().then(setMaximized);
    sync();
    const unlisten = appWindow.onResized(sync);
    return () => void unlisten.then((stop) => stop());
  }, []);
  return (
    <header data-tauri-drag-region className="flex h-14 shrink-0 items-center gap-2.5 border-b border-kumo-line pr-3 pl-6">
      <BrandMark />
      <span data-tauri-drag-region className="text-base font-semibold text-kumo-default">
        Remote
      </span>
      <div data-tauri-drag-region className="flex-1 self-stretch" />
      <Badge appearance="dot" variant="neutral">
        Not paired
      </Badge>
      <span aria-hidden className="mx-1.5 h-4 w-px bg-kumo-line" />
      <div className="flex items-center gap-1">
        <WindowButton label="Minimize" icon={<MinusIcon />} onClick={() => void appWindow.minimize()} />
        <WindowButton
          label={maximized ? "Restore" : "Maximize"}
          // Phosphor's box shapes read larger than its strokes at the same size; scale them to the minus's width.
          icon={maximized ? <CopySimpleIcon className="-scale-x-90 scale-y-90" /> : <SquareIcon className="scale-90" />}
          onClick={() => void appWindow.toggleMaximize()}
        />
        <WindowButton label="Close" danger icon={<XIcon className="scale-115" />} onClick={() => void appWindow.close()} />
      </div>
    </header>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="grid gap-3">
      <div className="flex min-h-9 items-center">
        <Text as="h2" variant="heading">
          {title}
        </Text>
      </div>
      <LayerCard className="p-0">{children}</LayerCard>
    </section>
  );
}

function Row({ children }: { children: ReactNode }) {
  return <div className="flex min-h-15 items-center gap-4 border-t border-kumo-hairline px-4 py-3 first:border-t-0">{children}</div>;
}

/** This computer's name as the dashboard will show it, with its icon and an edit button. */
function DeviceHeading({ device, onEdit }: { device: Device; onEdit: () => void }) {
  const I = deviceIcon(device.type);
  return (
    <div className="flex min-w-0 flex-1 items-center gap-2.5">
      <I size={24} aria-hidden className="shrink-0 text-kumo-default" />
      <Text as="h1" variant="heading" size="lg" DANGEROUS_className="min-w-0 truncate text-2xl leading-8">
        {device.name}
      </Text>
      <Button variant="ghost" shape="square" size="sm" aria-label="Edit device" icon={<PencilSimpleIcon />} onClick={onEdit} />
    </div>
  );
}

/** A label with the red required marker, as in the dashboard's forms. */
function req(label: string) {
  return (
    <span>
      {label}
      <span aria-hidden className="ml-0.5 text-kumo-danger">
        *
      </span>
    </span>
  );
}

function EditDeviceDialog({
  open,
  device,
  systemName,
  onOpenChange,
  onSaved,
}: {
  open: boolean;
  device: Device | null;
  systemName: string;
  onOpenChange: (open: boolean) => void; onSaved: (s: Status) => void }) {
  const [name, setName] = useState("");
  const [type, setType] = useState<DeviceType>("desktop");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  useEffect(() => {
    if (open && device) {
      setName(device.name);
      setType(device.type);
      setError("");
    }
  }, [open]);

  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const i = deviceIcons.findIndex((x) => x.type === type);
    const step = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: 5, ArrowUp: -5 }[e.key];
    if (!step) return;
    e.preventDefault();
    const next = (i + step + deviceIcons.length) % deviceIcons.length;
    setType(deviceIcons[next].type);
    refs.current[next]?.focus();
  };

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog size="lg" className="grid gap-6 p-8">
        <Dialog.Title className="text-lg font-semibold">Edit device</Dialog.Title>
        <form
          id="edit-device"
          className="grid gap-5"
          onSubmit={async (e) => {
            e.preventDefault();
            setSaving(true);
            try {
              onSaved(await invoke<Status>("edit_device", { name, kind: type }));
              onOpenChange(false);
            } catch (err) {
              setError(message(err));
            } finally {
              setSaving(false);
            }
          }}
        >
          <InputGroup label={req("Name")} error={error ? { message: error, match: true } : undefined}>
            <InputGroup.Input value={name} onChange={(e) => setName(e.currentTarget.value)} required minLength={1} maxLength={NAME_LIMIT} />
            <InputGroup.Addon align="end">
              <InputGroup.Button
                icon={<ArrowCounterClockwiseIcon />}
                aria-label="Restore device name"
                tooltip="Restore device name"
                disabled={name === systemName}
                onClick={() => {
                  setName(systemName);
                  setError("");
                }}
              />
            </InputGroup.Addon>
          </InputGroup>
          <div className="grid gap-1.5">
            <span id="icon-label" className="text-base font-medium text-kumo-default">
              {req("Icon")}
            </span>
            <div role="radiogroup" aria-labelledby="icon-label" className="grid grid-cols-5 gap-2" onKeyDown={onKey}>
              {deviceIcons.map((opt, i) => {
                const selected = opt.type === type;
                const I = opt.icon;
                return (
                  <button
                    key={opt.type}
                    ref={(el) => {
                      refs.current[i] = el;
                    }}
                    type="button"
                    role="radio"
                    aria-checked={selected}
                    tabIndex={selected ? 0 : -1}
                    onClick={() => setType(opt.type)}
                    className={
                      "flex flex-col items-center gap-1.5 rounded-lg px-1 pt-3 pb-2.5 text-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-kumo-brand " +
                      (selected ? "bg-kumo-tint text-kumo-default ring-2 ring-kumo-brand" : "bg-kumo-base text-kumo-subtle ring ring-kumo-line hover:bg-kumo-tint")
                    }
                  >
                    <I size={20} className="text-kumo-default" />
                    {opt.label}
                  </button>
                );
              })}
            </div>
          </div>
        </form>
        <div className="flex justify-end gap-2">
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button variant="primary" type="submit" form="edit-device" loading={saving}>
            Save
          </Button>
        </div>
      </Dialog>
    </Dialog.Root>
  );
}

function App() {
  const [status, setStatus] = useState<Status | null>(null);
  const [busy, setBusy] = useState<"power" | "pair" | null>(null);
  const [problem, setProblem] = useState<Problem>({ title: "", message: "" });
  const [problemOpen, setProblemOpen] = useState(false);
  const [editOpen, setEditOpen] = useState(false);

  const report = (title: string, error: unknown) => {
    setProblem({ title, message: message(error) });
    setProblemOpen(true);
  };

  useEffect(() => {
    invoke<Status>("status").then(setStatus, (e) => report("Couldn't read this computer's status", e));
  }, []);

  const running = status?.running ?? false;

  const power = async () => {
    setBusy("power");
    try {
      setStatus(await atLeast(invoke<Status>(running ? "stop" : "start")));
    } catch (e) {
      report(running ? "Couldn't stop" : "Couldn't start", e);
    } finally {
      setBusy(null);
    }
  };

  const pair = async () => {
    setBusy("pair");
    try {
      await atLeast(invoke<string>("pair"));
    } catch (e) {
      report("Couldn't get a pairing code", e);
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="flex h-full flex-col">
      <TitleBar />
      <main className="grid min-h-0 flex-1 content-start gap-6 overflow-y-auto px-8 pt-6 pb-8">
        <div className="flex min-h-9 items-center gap-4">
          {status && <DeviceHeading device={status.device} onEdit={() => setEditOpen(true)} />}
          {status &&
            (running ? (
              <Button variant="destructive" icon={<PowerIcon />} loading={busy === "power"} onClick={power}>
                Stop
              </Button>
            ) : (
              <Button variant="primary" icon={<PowerIcon />} loading={busy === "power"} onClick={power}>
                Start
              </Button>
            ))}
        </div>
        <Section title="Dashboard">
          <Row>
            <span className="min-w-0 flex-1 truncate text-base font-medium text-kumo-default">Not paired</span>
            {running ? (
              <Button variant="primary" icon={<LinkIcon />} loading={busy === "pair"} onClick={pair}>
                Pair
              </Button>
            ) : (
              <span className="text-base text-kumo-subtle">Start to pair</span>
            )}
          </Row>
        </Section>
        <Section title="Services">
          <Row>
            <span className="text-base text-kumo-subtle">No services yet</span>
          </Row>
        </Section>
      </main>
      <EditDeviceDialog open={editOpen} device={status?.device ?? null} systemName={status?.systemName ?? ""} onOpenChange={setEditOpen} onSaved={setStatus} />
      <Dialog.Root open={problemOpen} onOpenChange={setProblemOpen}>
        <Dialog size="base" className="grid gap-6 p-8">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">{problem.title}</Dialog.Title>
            <Dialog.Description className="text-base text-kumo-subtle">{problem.message}</Dialog.Description>
          </div>
          <div className="flex justify-end gap-2">
            <Button onClick={() => setProblemOpen(false)}>Close</Button>
          </div>
        </Dialog>
      </Dialog.Root>
    </div>
  );
}

render(
  <CSPProvider disableStyleElements>
    <App />
  </CSPProvider>,
  document.getElementById("root")!,
);
