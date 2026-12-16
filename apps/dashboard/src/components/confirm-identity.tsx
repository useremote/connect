// "Confirm it's you": the owner proves who they are again before an action that needs a recent sign-in (the
// terminal, invitations, approvals, wider permissions, pairing, signing out other browsers). The server answers such
// actions with 403 { reverify: true } when the last proof is more than a few minutes old.
import { useEffect, useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { FingerprintIcon, IdentificationCardIcon } from "@phosphor-icons/react";
import { authenticatePasskey, call, setStepUpHandler } from "../lib/remote-backend";
import type { AuthSettings } from "../lib/types";
import { AuthenticatorCode, CurrentPassword } from "../pages/sign-in";

export type Methods = AuthSettings & { passkeys: unknown[] };

/**
 * The dialog itself. `methods` opens it. Single sign-on leaves the page, so it is offered only where the page can finish
 * the proof when it comes back (`ssoNext`, the terminal).
 */
export function ConfirmIdentity({ methods, description, cancel, retry, ssoNext }: {
  methods?: Methods; description: string; cancel: () => void; retry: () => void; ssoNext?: string;
}) {
  const [busy, setBusy] = useState<"passkey" | "password" | "sso" | null>(null);
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const [error, setError] = useState("");
  const reset = () => {
    setPassword("");
    setCode("");
    setError("");
  };
  const close = () => {
    reset();
    cancel();
  };
  const confirm = async (method: NonNullable<typeof busy>) => {
    if (busy) return;
    setBusy(method);
    setError("");
    try {
      if (method === "sso") {
        const { url } = await call<{ url: string }>("POST", "/api/auth/reverify/sso", { next: ssoNext });
        location.assign(url);
        return;
      }
      if (method === "passkey") await authenticatePasskey("reverify");
      else await call("POST", "/api/auth/reverify/password", { password, code });
      reset();
      retry();
    } catch (e) {
      setCode("");
      setError(e instanceof Error ? e.message : "Couldn't confirm your identity. Try again.");
    } finally {
      setBusy(null);
    }
  };
  return (
    <Dialog.Root open={!!methods} onOpenChange={open => { if (!open && !busy) close(); }}>
      <Dialog size="base" className="grid gap-5 p-6">
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">Confirm it's you</Dialog.Title>
          <Dialog.Description className="text-sm text-kumo-subtle">{description}</Dialog.Description>
        </div>
        {methods?.password && (
          <form className="grid gap-4" onSubmit={e => { e.preventDefault(); void confirm("password"); }}>
            <CurrentPassword value={password} onChange={setPassword} />
            {methods.totp && <AuthenticatorCode value={code} onChange={setCode} />}
            <Button className="w-full justify-center" variant="primary" type="submit" disabled={!!busy} loading={busy === "password"}>Confirm</Button>
          </form>
        )}
        {error && <p role="alert" className="text-sm text-kumo-danger">{error}</p>}
        <div className="grid gap-2">
          {!!methods?.passkeys.length && (
            <Button className="w-full justify-center" variant={methods.password ? "secondary" : "primary"} icon={<FingerprintIcon />} disabled={!!busy} loading={busy === "passkey"} onClick={() => void confirm("passkey")}>
              Continue with passkey
            </Button>
          )}
          {ssoNext && methods?.sso?.linked && (
            <Button className="w-full justify-center" icon={<IdentificationCardIcon />} disabled={!!busy} loading={busy === "sso"} onClick={() => void confirm("sso")}>Single sign-on</Button>
          )}
          <Button className="w-full justify-center" variant="ghost" disabled={!!busy} onClick={close}>Cancel</Button>
        </div>
      </Dialog>
    </Dialog.Root>
  );
}

/**
 * Mounted once. When an action needs a recent sign-in, the backend asks here: the dialog opens, and the action is
 * retried once the owner has confirmed, or given up when they cancel.
 */
export function StepUpDialog() {
  const [pending, setPending] = useState<{ methods: Methods; reason: string; done: (confirmed: boolean) => void }>();
  useEffect(() => setStepUpHandler(async reason => {
    const methods = await call<Methods>("GET", "/api/auth/settings");
    return new Promise<boolean>(resolve => setPending({ methods, reason, done: resolve }));
  }), []);
  const finish = (confirmed: boolean) => {
    pending?.done(confirmed);
    setPending(undefined);
  };
  return (
    <ConfirmIdentity
      methods={pending?.methods}
      description={`${pending?.reason ?? ""} You won't be asked again for a few minutes.`.trim()}
      cancel={() => finish(false)}
      retry={() => finish(true)}
    />
  );
}
