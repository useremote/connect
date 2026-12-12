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
import { actions, toasts, useStore } from "../lib/store";
import { Card, ConfirmDialog, NoMatches, PageHeader, Row, SearchInput, SectionHeading, SettingRow, SettingsSearchScope, SettingsSection } from "../components/common";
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

type K = keyof ServerSettings;
type Field =
  | { kind: "select"; key: K; label: string; options: string[] }
  | { kind: "switch"; key: K; label: string }
  | { kind: "input"; key: K; label: string; type?: string; placeholder?: string }
  | { kind: "button"; label: string; button: string; run: () => void };

const sel = (key: K, label: string, options: string[]): Field => ({ kind: "select", key, label, options });
const sw = (key: K, label: string): Field => ({ kind: "switch", key, label });
const inp = (key: K, label: string, type?: string, placeholder?: string): Field => ({ kind: "input", key, label, type, placeholder });

const columns: { title: string; fields: Field[] }[][] = [
  [
    { title: "Server", fields: [inp("serverName", "Server name", "text", "Remote"), inp("publicAddress", "Public address", "url", "https://remote.example.com")] },
    {
      title: "Session defaults",
      fields: [
        sel("defQuality", "Stream quality", ["Low latency", "Balanced", "Best quality"]),
        sel("defFrameRate", "Frame rate", ["30 fps", "60 fps", "90 fps", "120 fps", "144 fps", "Match display"]),
        sw("defAudio", "Play audio"),
        sel("defResolution", "Resolution", ["Match window", "Native", "1080p", "1440p", "4K"]),
        sel("defCodec", "Codec", ["Auto", "AV1", "HEVC", "H.264"]),
        sel("defClipboard", "Clipboard", ["Both ways", "To remote only", "From remote only", "Off"]),
        sw("defLockMouse", "Lock mouse in full screen"),
        sw("defCursor", "Show remote cursor"),
      ],
    },
    {
      title: "Sessions",
      fields: [
        sel("maxSession", "Maximum session length", ["No limit", "1 hour", "4 hours", "8 hours"]),
        sel("idleDisconnect", "Disconnect when idle", ["Never", "After 15 min", "After 30 min", "After 1 hour"]),
        sel("consent", "Ask the person at the device", ["Never", "Notify only", "Always"]),
        sw("fileTransfer", "Allow file transfer"),
        sw("record", "Record sessions"),
        sel("keepRecordings", "Keep recordings for", ["7 days", "30 days", "90 days", "1 year"]),
      ],
    },
    {
      title: "Network",
      fields: [sel("webAccess", "Web interface access", ["This PC only", "LAN only", "LAN and internet"]), sw("webrtc", "Use WebRTC when possible"), inp("turn", "TURN server", "text", "turn:host:3478"), sw("upnp", "UPnP port mapping")],
    },
  ],
  [
    {
      title: "Security",
      fields: [
        sw("twoStep", "Require two-step sign-in"),
        sw("approveDevices", "Approve new devices"),
        sw("lockOnDisconnect", "Lock screen on disconnect"),
        sel("idleTimeout", "Idle timeout", ["15 min", "1 hour", "8 hours", "Never"]),
        sel("lockout", "Lock out after", ["3 failed tries", "5 failed tries", "10 failed tries"]),
        sel("staySignedIn", "Stay signed in for", ["1 day", "7 days", "30 days"]),
        sel("passwordLength", "Minimum password length", ["8 characters", "12 characters", "16 characters"]),
      ],
    },
    {
      title: "Users",
      fields: [
        sel("newAccounts", "New accounts", ["Invite only", "Anyone can sign up"]),
        sel("defaultRole", "Default role", ["User", "Temporary user", "Guest"]),
        sel("tempExpire", "Temporary users expire", ["After 24 hours", "After 7 days", "After 30 days"]),
        sel("guestExpire", "Guest links expire", ["After 1 hour", "After 24 hours", "After 7 days"]),
      ],
    },
    {
      title: "Notifications",
      fields: [inp("smtp", "SMTP server", "text", "smtp.example.com:587"), sw("emailOffline", "Email when a device goes offline"), sw("emailNewPlace", "Email on sign-in from a new place"), inp("webhook", "Webhook URL", "url", "https://example.com/hook")],
    },
    { title: "Updates", fields: [sel("channel", "Update channel", ["Stable", "Pre-release"]), sw("checkUpdates", "Check for updates")] },
    {
      title: "Data",
      fields: [
        sel("keepHistory", "Keep history for", ["30 days", "90 days", "1 year", "Forever"]),
        { kind: "button", label: "Audit log", button: "Export", run: () => navigate("/history/events") },
        { kind: "button", label: "Server configuration", button: "Back up", run: () => navigate("/settings/backups") },
        { kind: "button", label: "API tokens", button: "Manage", run: () => toasts.add({ title: "API tokens arrive with the backend", timeout: 3000 }) },
      ],
    },
  ],
];

function General() {
  const saved = useStore((s) => s.server);
  const [draft, setDraft] = useState(saved);
  const [query, setQuery] = useState("");
  useEffect(() => setDraft(saved), [saved]);
  const dirty = (Object.keys(draft) as K[]).some((k) => draft[k] !== saved[k]);
  const q = query.trim().toLowerCase();
  const anyMatch = !q || columns.flat().some((s) => s.title.toLowerCase().includes(q) || s.fields.some((f) => f.label.toLowerCase().includes(q)));

  const render = (f: Field) => (
    <SettingRow key={f.label} label={f.label}>
      {f.kind === "select" ? (
        <Select aria-label={f.label} className="w-44" value={draft[f.key] as string} onValueChange={(v) => setDraft({ ...draft, [f.key]: v as string })} items={Object.fromEntries(f.options.map((o) => [o, o]))} />
      ) : f.kind === "switch" ? (
        <Switch aria-label={f.label} checked={draft[f.key] as boolean} onCheckedChange={(v) => setDraft({ ...draft, [f.key]: v })} />
      ) : f.kind === "input" ? (
        <Input aria-label={f.label} type={f.type ?? "text"} placeholder={f.placeholder} className="w-56" value={draft[f.key] as string} onChange={(e) => setDraft({ ...draft, [f.key]: e.currentTarget.value })} />
      ) : (
        <Button onClick={f.run}>{f.button}</Button>
      )}
    </SettingRow>
  );

  return (
    <>
      <SearchInput label="Search settings" value={query} onChange={setQuery} className="w-full max-w-80" />
      <SettingsSearchScope query={query}>
        {anyMatch ? (
          <div className="grid items-start gap-6 lg:grid-cols-2">
            {columns.map((col, i) => (
              <div key={i} className="grid gap-6">
                {col.map((s) => (
                  <SettingsSection key={s.title} title={s.title} labels={s.fields.map((f) => f.label)}>
                    {s.fields.map(render)}
                  </SettingsSection>
                ))}
              </div>
            ))}
          </div>
        ) : (
          <NoMatches query={query} />
        )}
      </SettingsSearchScope>
      <div className="flex justify-end gap-2">
        <Button disabled={!dirty} onClick={() => setDraft(saved)}>
          Cancel
        </Button>
        <Button variant="primary" disabled={!dirty} onClick={() => actions.saveServer(draft)}>
          Save changes
        </Button>
      </div>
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
