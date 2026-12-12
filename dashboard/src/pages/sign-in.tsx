import { useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Input } from "@cloudflare/kumo/components/input";
import { LayerCard } from "@cloudflare/kumo/components/layer-card";
import { Text } from "@cloudflare/kumo/components/text";
import { KeyIcon } from "@phosphor-icons/react";
import { actions } from "../lib/store";
import { BrandMark } from "../components/shell";

export function SignInPage() {
  const [email, setEmail] = useState("");
  const [withPassword, setWithPassword] = useState(false);
  const [password, setPassword] = useState("");
  document.title = "Sign in | Remote";
  const [busy, setBusy] = useState<"passkey" | "password" | "sso" | null>(null);
  const signIn = async (method: "passkey" | "password" | "sso") => {
    setBusy(method);
    await actions.signIn(method, email.trim(), method === "password" ? password : undefined);
    setBusy(null);
    // Routes sends a signed-in user on to the page they asked for.
  };

  return (
    <main className="flex h-dvh items-center justify-center overflow-auto bg-kumo-canvas p-4">
      <div className="grid w-full max-w-sm gap-6">
        <div className="flex items-center gap-2.5">
          <BrandMark />
          <Text bold>Remote</Text>
        </div>
        <LayerCard className="grid gap-6 px-6 py-6">
          <div className="grid gap-1.5">
            <Text as="h1" variant="heading" size="lg">
              Sign in
            </Text>
            <Text variant="secondary">Use the account your admin set up for you.</Text>
          </div>
          <form
            className="grid gap-4"
            onSubmit={(e) => {
              e.preventDefault();
              signIn(withPassword ? "password" : "passkey");
            }}
          >
            <Input label="Email" type="email" autoComplete="username webauthn" value={email} onChange={(e) => setEmail(e.currentTarget.value)} required />
            {withPassword ? (
              <>
                <Input label="Password" type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.currentTarget.value)} required autoFocus />
                <Button type="submit" variant="primary" loading={busy === "password"} className="w-full justify-center">
                  Sign in
                </Button>
                <Button type="button" variant="ghost" className="w-full justify-center" onClick={() => setWithPassword(false)}>
                  Use a passkey instead
                </Button>
              </>
            ) : (
              <>
                <Button type="submit" variant="primary" icon={<KeyIcon />} loading={busy === "passkey"} className="w-full justify-center">
                  Continue with passkey
                </Button>
                <Button type="button" className="w-full justify-center" onClick={() => setWithPassword(true)}>
                  Use password
                </Button>
              </>
            )}
          </form>
          <div className="flex items-center gap-3 text-sm text-kumo-subtle">
            <span className="h-px flex-1 bg-kumo-hairline" />
            or
            <span className="h-px flex-1 bg-kumo-hairline" />
          </div>
          <Button className="w-full justify-center" loading={busy === "sso"} onClick={() => signIn("sso")}>
            Single sign-on
          </Button>
        </LayerCard>
        <Text variant="secondary" size="sm" DANGEROUS_className="text-center">
          Trouble signing in? Ask the admin of this server.
        </Text>
      </div>
    </main>
  );
}
