import { useEffect, useState } from "react";
import { Banner } from "@cloudflare/kumo/components/banner";
import { Button } from "@cloudflare/kumo/components/button";
import { ShieldWarningIcon } from "@phosphor-icons/react";
import { call } from "../lib/remote-backend";
import { failed } from "../lib/store";
import type { SecureDesktop } from "../lib/types";

const text: Record<SecureDesktop, [title: string, body: string]> = {
  uac: ["Windows is asking for permission", "Your mouse and keyboard are paused until someone at the computer answers."],
  locked: ["This computer is locked", "Your mouse and keyboard are paused until someone at the computer unlocks it."],
  other: ["Windows is showing a protected screen", "Your mouse and keyboard are paused until someone at the computer closes it."],
};
/** The server keeps one request per session for this long. */
const AGAIN_MS = 120_000;

/** Why nothing answers the mouse and keyboard, and a way to ask someone to help. */
export function SecureDesktopBanner({ kind, sessionId, canAsk }: { kind: SecureDesktop; sessionId?: string; canAsk: boolean }) {
  const [asked, setAsked] = useState(false);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (!asked) return;
    const timer = setTimeout(() => setAsked(false), AGAIN_MS);
    return () => clearTimeout(timer);
  }, [asked]);
  const [title, body] = text[kind];
  const ask = async () => {
    setBusy(true);
    try {
      await call("POST", `/api/sessions/${encodeURIComponent(sessionId!)}/assistance`);
      setAsked(true);
    } catch (e) {
      failed("Couldn't ask for help", e);
    }
    setBusy(false);
  };
  return (
    <div className="absolute inset-x-3 top-3 z-10 mx-auto max-w-xl rounded-lg bg-kumo-base shadow-lg" role="status">
      <Banner variant="alert" icon={<ShieldWarningIcon />} title={title} description={body}
        action={canAsk && sessionId ? <Button size="sm" loading={busy} disabled={busy || asked} onClick={() => void ask()}>{asked ? "Help requested" : "Ask for help"}</Button> : undefined} />
    </div>
  );
}
