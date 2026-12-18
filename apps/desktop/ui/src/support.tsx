import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Banner } from "@cloudflare/kumo/components/banner";
import { Button } from "@cloudflare/kumo/components/button";
import { Checkbox } from "@cloudflare/kumo/components/checkbox";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { Input } from "@cloudflare/kumo/components/input";

export type SupportLink = { origin: string; confirmation: string };
type SupportStatus = {
  offer: { helper: string; access: string; expiresAt: number } | null;
  prompt: { id: string; access: string; elevated: boolean } | null;
  active: boolean;
  waiting: boolean;
};

export function GetHelp({ link, clearLink, locked }: { link: SupportLink | null; clearLink: () => void; locked: boolean }) {
  const [open, setOpen] = useState(false);
  const [code, setCode] = useState("");
  const [confirmation, setConfirmation] = useState<SupportLink | null>(null);
  const [status, setStatus] = useState<SupportStatus>();
  const [busy, setBusy] = useState(false);
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState("");
  const [clipboardFor, setClipboardFor] = useState<string>();
  const [elevatedFor, setElevatedFor] = useState<string>();
  const prompt = status?.prompt;
  const clipboard = !!prompt && clipboardFor === prompt.id;
  const elevated = !!prompt && elevatedFor === prompt.id;
  const offer = status?.offer;
  const initial = prompt?.id === "invitation";

  useEffect(() => {
    let live = true;
    const refresh = () => invoke<SupportStatus>("support_status").then(next => {
      if (live) setStatus(next);
    }, () => {});
    void refresh();
    const timer = setInterval(() => void refresh(), 500);
    return () => { live = false; clearInterval(timer); };
  }, []);
  useEffect(() => {
    if (!link) return;
    setError("");
    setConfirmation(link);
    setOpen(true);
    clearLink();
  }, [link]);

  const end = () => void invoke("support_end");
  async function check() {
    setError("");
    setChecking(true);
    try { setConfirmation(await invoke<SupportLink>("support_code", { code })); }
    catch (e) { setError(String(e)); }
    finally { setChecking(false); }
  }
  async function begin() {
    if (!confirmation) return;
    setError("");
    setChecking(true);
    setBusy(true);
    setOpen(false);
    setConfirmation(null);
    setCode("");
    try { await invoke("support_begin", { confirmation: confirmation.confirmation }); }
    catch (e) { setError(String(e)); setOpen(true); }
    finally { setBusy(false); setChecking(false); }
  }
  async function answer(allow: boolean) {
    if (!prompt) return;
    try { await invoke("support_answer", { id: prompt.id, allow, clipboard, elevated }); }
    catch (e) { setError(String(e)); }
  }

  const expires = offer && new Date(offer.expiresAt).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  return <>
    {busy || status?.waiting || status?.active ? <Banner
      variant={status?.active ? "default" : "secondary"}
      title={status?.active ? "Support session active" : "Waiting for support"}
      description={offer ? `${offer.helper} · Access ends at ${expires}` : undefined}
      action={<Banner.Action variant="secondary" onClick={end}>End support session</Banner.Action>}
    /> : <div><Button disabled={locked} onClick={() => { setError(""); setOpen(true); }}>Get help</Button></div>}
    <Dialog.Root open={open && !prompt} onOpenChange={next => { if (!checking) { setOpen(next); if (!next) setConfirmation(null); } }}>
      <Dialog className="grid gap-4 p-6">
        <Dialog.Title className="text-lg font-semibold">Get help</Dialog.Title>
        <Dialog.Description className="text-sm text-kumo-subtle">{confirmation
          ? `Contact ${confirmation.origin} to see who wants to help you?`
          : "Paste the whole support code from the person helping you."}</Dialog.Description>
        {error && <p role="alert" className="text-sm text-kumo-danger">{error}</p>}
        {!confirmation && <form id="support-code" onSubmit={event => { event.preventDefault(); void check(); }}>
          <Input label="Support code" required value={code} onChange={event => setCode(event.currentTarget.value)} />
        </form>}
        <div className="flex justify-end gap-2">
          <Button onClick={() => { setOpen(false); setConfirmation(null); }}>Cancel</Button>
          {confirmation ? <Button variant="primary" disabled={locked} onClick={() => void begin()}>Continue</Button>
            : <Button variant="primary" type="submit" form="support-code" loading={checking}>Continue</Button>}
        </div>
      </Dialog>
    </Dialog.Root>
    <Dialog.Root open={!!prompt} onOpenChange={next => { if (!next) void answer(false); }}>
      <Dialog key={prompt?.id} className="grid gap-4 p-6">
        <Dialog.Title className="text-lg font-semibold">{initial ? "Accept support invitation?" : "Allow this connection?"}</Dialog.Title>
        <Dialog.Description className="text-sm text-kumo-subtle">
          {offer?.helper} {initial ? "wants to help" : "wants to connect"}. {prompt?.access === "user"
            ? "They can see your screen and use your keyboard and mouse." : "They can only watch your screen."}
          {" "}Access ends at {expires}.
        </Dialog.Description>
        {!initial && prompt?.access === "user" && <div className="grid gap-2">
          <Checkbox label="Allow clipboard text" checked={clipboard} onCheckedChange={value => setClipboardFor(value === true ? prompt.id : undefined)} />
          {prompt.elevated && <Checkbox label="Allow input in administrator windows" checked={elevated} onCheckedChange={value => setElevatedFor(value === true ? prompt.id : undefined)} />}
        </div>}
        {error && <p role="alert" className="text-sm text-kumo-danger">{error}</p>}
        <div className="flex justify-end gap-2">
          <Button onClick={() => void answer(false)}>Deny</Button>
          <Button variant="primary" onClick={() => void answer(true)}>Allow</Button>
        </div>
      </Dialog>
    </Dialog.Root>
  </>;
}
