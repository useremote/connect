import { useEffect, useState } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Button } from "@cloudflare/kumo/components/button";
import { ArrowSquareOutIcon } from "@phosphor-icons/react";
import { backend, type PairingSetup } from "../lib/backend";
import { call } from "../lib/remote-backend";
import { accessLabel, connectAccessFor, defaultConnectionAccess, isOwner } from "../lib/access";
import { AppLink } from "../lib/router";
import { useStore } from "../lib/store";
import { connectUnavailable, startConnect } from "../pages/connect";
import { CopyButton } from "./common";

type SetupStatus = { status: "waiting" | "expired" | "failed" } | { status: "added"; deviceId: string };

export function PairingSetupProgress({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [request, setRequest] = useState(0);
  const [setup, setSetup] = useState<PairingSetup>();
  const [status, setStatus] = useState<SetupStatus>();
  const [error, setError] = useState("");
  const [unreachable, setUnreachable] = useState(false);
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
    void backend.createPairingCode().then(next => {
      id = next.id;
      expiresAt = Date.now() + next.expiresIn * 1000;
      if (closed) {
        void call("DELETE", "/api/devices/codes/" + id).catch(() => {});
        return;
      }
      setSetup(next);
      setStatus({ status: "waiting" });
      void poll();
    }, failure => {
      if (!closed) setError(failure instanceof Error ? failure.message : "Couldn't get a code.");
    });
    return () => {
      closed = true;
      clearTimeout(timer);
      if (id) void call("DELETE", "/api/devices/codes/" + id).catch(() => {});
    };
  }, [open, request]);

  const online = !!device?.health && device.status !== "offline";
  const unavailable = device && connectUnavailable(device);
  const waiting = status?.status === "waiting";
  const added = status?.status === "added";
  const progress = !status ? "" : waiting ? "Waiting for Remote Host" : added ? online ? "Online" : "Computer added"
    : status.status === "expired" ? "Code expired or replaced" : "Pairing failed";

  return (
    <div className="grid gap-4">
      {waiting && setup?.link && (
        <div className="grid gap-2" data-testid="setup-link">
          <p className="text-base text-kumo-subtle">If this dashboard is open on the computer you're adding, open Remote Host and confirm the dashboard address.</p>
          <Button variant="primary" className="justify-self-start" icon={<ArrowSquareOutIcon />} onClick={() => { window.location.href = setup.link!; }}>
            Open in Remote Host
          </Button>
        </div>
      )}
      <div role="status" className="grid gap-1.5">
        {progress && <div className="flex flex-wrap items-center gap-2">
          <Badge variant={online ? "success" : "neutral"}>{progress}</Badge>
          {added && device && <span className="min-w-0 break-all font-medium">{device.name}</span>}
        </div>}
        {!setup && !error && <p className="text-base text-kumo-subtle">Getting a code</p>}
        {added && !online && <p className="text-base text-kumo-subtle">Keep Remote Host open and connected. You can connect when the computer comes online.</p>}
        {online && unavailable && <p className="text-base text-kumo-subtle">{unavailable}</p>}
        {waiting && unreachable && <p className="text-base text-kumo-subtle">Can't check pairing right now. Trying again automatically.</p>}
      </div>
      {online && !unavailable && device && access && (
        <Button variant="primary" className="justify-self-start" onClick={() => { onClose(); startConnect(device.id, access); }}>
          Connect ({accessLabel[access]})
        </Button>
      )}
      {waiting && setup && (
        <details open={!setup.link} className="grid gap-2">
          <summary className="cursor-pointer text-base font-medium">{setup.link ? "Enter a code instead" : "Pair with a code"}</summary>
          <div className="mt-2 grid gap-2">
            <p className="text-base text-kumo-subtle">On the computer you're adding, open Remote Host, select Pair, and enter this whole code. It works once for {Math.round(setup.expiresIn / 60)} minutes.</p>
            {/^localhost[:/]|^127\.0\.0\.1[:/]/.test(setup.code) && <p className="text-base text-kumo-subtle">This dashboard address only works on the computer running Remote Server.</p>}
            <div className="flex items-center gap-2 rounded-lg bg-kumo-recessed px-3 py-2 ring ring-kumo-line">
              <span className="min-w-0 flex-1 select-all font-mono text-base font-medium [overflow-wrap:anywhere]" data-testid="setup-code">{setup.code}</span>
              <CopyButton text={setup.code} label="Copy code" />
            </div>
          </div>
        </details>
      )}
      {waiting && setup?.fingerprint && (
        <p className="text-base text-kumo-subtle" data-testid="setup-fingerprint">
          Certificate fingerprint <span className="select-all font-mono text-kumo-default">{setup.fingerprint}</span>. Check that it matches the fingerprint in Remote Host.
        </p>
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
