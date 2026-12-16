import { BuildChannelBadge } from "../components/build-channel-badge";
import { useEffect, useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Input } from "@cloudflare/kumo/components/input";
import { LayerCard } from "@cloudflare/kumo/components/layer-card";
import { Text } from "@cloudflare/kumo/components/text";
import { FingerprintIcon, IdentificationCardIcon, PasswordIcon } from "@phosphor-icons/react";
import { actions, toasts, useStore } from "../lib/store";
import { BrandMark } from "../components/shell";
import { req } from "../components/common";
import { BRAND } from "../lib/brand";

type Mode = "sign-in" | "password" | "code" | "create" | "create-password";
type Busy = "passkey" | "password" | "sso" | "code" | "create" | null;

type CredentialField = { value: string; onChange: (value: string) => void };

export function CurrentPassword({ value, onChange }: CredentialField) {
  return <Input label={req("Password")} type="password" autoComplete="current-password" value={value} onChange={e => onChange(e.currentTarget.value)} required autoFocus />;
}

export function AuthenticatorCode({ value, onChange, autoFocus }: CredentialField & { autoFocus?: boolean }) {
  return (
    <Input
      label={req("Six-digit code")}
      placeholder="000 000"
      inputMode="numeric"
      autoComplete="one-time-code"
      pattern="[0-9 ]{6,7}"
      maxLength={7}
      value={value}
      onChange={e => onChange(e.currentTarget.value)}
      required
      autoFocus={autoFocus}
    />
  );
}

/** Single sign-on comes back here with ?sso_error= when it fails. Show it once and tidy the address. */
function useSsoError() {
  useEffect(() => {
    const params = new URLSearchParams(window.location.search);
    const error = params.get("sso_error");
    if (!error) return;
    toasts.add({ title: "Couldn't sign in", description: error, timeout: 0 });
    params.delete("sso_error");
    const rest = params.toString();
    history.replaceState(history.state, "", window.location.pathname + (rest ? `?${rest}` : ""));
  }, []);
}

export function SignInPage() {
  const setupNeeded = useStore((s) => s.setupNeeded);
  const [mode, setMode] = useState<Mode>(setupNeeded ? "create" : "sign-in");
  const [busy, setBusy] = useState<Busy>(null);
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [code, setCode] = useState("");
  useSsoError();
  const creating = mode === "create" || mode === "create-password";
  document.title = creating ? `Create your account | ${BRAND}` : `Sign in | ${BRAND}`;

  // Routes sends a signed-in user on to the page they asked for.
  const go = async (b: Busy, task: () => Promise<unknown>) => {
    setBusy(b);
    await task();
    setBusy(null);
  };

  const signIn = (method: "passkey" | "password" | "sso") =>
    go(method, async () => {
      const result = await actions.signIn(method, email.trim(), method === "password" ? password : undefined);
      if (result === "code") {
        setCode("");
        setMode("code");
      }
    });

  const submit = () => {
    if (mode === "sign-in") return signIn("passkey");
    if (mode === "password") return signIn("password");
    if (mode === "code") return go("code", () => actions.verifyCode(code));
    if (mode === "create") return go("create", () => actions.createAccount(name.trim(), email.trim()));
    if (password !== confirm) return toasts.add({ title: "The passwords don't match", timeout: 5000 });
    return go("create", () => actions.createAccount(name.trim(), email.trim(), password));
  };

  const switchTo = (next: Mode) => {
    setPassword("");
    setConfirm("");
    setMode(next);
  };

  const heading = { "sign-in": "Sign in to Remote", password: "Sign in to Remote", code: "Enter your code", create: "Create your account", "create-password": "Create your account" }[mode];

  return (
    <main className="flex h-dvh items-center justify-center overflow-auto bg-kumo-canvas p-4">
      <LayerCard className="grid w-full max-w-sm gap-6 px-6 py-6">
        <div className="grid gap-4">
          <header className="flex items-center gap-2 text-sm font-medium">
            <BrandMark />
            {BRAND}
            <BuildChannelBadge />
          </header>
          <div className="grid gap-1">
            <Text as="h1" variant="heading" size="lg">
              {heading}
            </Text>
            <Text variant="secondary">{mode === "code" ? "Enter the six-digit code from your authenticator app." : window.location.hostname}</Text>
          </div>
        </div>

        <form
          className="grid gap-4"
          onSubmit={(e) => {
            e.preventDefault();
            if (!busy) submit();
          }}
        >
          {creating && <Input label={req("Name")} autoComplete="name" value={name} onChange={(e) => setName(e.currentTarget.value)} maxLength={80} required autoFocus />}

          {!creating && mode !== "code" && (
          <Button variant="ghost" className="w-full justify-center" onClick={() => location.assign("/member")}>Sign in as an invited user</Button>
        )}
        {mode !== "code" && (
            <Input
              label={mode === "password" || mode === "create-password" ? req("Email") : "Email"}
              type="email"
              autoComplete={creating ? "email" : "username webauthn"}
              value={email}
              onChange={(e) => setEmail(e.currentTarget.value)}
              maxLength={254}
              required={mode === "password" || mode === "create-password" || undefined}
            />
          )}

          {mode === "password" && <CurrentPassword value={password} onChange={setPassword} />}

          {mode === "create-password" && (
            <>
              <Input
                label={req("Password")}
                type="password"
                autoComplete="new-password"
                placeholder="At least 12 characters"
                value={password}
                onChange={(e) => setPassword(e.currentTarget.value)}
                minLength={12}
                required
              />
              <Input
                label={req("Confirm password")}
                type="password"
                autoComplete="new-password"
                placeholder="Repeat the password"
                value={confirm}
                onChange={(e) => setConfirm(e.currentTarget.value)}
                minLength={12}
                required
              />
            </>
          )}

          {mode === "code" && <AuthenticatorCode value={code} onChange={setCode} autoFocus />}

          <div className="grid gap-2">
            {mode === "sign-in" && (
              <>
                <Button type="submit" variant="primary" icon={<FingerprintIcon />} loading={busy === "passkey"} className="w-full justify-center">
                  Continue with passkey
                </Button>
                <Button type="button" icon={<PasswordIcon />} className="w-full justify-center" onClick={() => switchTo("password")}>
                  Use password
                </Button>
                <Button type="button" icon={<IdentificationCardIcon />} loading={busy === "sso"} className="w-full justify-center" onClick={() => signIn("sso")}>
                  Single sign-on
                </Button>
              </>
            )}
            {mode === "password" && (
              <>
                <Button type="submit" variant="primary" loading={busy === "password"} className="w-full justify-center">
                  Sign in
                </Button>
                <Button type="button" className="w-full justify-center" onClick={() => switchTo("sign-in")}>
                  Other ways to sign in
                </Button>
              </>
            )}
            {mode === "code" && (
              <>
                <Button type="submit" variant="primary" loading={busy === "code"} className="w-full justify-center">
                  Verify
                </Button>
                <Button type="button" className="w-full justify-center" onClick={() => switchTo("password")}>
                  Back
                </Button>
              </>
            )}
            {mode === "create" && (
              <>
                <Button type="submit" variant="primary" icon={<FingerprintIcon />} loading={busy === "create"} className="w-full justify-center">
                  Create with passkey
                </Button>
                <Button type="button" icon={<PasswordIcon />} className="w-full justify-center" onClick={() => switchTo("create-password")}>
                  Create with password
                </Button>
              </>
            )}
            {mode === "create-password" && (
              <>
                <Button type="submit" variant="primary" loading={busy === "create"} className="w-full justify-center">
                  Create account
                </Button>
                <Button type="button" icon={<FingerprintIcon />} className="w-full justify-center" onClick={() => switchTo("create")}>
                  Use a passkey instead
                </Button>
              </>
            )}
          </div>
        </form>

        {!creating && mode !== "code" && (
          <Button variant="ghost" className="w-full justify-center" onClick={() => location.assign("/member")}>Sign in as an invited user</Button>
        )}
        {mode !== "code" && (
          <Button variant="ghost" className="w-full justify-center" onClick={() => switchTo(creating ? "sign-in" : "create")}>
            {creating ? "I already have an account" : "Create an account"}
          </Button>
        )}
      </LayerCard>
    </main>
  );
}
