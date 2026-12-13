import { useEffect, useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Text } from "@cloudflare/kumo/components/text";
import { HandIcon, SunHorizonIcon, WarningCircleIcon } from "@phosphor-icons/react";
import { backend, NotConnectedError } from "../lib/backend";
import type { ConnectPhase } from "../lib/types";
import { navigate } from "../lib/router";
import { deviceById, getState, isMine, openDialog, sessionSettingsFor, useStore } from "../lib/store";
import { deviceIcon } from "../lib/icons";

/** Entry point for every Connect button and palette item. */
export function startConnect(id: string) {
  const d = deviceById(id);
  if (!d) return;
  const other = getState().sessions.find((s) => s.deviceId === id && !isMine(s));
  if (other) return openDialog("in-use", { deviceId: id });
  if (sessionSettingsFor(id).fullscreen_on_start && document.fullscreenEnabled) {
    void document.documentElement.requestFullscreen().catch(() => {});
  }
  navigate(`/connect/${id}`);
}

const fmt = (s: number) => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;

export function ConnectPage({ id }: { id: string }) {
  const device = useStore((s) => s.devices.find((d) => d.id === id));
  const [phase, setPhase] = useState<ConnectPhase>(() => (device?.status === "offline" ? "waking" : "connecting"));
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [seconds, setSeconds] = useState(0);

  useEffect(() => {
    document.title = `Connecting to ${device?.name ?? "device"} | Remote`;
  }, [device?.name]);

  // The backend drives the phases. This page only shows them.
  useEffect(() => {
    if (!deviceById(id)) return;
    const ctrl = new AbortController();
    setError(null);
    backend
      .connect(id, setPhase, ctrl.signal)
      .then(() => !ctrl.signal.aborted && navigate(`/session/${id}`, { replace: true }))
      .catch((e: unknown) => {
        if (ctrl.signal.aborted) return;
        setError(e instanceof NotConnectedError ? "No backend is connected yet." : e instanceof Error ? e.message : String(e));
      });
    return () => ctrl.abort();
  }, [id, attempt]);

  useEffect(() => {
    setSeconds(0);
    if (error) return;
    const tick = setInterval(() => setSeconds((s) => s + 1), 1000);
    return () => clearInterval(tick);
  }, [phase, error, attempt]);

  if (!device) {
    return (
      <Centered>
        <Text variant="heading" as="h1">
          This device isn't on the server any more
        </Text>
        <Button onClick={() => navigate("/devices")}>Back to devices</Button>
      </Centered>
    );
  }

  const DevIcon = deviceIcon(device.type);
  const content = {
    waking: {
      icon: <SunHorizonIcon size={24} />,
      title: `Waking ${device.name}`,
      body: device.wakeRelay ? `Sent a wake signal through ${device.wakeRelay}. Waiting for it to come online.` : "Sent a wake signal. Waiting for it to come online.",
      timer: `${fmt(seconds)} so far`,
    },
    approval: {
      icon: <HandIcon size={24} />,
      title: "Waiting for approval",
      body: `Someone at ${device.name} needs to allow this connection.`,
      timer: `${fmt(seconds)} so far`,
    },
    connecting: {
      icon: <DevIcon size={24} />,
      title: `Connecting to ${device.name}`,
      body: "Starting an encrypted session…",
      timer: "",
    },
  }[phase];

  if (error) {
    return (
      <Centered>
        <span className="flex size-12 items-center justify-center rounded-xl bg-kumo-base text-kumo-danger ring ring-kumo-line" aria-hidden>
          <WarningCircleIcon size={24} />
        </span>
        <div className="grid gap-1.5 text-center" role="alert">
          <Text as="h1" variant="heading">
            Couldn't connect to {device.name}
          </Text>
          <Text variant="secondary">{error}</Text>
        </div>
        <div className="flex gap-2">
          <Button onClick={() => navigate(`/devices/${device.id}`)}>Back</Button>
          <Button variant="primary" onClick={() => setAttempt((a) => a + 1)}>
            Try again
          </Button>
        </div>
      </Centered>
    );
  }

  return (
    <Centered>
      <span className="flex size-12 items-center justify-center rounded-xl bg-kumo-base text-kumo-default ring ring-kumo-line" aria-hidden>
        {content.icon}
      </span>
      <div className="grid gap-1.5 text-center">
        {/* Only the phase is announced. The ticking timer stays out of the live region. */}
        <div className="grid gap-1.5" role="status" aria-live="polite">
          <Text as="h1" variant="heading">
            {content.title}
          </Text>
          <Text variant="secondary">{content.body}</Text>
        </div>
        <span className="h-5 text-base text-kumo-subtle tabular-nums">{content.timer}</span>
      </div>
      <div className="h-1.5 w-60 overflow-hidden rounded-full bg-kumo-fill" aria-hidden>
        <div className="h-full w-1/3 animate-[indeterminate_1.2s_ease-in-out_infinite] rounded-full bg-kumo-brand" />
      </div>
      <Button onClick={() => navigate(`/devices/${device.id}`)}>Cancel</Button>
    </Centered>
  );
}

function Centered({ children }: { children: React.ReactNode }) {
  return (
    <main className="flex h-svh flex-col items-center justify-center gap-5 bg-kumo-canvas px-6">
      <div className="flex w-full max-w-md flex-col items-center gap-5">{children}</div>
    </main>
  );
}
