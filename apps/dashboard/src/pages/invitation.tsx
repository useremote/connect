import { useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Input } from "@cloudflare/kumo/components/input";
import { LayerCard } from "@cloudflare/kumo/components/layer-card";
import { actions, useStore } from "../lib/store";
import { call } from "../lib/remote-backend";

// Fragments stay out of HTTP logs. Keep the token only for this page's lifetime.
const token = location.pathname === "/invitation" ? location.hash.slice(1) : "";
if (token) history.replaceState(null, "", "/invitation");

export function InvitationPage() {
  const me = useStore(s => s.me);
  const [email, setEmail] = useState("");
  const [challenge, setChallenge] = useState("");
  const [code, setCode] = useState("");
  const [pending, setPending] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const submit = async () => {
    setBusy(true);
    setError("");
    try {
      if (!me && !challenge) {
        const { id } = await call<{ id: string }>("POST", "/api/member/code", { email, token });
        setChallenge(id);
        return;
      }
      if (!me) {
        const result = await call<{pendingApproval?: boolean} | undefined>("POST", "/api/member/sign-in", { id: challenge, code });
        if (result?.pendingApproval) { setPending(true); return; }
        if (token) { await actions.restoreSession(); return; }
      }
      if (token) {
        const result = await call<{pendingApproval?: boolean} | undefined>("POST", "/api/invitations/accept", { token });
        if (result?.pendingApproval) { setPending(true); return; }
      }
      location.replace("/devices");
    } catch (e) {
      setError(e instanceof Error ? e.message : "Please try again.");
    } finally {
      setBusy(false);
    }
  };
  return (
    <main className="grid min-h-svh place-items-center bg-kumo-canvas p-4">
      <LayerCard className="grid w-full max-w-sm gap-5 px-6 py-5">
        <h1 className="text-lg font-semibold">{token ? "Device invitation" : "Sign in to Remote"}</h1>
        {pending ? <>
          <p role="status">The owner must approve your account before this device appears.</p>
          <Button onClick={() => location.replace("/devices")}>Open devices</Button>
        </> : <form className="grid gap-4 text-base" onSubmit={e => { e.preventDefault(); void submit(); }}>
          {me ? <p>Signed in as {me.email || me.name}</p> : challenge ? (
            <Input label="Email code" description="If you have an invitation, check your email for an eight-digit code." autoComplete="one-time-code" inputMode="numeric" pattern="[0-9]{8}" value={code} onChange={e => setCode(e.currentTarget.value)} required />
          ) : (
            <Input label="Invited email address" type="email" autoComplete="email" value={email} onChange={e => setEmail(e.currentTarget.value)} required />
          )}
          {error && <p role="alert" className="text-kumo-danger">{error}</p>}
          <Button type="submit" variant="primary" loading={busy}>{me ? token ? "Accept invitation" : "Open devices" : challenge ? "Sign in" : "Send sign-in code"}</Button>
          {me && <Button type="button" onClick={() => { setCode(""); setChallenge(""); void actions.signOut(); }}>Switch account</Button>}
          {!me && challenge && <Button type="button" onClick={() => { setCode(""); setChallenge(""); }}>Use a different email</Button>}
        </form>}
      </LayerCard>
    </main>
  );
}
