import { useEffect, useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { Input } from "@cloudflare/kumo/components/input";
import { Link } from "@cloudflare/kumo/components/link";
import { LayerCard } from "@cloudflare/kumo/components/layer-card";
import { Select } from "@cloudflare/kumo/components/select";
import { isOwner } from "../lib/access";
import { call, dashboard } from "../lib/remote-backend";
import { useStore } from "../lib/store";
import type { Device } from "../lib/types";
import { startConnect } from "../pages/connect";
import { AccessCountdown } from "./access-countdown";
import { CopyButton, PageCenter } from "./common";

type Invitation = { id: string; link: string; code: string; expiresAt: number };
const modes = { view: "View only", user: "Control" };
const durations = { "30": "30 minutes", "60": "1 hour", "240": "4 hours", "480": "8 hours" };

export function HelpSomeone() {
  const [open, setOpen] = useState(false);
  const [access, setAccess] = useState<keyof typeof modes>("view");
  const [minutes, setMinutes] = useState("60");
  const [busy, setBusy] = useState(false);
  const [invitation, setInvitation] = useState<Invitation>();
  const [status, setStatus] = useState("waiting");
  const [deviceId, setDeviceId] = useState<string>();
  const [error, setError] = useState("");
  const device = useStore(s => s.devices.find(d => d.id === deviceId));
  useEffect(() => {
    if (!open || !invitation || status === "ended") return;
    let live = true;
    let checking = false;
    const check = async () => {
      if (checking) return;
      checking = true;
      try {
        const result = await call<{ status: string; deviceId?: string }>("GET", "/api/support/" + invitation.id);
        if (!live) return;
        setStatus(result.status);
        setDeviceId(result.deviceId);
        if (result.deviceId && !device?.health) await dashboard();
      } catch { /* Retry while this dialog stays open. */ }
      finally { checking = false; }
    };
    void check();
    const timer = setInterval(() => void check(), 1500);
    return () => { live = false; clearInterval(timer); };
  }, [open, invitation, status, device?.id, !!device?.health]);

  async function create() {
    setBusy(true);
    setError("");
    try {
      setInvitation(await call<Invitation>("POST", "/api/support", { access, minutes: Number(minutes) }));
      setStatus("waiting");
      setDeviceId(undefined);
    } catch (e) { setError(String(e instanceof Error ? e.message : e)); }
    finally { setBusy(false); }
  }

  async function end() {
    if (!invitation) return;
    setBusy(true);
    try {
      await call("DELETE", "/api/support/" + invitation.id);
      setStatus("ended");
      await dashboard();
    } catch (e) { setError(String(e instanceof Error ? e.message : e)); }
    finally { setBusy(false); }
  }

  const ready = status === "ready" && device?.status === "online" && device.health?.enabled !== false;
  return (
    <Dialog.Root open={open} onOpenChange={next => { if (!busy) setOpen(next); }}>
      <Dialog.Trigger render={<Button>Help someone</Button>} />
      <Dialog className="grid gap-5 p-6">
        <div className="grid gap-1">
          <Dialog.Title className="text-lg font-semibold">Help someone</Dialog.Title>
          <Dialog.Description className="text-sm text-kumo-subtle">
            {invitation ? "Send the link or code to the person you’re helping." : "They’ll approve each connection in Remote Host."}
          </Dialog.Description>
        </div>
        {error && <p role="alert" className="text-sm text-kumo-danger">{error}</p>}
        {!invitation || status === "ended" ? <>
          {status === "ended" && <p role="status" className="text-sm">This invitation or session has ended.</p>}
          <Select label="What you can do" value={access} items={modes} onValueChange={value => { if (value === "view" || value === "user") setAccess(value); }} />
          <Select label="How long access lasts" value={minutes} items={durations} onValueChange={value => { if (typeof value === "string") setMinutes(value); }} />
          <div className="flex justify-end"><Button variant="primary" loading={busy} onClick={() => void create()}>Create invitation</Button></div>
        </> : <>
          <div className="grid gap-3">
            <div className="flex items-end gap-2">
              <Input label="Support link" value={invitation.link} readOnly className="min-w-0 flex-1" />
              <CopyButton text={invitation.link} label="Copy link" />
            </div>
            <div className="flex items-end gap-2">
              <Input label="Support code" value={invitation.code} readOnly className="min-w-0 flex-1" />
              <CopyButton text={invitation.code} label="Copy code" />
            </div>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-3">
            <p className="text-sm text-kumo-subtle" role="status">{ready ? "Ready to connect" : "Waiting for them"}</p>
            {status === "waiting" && <AccessCountdown expiresAt={new Date(invitation.expiresAt).toISOString()} who="Code" />}
          </div>
          <div className="flex flex-wrap justify-end gap-2">
            <Button onClick={() => void end()} loading={busy}>{deviceId ? "End support session" : "Cancel invitation"}</Button>
            {ready && <Button variant="primary" onClick={() => startConnect(device.id, device.access)}>Connect</Button>}
          </div>
        </>}
      </Dialog>
    </Dialog.Root>
  );
}

export function SupportRows({ devices }: { devices: Device[] }) {
  const owner = useStore(s => isOwner(s.me));
  const [error, setError] = useState("");
  const [invitations, setInvitations] = useState<{ id: string; helper: string; access: keyof typeof modes; expiresAt: number }[]>([]);
  const [refresh, setRefresh] = useState(0);
  useEffect(() => {
    if (!owner) {
      setInvitations([]);
      return;
    }
    let live = true, pending = false;
    const poll = async () => {
      if (pending) return;
      pending = true;
      try {
        const rows = await call<typeof invitations>("GET", "/api/support");
        if (live) setInvitations(rows);
      } catch { /* Retry on the next poll. */ }
      finally { pending = false; }
    };
    void poll();
    const timer = setInterval(() => void poll(), 5000);
    return () => { live = false; clearInterval(timer); };
  }, [owner, refresh]);
  if (!devices.length && (!owner || !invitations.length)) return null;
  async function end(id: string) {
    try {
      setError("");
      await call("DELETE", "/api/support/" + id);
      setInvitations(rows => rows.filter(row => row.id !== id));
      setRefresh(value => value + 1);
      await dashboard();
    } catch (e) { setError(String(e instanceof Error ? e.message : e)); }
  }
  return <section aria-labelledby="temporary-support" className="grid gap-3">
    <h2 id="temporary-support" className="text-lg font-semibold">Temporary support</h2>
    {error && <p role="alert" className="text-sm text-kumo-danger">{error}</p>}
    <LayerCard className="divide-y divide-kumo-line p-0">
      {owner && invitations.map(invite => <div key={invite.id} className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
        <div className="grid gap-1">
          <span className="text-sm font-medium">{invite.helper}</span>
          <span className="text-sm text-kumo-subtle">Invitation pending. {modes[invite.access]}</span>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <AccessCountdown expiresAt={new Date(invite.expiresAt).toISOString()} who="Invitation" />
          <Button onClick={() => void end(invite.id)}>Cancel invitation</Button>
        </div>
      </div>)}
      {devices.map(d => d.support && <div key={d.id} className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
        <div className="grid gap-1">
          <span className="text-sm font-medium">{d.support.helper}</span>
          <span className="text-sm text-kumo-subtle">{d.status === "connected" ? "Session in progress" : d.status === "online" ? "Ready to connect" : "Waiting for them"} · {d.access === "view" ? modes.view : modes.user}</span>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <AccessCountdown expiresAt={new Date(d.support.expiresAt).toISOString()} />
          <Button onClick={() => void end(d.id)}>End support session</Button>
          {d.support.canConnect && d.status === "online" &&
            <Button variant="primary" onClick={() => startConnect(d.id, d.access)}>Connect</Button>}
        </div>
      </div>)}
    </LayerCard>
  </section>;
}

export function PublicHelp({ token }: { token: string }) {
  const [offer, setOffer] = useState<{ helper: string; link: string } | null>();
  useEffect(() => {
    document.title = "Get help with Remote";
    const url = new URL("/api/support-preview", location.href);
    url.protocol = location.protocol === "https:" ? "wss:" : "ws:";
    const socket = new WebSocket(url);
    const timer = setTimeout(() => { setOffer(null); socket.close(); }, 8000);
    socket.onopen = () => socket.send(token);
    socket.onmessage = ({ data }) => {
      clearTimeout(timer);
      try {
        const result = JSON.parse(data);
        setOffer(typeof result?.helper === "string" && typeof result?.link === "string" &&
          result.link.startsWith("remote-host://help?") ? result : null);
      } catch { setOffer(null); }
    };
    socket.onclose = () => { clearTimeout(timer); setOffer(value => value ?? null); };
    return () => { clearTimeout(timer); socket.onclose = null; socket.close(); };
  }, [token]);
  return <PageCenter>
    <LayerCard className="grid w-full max-w-md gap-5 px-6 py-5">
      <div className="grid gap-1.5">
        <h1 className="text-xl font-semibold">Get help with Remote</h1>
        <p className="text-sm text-kumo-subtle" role="status">{offer === undefined ? "Checking the invitation…" : offer ?
          `${offer.helper} invited you to a temporary support session.` : "This invitation has expired or has already been used."}</p>
      </div>
      {offer && <>
        <ol className="grid list-decimal gap-2 pl-5 text-sm">
          <li><a className="underline" href="https://github.com/useremote/remote/releases/latest">Download Remote Host from the latest release</a>.</li>
          <li>Open Remote Host and choose Get help, or use the button below.</li>
          <li>Review the request and choose whether to allow access.</li>
        </ol>
        <Link href={offer.link}>Open in Remote Host</Link>
      </>}
    </LayerCard>
  </PageCenter>;
}
