// Pair on device: Remote Host opens /devices/pair?request=<id> here. The owner, signed in, sees which computer is
// waiting, where it connected from and the code it shows, then confirms or denies. Confirming may ask "Confirm it's
// you" first; the computer receives its credential over its own connection, never through this page.
import { useEffect, useState } from "react";
import { Banner } from "@cloudflare/kumo/components/banner";
import { Button } from "@cloudflare/kumo/components/button";
import { Empty } from "@cloudflare/kumo/components/empty";
import { LayerCard } from "@cloudflare/kumo/components/layer-card";
import { AppShell } from "../components/shell";
import { backend, type PairingRequestPreview } from "../lib/backend";
import { AppLink, navigate } from "../lib/router";
import { failed, toasts, useStore } from "../lib/store";
import { isAdmin, isOwner } from "../lib/access";

const crumbs = [{ label: "Computers", href: "/devices" }, { label: "Pair device" }];

export function PairRequestPage({ request }: { request: string }) {
  const owner = useStore(s => isAdmin(s.me));
  const showDiagnostics = useStore(s => isOwner(s.me));
  const [preview, setPreview] = useState<PairingRequestPreview | null>(null);
  const [error, setError] = useState("");
  const [finishError, setFinishError] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [busy, setBusy] = useState<"confirm" | "deny" | null>(null);

  useEffect(() => {
    if (!owner) return;
    let live = true;
    setPreview(null);
    setError("");
    setFinishError(false);
    void backend.previewPairingRequest(request).then(
      result => { if (live) setPreview(result); },
      e => { if (live) setError(e instanceof Error ? e.message : "This pairing request has expired or was already used."); },
    );
    return () => { live = false; };
  }, [request, owner, attempt]);

  const finish = async (action: "confirm" | "deny") => {
    if (busy) return;
    setBusy(action);
    setFinishError(false);
    try {
      if (action === "confirm") await backend.confirmPairingRequest(request);
      else await backend.denyPairingRequest(request);
      toasts.add({ title: action === "confirm" ? "Device paired" : "Pairing denied", timeout: 5000 });
      navigate("/devices");
    } catch (e) {
      failed(action === "confirm" ? "Couldn't pair the device" : "Couldn't deny pairing", e);
      setBusy(null);
      setFinishError(true);
    }
  };

  if (!owner || error)
    return (
      <AppShell crumbs={crumbs}>
        <Empty
          title={!owner ? "Only the dashboard owner can pair computers" : "This pairing request isn't available"}
          description={!owner ? "Sign in as the owner to pair this computer." : `${error} You can start a new request in Remote Host.`}
          contents={<div className="flex flex-wrap justify-center gap-2">
            <Button onClick={() => navigate("/devices")}>Go to computers</Button>
            {owner && <Button onClick={() => setAttempt(n => n + 1)}>Check again</Button>}
            {showDiagnostics && <AppLink className="self-center text-kumo-brand hover:underline" href="/settings/diagnostics">Troubleshoot</AppLink>}
          </div>}
        />
      </AppShell>
    );

  return (
    <AppShell crumbs={crumbs}>
      <div className="mx-auto grid w-full max-w-xl gap-6 py-6">
        <h1 className="m-0 text-xl font-semibold text-kumo-default">Pair this computer?</h1>
        {!preview ? <p role="status" className="text-base text-kumo-subtle">Checking the pairing request</p> : <LayerCard className="grid gap-4 p-6">
            <div className="grid gap-1">
              <span className="text-base text-kumo-subtle">Code on the computer</span>
              <span data-testid="pairing-request-code" className="font-mono text-2xl font-semibold text-kumo-default"
                aria-label={preview ? "Code " + preview.code.split("").join(" ") : undefined}>
                {preview?.code ?? " "}
              </span>
            </div>
            <dl className="m-0 grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1 text-base">
              <dt className="text-kumo-subtle">Computer</dt>
              <dd className="m-0 truncate font-medium">{preview?.name}</dd>
              <dt className="text-kumo-subtle">Connected from</dt>
              <dd className="m-0 font-mono break-all" data-testid="pairing-ip">
                {preview?.ip}{preview?.sameAddress ? <span className="font-sans text-kumo-subtle"> (same address as this browser)</span>
                  : preview?.sameNetwork && <span className="font-sans text-kumo-subtle"> (same network as this browser)</span>}
              </dd>
            </dl>
        </LayerCard>}
        <Banner
          variant="alert"
          size="sm"
          title="Only confirm your own computer"
          description="Pairing lets this computer connect to your dashboard and receive your keystrokes when you control it. If someone sent you this link, or the code or address doesn't match, deny it."
        />
        {finishError && <p className="text-base text-kumo-subtle" role="status">
          Check that Remote Host is still waiting, then try again.
          {showDiagnostics && <> <AppLink className="text-kumo-brand hover:underline" href="/settings/diagnostics">Troubleshoot</AppLink></>}
        </p>}
        <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
          <Button disabled={!preview || busy === "confirm"} loading={busy === "deny"} onClick={() => void finish("deny")}>Deny</Button>
          <Button variant="primary" disabled={!preview || busy === "deny"} loading={busy === "confirm"} onClick={() => void finish("confirm")}>Confirm</Button>
        </div>
      </div>
    </AppShell>
  );
}
