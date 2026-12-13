import { useEffect, useState } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Banner } from "@cloudflare/kumo/components/banner";
import { Button, LinkButton } from "@cloudflare/kumo/components/button";
import { Input } from "@cloudflare/kumo/components/input";
import { Select } from "@cloudflare/kumo/components/select";
import { Switch } from "@cloudflare/kumo/components/switch";
import { Tabs } from "@cloudflare/kumo/components/tabs";
import { Text } from "@cloudflare/kumo/components/text";
import { ArchiveIcon, DownloadSimpleIcon, WarningIcon } from "@phosphor-icons/react";
import type { Backup, ServerSettings, Service } from "../lib/types";
import { navigate } from "../lib/router";
import { actions, useStore } from "../lib/store";
import { globalFields } from "../lib/settings";
import { Card, ConfirmDialog, PageHeader, Row, SearchInput, SectionHeading, SettingRow } from "../components/common";
import { ScopeSettings } from "../components/scope-settings";
import { AppShell } from "../components/shell";

type Tab = "general" | "health" | "backups";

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
          { value: "backups", label: "Backups" },
        ]}
        listClassName="w-full border-b border-kumo-line"
      />
      {tab === "general" ? <General /> : tab === "health" ? <Health /> : <Backups />}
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
      <ScopeSettings fields={fields} values={draft} query={query} onChange={(k, v) => setDraft({ ...draft, [k]: v })} />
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

// ---------- backups ----------

function Backups() {
  const saved = useStore((s) => s.backupSettings);
  const list = useStore((s) => s.backups);
  const [draft, setDraft] = useState(saved);
  useEffect(() => setDraft(saved), [saved]);
  const dirty = (Object.keys(draft) as (keyof typeof draft)[]).some((k) => draft[k] !== saved[k]);
  const [restoring, setRestoring] = useState<Backup | null>(null);
  const [restoreOpen, setRestoreOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const latest = list[0];

  return (
    <>
      <section className="grid grid-cols-[minmax(0,1fr)] gap-3">
        <SectionHeading
          title="Automatic backups"
          description="Saves users, devices, settings and the event log."
          actions={
            <Button
              variant="primary"
              icon={<ArchiveIcon />}
              loading={busy}
              onClick={async () => {
                setBusy(true);
                await actions.backUpNow();
                setBusy(false);
              }}
            >
              Back up now
            </Button>
          }
        />
        <Card>
          <SettingRow label="Back up automatically" help={latest ? `Last backup ${latest.when}, ${latest.size}.` : "No backups yet."}>
            <Switch aria-label="Back up automatically" checked={draft.auto} onCheckedChange={(v) => setDraft({ ...draft, auto: v })} />
          </SettingRow>
          <SettingRow label="Schedule" help="When backups run.">
            <Select aria-label="Schedule" className="w-48" disabled={!draft.auto} value={draft.schedule} onValueChange={(v) => setDraft({ ...draft, schedule: v as string })} items={{ "Daily at 03:00": "Daily at 03:00", "Weekly on Sunday": "Weekly on Sunday", "Every 6 hours": "Every 6 hours" }} />
          </SettingRow>
          <SettingRow label="Keep" help="Older backups are deleted.">
            <Select aria-label="Keep" className="w-48" value={draft.keep} onValueChange={(v) => setDraft({ ...draft, keep: v as string })} items={{ "Last 7": "Last 7", "Last 14": "Last 14", "Last 30": "Last 30" }} />
          </SettingRow>
          <SettingRow label="Location" help="A folder or network share on this server.">
            <Input aria-label="Location" className="w-48" placeholder="Folder path" value={draft.location} onChange={(e) => setDraft({ ...draft, location: e.currentTarget.value })} />
          </SettingRow>
        </Card>
        <div className="flex justify-end gap-2">
          <Button disabled={!dirty} onClick={() => setDraft(saved)}>
            Cancel
          </Button>
          <Button variant="primary" disabled={!dirty} onClick={() => actions.saveBackupSettings(draft)}>
            Save changes
          </Button>
        </div>
      </section>
      <section className="grid grid-cols-[minmax(0,1fr)] gap-3">
        <SectionHeading title="Backups" />
        <Card>
          {list.length === 0 && <Nothing text="No backups yet." />}
          {list.map((b) => (
            <Row key={b.id} className="flex-wrap">
              <Text bold DANGEROUS_className="flex-1 min-w-36">
                {b.when}
              </Text>
              <span className="w-20 text-base text-kumo-subtle">{b.size}</span>
              <span className="w-48 text-base text-kumo-subtle">{b.kind}</span>
              <div className="flex gap-2">
                <Button variant="ghost" icon={<DownloadSimpleIcon />} onClick={() => actions.downloadBackup(b.id)}>
                  Download
                </Button>
                {b.current ? (
                  <Button disabled title="This backup matches the current setup">
                    Restore
                  </Button>
                ) : (
                  <Button
                    onClick={() => {
                      setRestoring(b);
                      setRestoreOpen(true);
                    }}
                  >
                    Restore
                  </Button>
                )}
              </div>
            </Row>
          ))}
        </Card>
      </section>
      <ConfirmDialog
        open={restoreOpen}
        onOpenChange={setRestoreOpen}
        title="Restore this backup?"
        description={`Everything changes back to ${restoring?.when ?? "that backup"}. Active sessions end and the server restarts.`}
        confirm="Restore"
        onConfirm={() => restoring && actions.restoreBackup(restoring.id)}
      />
    </>
  );
}
