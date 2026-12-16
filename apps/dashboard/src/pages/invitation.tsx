import { BuildChannelBadge } from "../components/build-channel-badge";
import { useEffect, useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Input } from "@cloudflare/kumo/components/input";
import { LayerCard } from "@cloudflare/kumo/components/layer-card";
import { actions, useStore } from "../lib/store";
import { call } from "../lib/remote-backend";

// Fragments stay out of HTTP logs. Keep the token only for this page's lifetime.
const token = location.pathname === "/invitation" ? location.hash.slice(1) : "";
if (token) history.replaceState(null, "", "/invitation");

type Mode = "create" | "password" | "code";
type Preview = { email: string | null; pin: boolean };

export function InvitationPage() {
  const me = useStore(s => s.me);
  const [preview, setPreview] = useState<Preview | null>(null);
  const [mode, setMode] = useState<Mode>(token ? "create" : "password");
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const [pin, setPin] = useState("");
  const [challenge, setChallenge] = useState("");
  const [code, setCode] = useState("");
  const [pending, setPending] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!token) return;
    call<Preview>("POST", "/api/invitations/preview", { token }).then(p => {
      setPreview(p);
      if (p.email) setEmail(p.email);
    }, e => setError(e instanceof Error ? e.message : "This invitation is invalid or expired."));
  }, []);

  const accept = async () => {
    const result = await call<{ pendingApproval?: boolean } | undefined>("POST", "/api/invitations/accept", { token, pin });
    if (result?.pendingApproval) setPending(true);
    else location.replace("/devices");
  };

  const submit = async () => {
    setBusy(true);
    setError("");
    try {
      if (me) {
        if (token) await accept();
        else location.replace("/devices");
      } else if (mode === "create") {
        if (password !== again) throw new Error("The passwords don't match.");
        await call("POST", "/api/member/register", { token, pin, name, email, password });
        setPending(true);
      } else if (mode === "password") {
        await call("POST", "/api/auth/login/password", { email, password });
        if (token) await accept();
        else location.replace("/devices");
      } else if (!challenge) {
        // The code is mailed only to an address with access or an invitation without a PIN.
        const { id } = await call<{ id: string }>("POST", "/api/member/code", { email, token: preview?.pin ? "" : token });
        setChallenge(id);
      } else {
        const result = await call<{ pendingApproval?: boolean } | undefined>("POST", "/api/member/sign-in", { id: challenge, code });
        if (result?.pendingApproval) setPending(true);
        else if (token) await accept();
        else location.replace("/devices");
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : "Please try again.");
    } finally {
      setBusy(false);
    }
  };

  const switchMode = (next: Mode) => { setMode(next); setChallenge(""); setCode(""); setError(""); };
  const fixedEmail = !!preview?.email;
  const pinField = token && preview?.pin && (
    <Input label="PIN" autoComplete="off" spellCheck={false} maxLength={6} pattern="[A-Za-z0-9]{6}" value={pin}
      onChange={e => setPin(e.currentTarget.value.replace(/[^A-Za-z0-9]/g, "").toUpperCase())} required />
  );
  const submitLabel = me ? token ? "Accept invitation" : "Open devices"
    : mode === "create" ? "Create account" : mode === "code" && !challenge ? "Send code" : "Sign in";

  return (
    <main className="grid min-h-svh place-items-center bg-kumo-canvas p-4">
      <LayerCard className="grid w-full max-w-sm gap-5 px-6 py-5">
        <header className="flex items-center gap-2 text-sm font-medium">
          Remote
          <BuildChannelBadge />
        </header>
        <h1 className="text-lg font-semibold">{token ? "Device invitation" : "Sign in to Remote"}</h1>
        {pending ? <>
          <p role="status">Waiting for the owner to approve.</p>
          <Button onClick={() => location.replace("/devices")}>Open devices</Button>
        </> : <form className="grid gap-4 text-base" onSubmit={e => { e.preventDefault(); void submit(); }}>
          {me ? <p>Signed in as {me.email || me.name}</p> : mode === "create" ? <>
            <Input label="Name" autoComplete="name" maxLength={80} value={name} onChange={e => setName(e.currentTarget.value)} required />
            <Input label="Email" type="email" autoComplete="email" maxLength={254} value={email} readOnly={fixedEmail} onChange={e => setEmail(e.currentTarget.value)} required />
            <Input label="Password" type="password" autoComplete="new-password" minLength={12} value={password} onChange={e => setPassword(e.currentTarget.value)} required />
            <Input label="Confirm password" type="password" autoComplete="new-password" minLength={12} value={again} onChange={e => setAgain(e.currentTarget.value)} required />
          </> : mode === "password" ? <>
            <Input label="Email" type="email" autoComplete="username" value={email} onChange={e => setEmail(e.currentTarget.value)} required />
            <Input label="Password" type="password" autoComplete="current-password" value={password} onChange={e => setPassword(e.currentTarget.value)} required />
          </> : challenge ? (
            <Input label="Email code" autoComplete="one-time-code" inputMode="numeric" pattern="[0-9]{8}" value={code} onChange={e => setCode(e.currentTarget.value)} required />
          ) : (
            <Input label="Email" type="email" autoComplete="email" value={email} onChange={e => setEmail(e.currentTarget.value)} required />
          )}
          {pinField}
          {error && <p role="alert" className="text-kumo-danger">{error}</p>}
          <Button type="submit" variant="primary" loading={busy} disabled={!!token && !preview}>{submitLabel}</Button>
          {me && <Button type="button" onClick={() => { switchMode(token ? "create" : "password"); void actions.signOut(); }}>Switch account</Button>}
          {!me && token && mode === "create" && <Button type="button" variant="ghost" onClick={() => switchMode("password")}>I have an account</Button>}
          {!me && mode === "password" && <Button type="button" variant="ghost" onClick={() => switchMode("code")}>Email me a code</Button>}
          {!me && mode === "code" && <Button type="button" variant="ghost" onClick={() => switchMode("password")}>Use a password</Button>}
          {!me && token && mode !== "create" && <Button type="button" variant="ghost" onClick={() => switchMode("create")}>Create an account</Button>}
        </form>}
      </LayerCard>
    </main>
  );
}
