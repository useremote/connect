// Open terminals, for the owner's Sessions page (server/terminal.ts). Each can be ended here.
import { useEffect, useState } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Button } from "@cloudflare/kumo/components/button";
import { Text } from "@cloudflare/kumo/components/text";
import { TerminalWindowIcon, XCircleIcon } from "@phosphor-icons/react";
import { call } from "../lib/remote-backend";
import { AppLink } from "../lib/router";
import { toasts } from "../lib/store";
import { Card, LocalTimestamp, Row } from "./common";

type Terminal = { id: string; deviceId: string; device: string; user: string; client: string; ip: string; since: string; state: "open" | "opening"; endsAt: string };

export function OpenTerminals() {
  const [rows, setRows] = useState<Terminal[]>([]);
  const [ending, setEnding] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    const load = () => call<Terminal[]>("GET", "/api/terminals").then(r => live && setRows(r), () => {});
    void load();
    const timer = setInterval(load, 5000);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, []);

  const end = async (t: Terminal) => {
    setEnding(t.id);
    try {
      await call("DELETE", `/api/terminals/${t.id}`);
      toasts.add({ title: `Terminal on ${t.device} ended`, timeout: 5000 });
    } catch (e) {
      toasts.add({ title: "Couldn't end the terminal", description: e instanceof Error ? e.message : undefined, variant: "error", timeout: 0 });
    } finally {
      setEnding(null);
      setRows(old => old.filter(r => r.id !== t.id));
    }
  };

  if (!rows.length) return null;
  return (
    <section className="grid gap-3">
      <Text as="h2" variant="heading">Open terminals</Text>
      <Card>
        {rows.map(t => (
          <Row key={t.id} className="flex-wrap justify-between gap-3">
            <div className="flex min-w-0 items-center gap-3">
              <TerminalWindowIcon size={16} className="shrink-0 text-kumo-subtle" aria-hidden />
              <div className="grid min-w-0 gap-0.5 text-base">
                <span className="flex items-center gap-2">
                  <AppLink href={`/devices/${t.deviceId}/terminal`} className="truncate text-kumo-default hover:underline">{t.device}</AppLink>
                  {t.state === "opening" && <Badge variant="secondary">Opening</Badge>}
                </span>
                <span className="text-kumo-subtle">{[t.user, t.client, t.ip].filter(Boolean).join(" · ")}</span>
                <span className="text-kumo-subtle">Since <LocalTimestamp timestamp={t.since} />, ends by <LocalTimestamp timestamp={t.endsAt} /></span>
              </div>
            </div>
            <Button variant="destructive" icon={<XCircleIcon />} loading={ending === t.id} aria-label={`End the terminal on ${t.device}`} onClick={() => void end(t)}>
              End
            </Button>
          </Row>
        ))}
      </Card>
    </section>
  );
}
