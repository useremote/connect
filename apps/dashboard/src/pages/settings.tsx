import { useEffect, useState } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Banner } from "@cloudflare/kumo/components/banner";
import { Button, LinkButton } from "@cloudflare/kumo/components/button";
import { Tabs } from "@cloudflare/kumo/components/tabs";
import { DownloadSimpleIcon, WarningIcon } from "@phosphor-icons/react";
import type { ServerSettings, Service } from "../lib/types";
import { navigate } from "../lib/router";
import { actions, useStore } from "../lib/store";
import { changeSetting, globalFields } from "../lib/settings";
import { Card, ConfirmDialog, PageHeader, Row, SearchInput, SectionHeading } from "../components/common";
import { ScopeSettings } from "../components/scope-settings";
import { AppShell } from "../components/shell";

type Tab = "general" | "health";

export function SettingsPage({ tab }: { tab: Tab }) {
  return (
    <AppShell crumbs={[{ label: "Settings" }]}>
      <PageHeader title="Settings" description="Applies to every device and user on this server." />
      <Tabs
        variant="underline"
        value={tab}
        onValueChange={(v) => navigate(v === "general" ? "/settings" : `/settings/${v}`)}
        tabs={[
          { value: "general", label: "General" },
          { value: "health", label: "Health" },
        ]}
        listClassName="w-full border-b border-kumo-line"
      />
      {tab === "general" ? <General /> : <Health />}
    </AppShell>
  );
}

// ---------- general ----------

function General() {
  const saved = useStore((s) => s.server);
  const isOwner = useStore((s) => s.me?.role === "Admin");
  const [draft, setDraft] = useState(saved);
  const [query, setQuery] = useState("");
  useEffect(() => setDraft(saved), [saved]);
  const dirty = (Object.keys(draft) as (keyof ServerSettings)[]).some((k) => draft[k] !== saved[k]);
  const fields = isOwner ? globalFields : [];

  return (
    <>
      {fields.length > 0 && <SearchInput label="Search settings" value={query} onChange={setQuery} className="w-full max-w-80" />}
      <ScopeSettings fields={fields} values={draft} query={query} onChange={(k, v) => setDraft(changeSetting(draft, k, v))} />
      {fields.length > 0 && (
        <div className="flex justify-end gap-2">
          <Button disabled={!dirty} onClick={() => setDraft(saved)}>
            Cancel
          </Button>
          <Button variant="primary" disabled={!dirty} onClick={() => actions.saveServer(draft)}>
            Save changes
          </Button>
        </div>
      )}
    </>
  );
}

// ---------- health ----------

function Nothing({ text }: { text: string }) {
  return <div className="px-4 py-8 text-center text-base text-kumo-subtle">{text}</div>;
}

function Health() {
  const services = useStore((s) => s.services);
  const update = useStore((s) => s.update);
  const hostInfo = useStore((s) => s.hostInfo);
  const [restart, setRestart] = useState<Service | null>(null);
  const [restartOpen, setRestartOpen] = useState(false);
  const [updateOpen, setUpdateOpen] = useState(false);
  const statusBadge = { running: ["success", "Running"], stopped: ["neutral", "Stopped"], error: ["error", "Error"] } as const;
  return (
    <>
      {update && (
        <Banner
          variant="alert"
          icon={<WarningIcon weight="fill" />}
          title={`${update.name} ${update.available} is available`}
          description={`You're on ${update.current}. Active sessions end when it restarts.`}
          action={
            <span className="flex gap-2">
              {update.releaseNotesUrl && (
                <LinkButton variant="ghost" href={update.releaseNotesUrl} external>
                  What's new
                </LinkButton>
              )}
              <Button icon={<DownloadSimpleIcon />} onClick={() => setUpdateOpen(true)}>
                Update
              </Button>
            </span>
          }
        />
      )}
      <section className="grid grid-cols-[minmax(0,1fr)] gap-3">
        <SectionHeading title="Services" description="Everything Remote runs on this server." />
        <Card>
          {services.length === 0 && <Nothing text="No service status yet. It appears once the backend reports it." />}
          {services.map((s) => (
            <Row key={s.id} className="flex-wrap py-3">
              <div className="grid min-w-48 flex-1 gap-0.5">
                <span className="text-base font-medium text-kumo-default">{s.name}</span>
                <span className="text-sm text-kumo-subtle">{s.detail}</span>
              </div>
              <span className="w-28">
                <Badge appearance="dot" variant={statusBadge[s.status][0]}>
                  {statusBadge[s.status][1]}
                </Badge>
              </span>
              <span className="w-24 text-base text-kumo-subtle tabular-nums">{s.version}</span>
              <span className="w-28 text-base text-kumo-subtle">{s.uptime && `Up ${s.uptime}`}</span>
              <Button
                variant="ghost"
                onClick={() => {
                  setRestart(s);
                  setRestartOpen(true);
                }}
              >
                Restart
              </Button>
            </Row>
          ))}
        </Card>
      </section>
      <section className="grid grid-cols-[minmax(0,1fr)] gap-3">
        <SectionHeading title="Streaming" description="Detected on this host. Change it in Settings, General." />
        <Card>
          {hostInfo.length === 0 && <Nothing text="Nothing detected yet." />}
          {hostInfo.map(([k, v]) => (
            <Row key={k}>
              <span className="w-48 shrink-0 text-base text-kumo-subtle">{k}</span>
              <span className="text-base text-kumo-default">{v}</span>
            </Row>
          ))}
        </Card>
      </section>
      <ConfirmDialog
        open={restartOpen}
        onOpenChange={setRestartOpen}
        title={`Restart ${restart?.name ?? "service"}?`}
        description={restart?.restartWarning ?? ""}
        confirm="Restart"
        onConfirm={() => restart && actions.restartService(restart.id, restart.name)}
      />
      <ConfirmDialog
        open={updateOpen}
        onOpenChange={setUpdateOpen}
        title={`Update ${update?.name ?? "service"} now?`}
        description="It restarts to finish, so its active sessions end."
        confirm="Update and restart"
        onConfirm={() => update && actions.updateService(update.serviceId, update.name)}
      />
    </>
  );
}
