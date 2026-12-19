// Add device: one pairing code at a time, for Remote Host on the computer being added. "Pair on this device" opens it
// with a remote-host://pair link when this browser runs on that computer; anywhere else, the code is copied and pasted
// into Remote Host. The code carries this dashboard's address and a one-time secret, works once for ten minutes, and
// is withdrawn when the dialog closes. It is never stored in the page beyond this dialog.
import { useEffect, useState } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Button, LinkButton } from "@cloudflare/kumo/components/button";
import { Select } from "@cloudflare/kumo/components/select";
import { ArrowSquareOutIcon, DownloadSimpleIcon } from "@phosphor-icons/react";
import { backend, REMOVE_AFTER, type PairingSetup, type RemoveAfter } from "../lib/backend";
import { call } from "../lib/remote-backend";
import { accessLabel, connectAccessFor, defaultConnectionAccess, isOwner } from "../lib/access";
import { AppLink } from "../lib/router";
import { useStore } from "../lib/store";
import { connectUnavailable, startConnect } from "../pages/connect";
import { CopyButton } from "./common";

type SetupStatus = { status: "waiting"; expiresIn: number } | { status: "expired" | "failed" } | { status: "added"; deviceId: string };

/** Where Remote Host is installed from. */
export const HOST_DOWNLOAD = "https://github.com/useremote/remote/releases/latest";
/** How long "Pair on this device" waits for Remote Host before offering the other ways. */
const OPEN_WAIT_MS = 4000;

const clock = (seconds: number) => `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;

export function PairingSetupProgress({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [request, setRequest] = useState(0);
  const [setup, setSetup] = useState<PairingSetup>();
  const [status, setStatus] = useState<SetupStatus>();
  const [error, setError] = useState("");
  const [unreachable, setUnreachable] = useState(false);
  const [removeAfter, setRemoveAfter] = useState<RemoveAfter>("never");
  const [removeError, setRemoveError] = useState("");
  // Pair on this device was chosen, and when Remote Host didn't answer in time, the other ways show.
  const [opened, setOpened] = useState(false);
  const [notOpened, setNotOpened] = useState(false);
  const device = useStore(s => status?.status === "added" ? s.devices.find(d => d.id === status.deviceId) : undefined);
  const owner = useStore(s => isOwner(s.me));
  const preferred = useStore(s => defaultConnectionAccess(s.personal));
  const access = device && connectAccessFor(preferred, device.access);

  useEffect(() => {
    if (!open) return;
    let closed = false;
    let id: string | undefined;
    let expiresAt = 0;
    let timer: ReturnType<typeof setTimeout>;
    setSetup(undefined);
    setStatus(undefined);
    setError("");
    setUnreachable(false);
    setOpened(false);
    setNotOpened(false);
    setRemoveError("");
    async function poll() {
      if (closed || !id) return;
      try {
        const result = await call<SetupStatus>("GET", "/api/devices/codes/" + id);
        if (closed) return;
        setUnreachable(false);
        setStatus(result);
        if (result.status === "added") void backend.refreshDashboard().catch(() => {});
        if (result.status !== "waiting") return;
      } catch {
        if (closed) return;
        setUnreachable(true);
        if (Date.now() >= expiresAt) {
          setStatus({ status: "expired" });
          return;
        }
      }
      timer = setTimeout(() => void poll(), 1000);
    }
    void backend.createPairingCode(removeAfter).then(next => {
      id = next.id;
      expiresAt = Date.now() + next.expiresIn * 1000;
      if (closed) {
        void backend.cancelPairingCode(id);
        return;
      }
      setSetup(next);
      setStatus({ status: "waiting", expiresIn: next.expiresIn });
      void poll();
    }, failure => {
      if (!closed) setError(failure instanceof Error ? failure.message : "Couldn't get a pairing code.");
    });
    return () => {
      closed = true;
      clearTimeout(timer);
      if (id) void backend.cancelPairingCode(id);
    };
  }, [open, request]);

  useEffect(() => {
    if (!opened) return;
    const timer = setTimeout(() => setNotOpened(true), OPEN_WAIT_MS);
    return () => clearTimeout(timer);
  }, [opened]);

  const changeRemoveAfter = async (next: RemoveAfter) => {
    const before = removeAfter;
    setRemoveAfter(next);
    setRemoveError("");
    if (!setup || status?.status !== "waiting") return;
    try {
      await backend.setPairingRemoveAfter(setup.id, next);
    } catch (failure) {
      setRemoveAfter(before);
      setRemoveError(failure instanceof Error ? failure.message : "Couldn't change it.");
    }
  };

  const online = !!device?.health && device.status !== "offline";
  const unavailable = device && connectUnavailable(device);
  const waiting = status?.status === "waiting";
  const added = status?.status === "added";
  const progress = !status ? "" : waiting ? opened ? "Waiting for Remote Host to pair" : "Waiting for Remote Host"
    : added ? online ? "Online" : "Computer added"
    : status.status === "expired" ? "Code expired or replaced" : "Pairing failed";

  return (
    <div className="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-5">
      {waiting && setup && (
        <div className="grid gap-2">
          {/* A link, so the browser hands it to Remote Host. Nothing about it is sent anywhere else. */}
          <LinkButton variant="primary" className="justify-self-start" icon={<ArrowSquareOutIcon />} href={setup.link}
            onClick={() => { setNotOpened(false); setOpened(true); }}>
            Pair on this device
          </LinkButton>
          <p className="text-base text-kumo-subtle">Use this when the dashboard is open on the computer you're adding. Remote Host asks you to confirm the dashboard address.</p>
        </div>
      )}
      {waiting && notOpened && (
        <div className="grid gap-2 rounded-lg bg-kumo-recessed p-4 ring ring-kumo-line" data-testid="setup-fallback">
          <p className="text-base font-medium">Remote Host didn't open?</p>
          <p className="text-base text-kumo-subtle">Install Remote Host on this computer and choose Pair on this device again. On another computer, copy the pairing code below and paste it under Pair in Remote Host.</p>
          <a className="flex items-center gap-1.5 justify-self-start text-base text-kumo-brand hover:underline" href={HOST_DOWNLOAD} target="_blank" rel="noreferrer">
            <DownloadSimpleIcon aria-hidden />Download Remote Host
          </a>
        </div>
      )}
      {waiting && setup && (
        <div className="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-2">
          <p className="text-base font-medium">Pairing code</p>
          <p className="text-base text-kumo-subtle">For another computer: in Remote Host, select Pair and paste this code. It works once.</p>
          {/^(localhost|127\.0\.0\.1|\[::1\])$/.test(location.hostname) && <p className="text-base text-kumo-subtle">This dashboard address only works on the computer running Remote Server.</p>}
          <div className="flex items-center gap-2 rounded-lg bg-kumo-recessed px-3 py-2 ring ring-kumo-line">
            <span className="min-w-0 flex-1 select-all truncate font-mono text-sm" data-testid="setup-code" title="Pairing code">{setup.code}</span>
            <CopyButton text={setup.code} label="Copy pairing code" />
          </div>
        </div>
      )}
      {(waiting || !status) && !error && (
        <div className="grid gap-1.5">
          <Select label="Remove automatically after" className="w-full sm:w-56" items={REMOVE_AFTER} value={removeAfter}
            disabled={!setup} onValueChange={value => { if (typeof value === "string" && value in REMOVE_AFTER) void changeRemoveAfter(value as RemoveAfter); }} />
          <p className="text-sm text-kumo-subtle">{removeAfter === "never"
            ? "The computer stays paired until you remove it."
            : "The computer is removed after this time. Remote Host asks its user before each connection."}</p>
          {removeError && <p role="alert" className="text-sm text-kumo-danger">{removeError}</p>}
        </div>
      )}
      <div role="status" className="grid gap-1.5">
        {progress && <div className="flex flex-wrap items-center gap-2">
          <Badge variant={online ? "success" : "neutral"}>{progress}</Badge>
          {added && device && <span className="min-w-0 break-all font-medium">{device.name}</span>}
          {waiting && <span className="text-sm text-kumo-subtle" data-testid="setup-expires">Code expires in {clock(status.expiresIn)}</span>}
        </div>}
        {!setup && !error && <p className="text-base text-kumo-subtle">Getting a pairing code</p>}
        {added && !online && <p className="text-base text-kumo-subtle">Keep Remote Host open and connected. You can connect when the computer comes online.</p>}
        {online && unavailable && <p className="text-base text-kumo-subtle">{unavailable}</p>}
        {waiting && unreachable && <p className="text-base text-kumo-subtle">Can't check pairing right now. Trying again automatically.</p>}
      </div>
      {online && !unavailable && device && access && (
        <Button variant="primary" className="justify-self-start" onClick={() => { onClose(); startConnect(device.id, access); }}>
          Connect ({accessLabel[access]})
        </Button>
      )}
      {error && <p role="alert" className="text-base text-kumo-danger">{error}</p>}
      {(waiting || error || status?.status === "expired" || status?.status === "failed") && (
        <div className="flex flex-wrap items-center gap-3">
          <Button variant="secondary" onClick={() => setRequest(value => value + 1)}>Get a new code</Button>
          {owner && (error || status?.status !== "waiting" || unreachable) && (
            <AppLink className="text-kumo-brand hover:underline" href="/settings/diagnostics" onClick={onClose}>Troubleshoot</AppLink>
          )}
        </div>
      )}
    </div>
  );
}
