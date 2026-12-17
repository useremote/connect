import { useEffect, useMemo, useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Empty } from "@cloudflare/kumo/components/empty";
import { Input } from "@cloudflare/kumo/components/input";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Meter } from "@cloudflare/kumo/components/meter";
import { Tabs } from "@cloudflare/kumo/components/tabs";
import { Text } from "@cloudflare/kumo/components/text";
import { PencilSimpleIcon } from "@phosphor-icons/react";
import { call } from "../lib/remote-backend";
import { colorCapabilities, type DecoderReport } from "@remote/engine-client";
import { decoderReport } from "../lib/stream";
import { isOwnerAccount } from "../lib/owner";
import { isAdmin } from "../lib/access";
import type { Device, DeviceSettings, SessionSettings } from "../lib/types";
import { defaultDeviceSettings, normalizeSettings } from "../lib/types";
import { sessionFields, changeSetting, deviceFields } from "../lib/settings";
import { navigate } from "../lib/router";
import { actions, openDialog, toasts, useStore } from "../lib/store";
import { deviceIcon } from "../lib/icons";
import { Card, DashboardRefreshButton, LocalTimestamp, Meta, NoMatches, PinToggle, Row, SaveBar, SearchInput, SettingRow, SettingsGroup, SettingsSearchScope, SettingsSection, StatusBadge } from "../components/common";
import { DeviceMenu } from "../components/dialogs";
import { ScopeSettings } from "../components/scope-settings";
import { AppShell } from "../components/shell";
import { ConnectButton } from "../components/connect-button";
import { DevicePolicySettings, policyFrom, policyLabels, policyValues, type PolicyKey, type PolicyValues } from "../components/device-policy";
import { FileManager } from "./files";

type DeviceTab = "overview" | "files" | "terminal" | "settings";

/**
 * Whether a terminal can be offered for this device: to the Owner, Admins and Users who were given it (the server
 * says which in `device.terminal`). The tab stays out while the answer is unknown, and goes away when someone turned
 * the terminal off, either in this server's settings or on the computer.
 */
function useTerminalTab(id: string, owner: boolean) {
  const [state, setState] = useState<"unknown" | "on" | "off">("unknown");
  useEffect(() => {
    if (!owner) return;
    let live = true;
    call<{ available: boolean; reason?: string }>("GET", `/api/devices/${id}/terminal`).then(
      r => live && setState(!r.available && /^(Hosting|The terminal) is turned off/i.test(r.reason ?? "") ? "off" : "on"),
      () => live && setState("on"),
    );
    return () => { live = false; };
  }, [id, owner]);
  return owner && state === "on";
}

export const filesAllowed = (device: Device) => device.policy?.privacy.files !== false;

export function DeviceHeader({ device, tab }: { device: Device; tab: DeviceTab }) {
  // Only the owner may rename a device or change its icon (the server refuses anyone else).
  const owner = useStore(s => isAdmin(s.me));
  // Admins and the Owner have files and the terminal; a User only if their account includes them.
  const files = owner || device.fileTransfer === true;
  const terminal = useTerminalTab(device.id, device.terminal === true);
  const Icon = deviceIcon(device.type);
  // A tab appears only when it is allowed, except the one you are on.
  const tabs = [
    { value: "overview", label: "Overview" },
    // Offered to whoever has file transfer; the tab says why files are unavailable when they are.
    ...(files ? [{ value: "files", label: "Files" }] : []),
    ...(terminal || tab === "terminal" ? [{ value: "terminal", label: "Terminal" }] : []),
    { value: "settings", label: "Settings" },
  ];
  const paths: Record<string, string> = { overview: "", files: "/files", terminal: "/terminal", settings: "/settings" };
  return (
    <>
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div className="grid min-w-0 gap-1.5">
          <div className="flex min-w-0 items-center gap-2">
            <Icon size={24} className="shrink-0 text-kumo-default" aria-hidden />
            <Text as="h1" variant="heading" size="lg" truncate DANGEROUS_className="text-2xl leading-8">
              {device.name}
            </Text>
            {owner && (
              <Button
                variant="ghost"
                size="sm"
                shape="square"
                title="Edit name and icon"
                aria-label={`Edit ${device.name}`}
                icon={<PencilSimpleIcon />}
                onClick={() => openDialog("edit-device", { deviceId: device.id })}
              />
            )}
            <StatusBadge status={device.status} />
          </div>
          <Meta>
            {device.os}
            {device.address}
            {device.host}
          </Meta>
        </div>
        <div className="flex items-center gap-2">
          {tab === "overview" && <DashboardRefreshButton />}
          <PinToggle size="base" pinned={device.pinned} name={device.name} onToggle={() => actions.togglePin(device.id)} />
          <DeviceMenu device={device} trigger="secondary" />
          {(tab === "overview" || tab === "files") && <ConnectButton device={device} />}
        </div>
      </div>
      {tabs.length > 1 && <Tabs
        variant="underline"
        value={tab}
        onValueChange={(v) => navigate(`/devices/${device.id}${paths[v] ?? ""}`)}
        tabs={tabs}
        listClassName="w-full border-b border-kumo-line"
      />}
    </>
  );
}

function NotFound() {
  return (
    <AppShell crumbs={[{ label: "Devices", href: "/devices" }, { label: "Not found" }]}>
      <Empty title="This device isn't on the server" contents={<Button onClick={() => navigate("/devices")}>Back to devices</Button>} />
    </AppShell>
  );
}

function HealthMeter({ label, value }: { label: string; value: number }) {
  return (
    <Meter
      label={label}
      value={value}
      customValue={`${value}%`}
      indicatorClassName={value >= 85 ? "from-kumo-warning via-kumo-warning to-kumo-warning" : undefined}
    />
  );
}

function percentage(value: number | undefined) {
  return typeof value === "number" && value >= 0 && value <= 100 ? value : undefined;
}

function formatUptime(seconds: number | undefined) {
  if (seconds === undefined || !Number.isFinite(seconds) || seconds < 0) return;
  const days = Math.floor(seconds / 86400);
  const hours = Math.floor((seconds % 86400) / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  if (days > 0) return `${days}d ${hours}h`;
  if (hours > 0) return `${hours}h ${minutes}m`;
  if (minutes > 0) return `${minutes}m`;
  return `${Math.floor(seconds)}s`;
}

function Detail({ label, children, stacked }: { label: string; children: React.ReactNode; stacked?: boolean }) {
  return (
    <Row className={stacked ? "flex-col items-start gap-1 text-base" : "flex-wrap justify-between gap-y-1 text-base"}>
      <span className="text-kumo-subtle">{label}</span>
      <span className="min-w-0 break-words">{children}</span>
    </Row>
  );
}

export function DeviceOverviewPage({ id }: { id: string }) {
  const device = useStore((s) => s.devices.find((d) => d.id === id));
  if (!device) return <NotFound />;
  const offline = device.status === "offline";
  const health = offline ? undefined : device.health;
  const cpu = percentage(health?.cpu);
  const memory = percentage(health?.memory);
  const uptimes = ([["System uptime", formatUptime(health?.uptime)], ["Engine uptime", formatUptime(health?.engineUptime)],
    ["Remote uptime", formatUptime(health?.appUptime)]] as const).filter(([, value]) => value);
  const hasMeters = cpu !== undefined || memory !== undefined;
  const hasLastSeen = Number.isFinite(Date.parse(device.lastUsed));
  const displays = device.displays ?? [];
  return (
    <AppShell crumbs={[{ label: "Devices", href: "/devices" }, { label: device.name }]}>
      <DeviceHeader device={device} tab="overview" />
      <section className="grid min-w-0 content-start gap-2.5">
        <Text as="h2" variant="heading">Details</Text>
        <Card>
          {hasMeters ? (
            <div className="grid gap-x-6 gap-y-4 px-5 py-4 sm:grid-cols-2">
              {cpu !== undefined && <HealthMeter label="CPU" value={cpu} />}
              {memory !== undefined && <HealthMeter label="Memory" value={memory} />}
            </div>
          ) : (
            <Detail label="CPU and memory"><span className="text-kumo-subtle">{offline ? "Offline" : "Not reported"}</span></Detail>
          )}
          {device.organization?.group && <Detail label="Group">{device.organization.group}</Detail>}
          {device.details.map(([key, value]) => <Detail key={key} label={key}>{value}</Detail>)}
          {health && <Detail label="Engine"><Badge variant={health.enabled ? "success" : "neutral"}>{health.enabled ? "Enabled" : "Stopped"}</Badge></Detail>}
          {uptimes.map(([label, value]) => <Detail key={label} label={label}>{value}</Detail>)}
          {hasLastSeen && <Detail label="Last seen"><LocalTimestamp timestamp={device.lastUsed} /></Detail>}
          {displays.length > 0 && (
            <Detail label="Displays">
              <ul className="space-y-1.5 text-right">
                {displays.map(display => (
                  <li key={display.id}>
                    {display.label}
                    {display.resolution && <span className="text-kumo-subtle">, {display.resolution}</span>}
                  </li>
                ))}
              </ul>
            </Detail>
          )}
          {device.organization?.notes && <Detail label="Private notes" stacked>{device.organization.notes}</Detail>}
        </Card>
      </section>
      {device.activity.length > 0 && (
        <section className="grid min-w-0 content-start gap-2.5">
          <Text as="h2" variant="heading">Recent activity</Text>
          <Card>
            {device.activity.map(([text, when]) => (
              <Row key={text + when} className="flex-wrap justify-between gap-y-1 text-base">
                <span>{text}</span>
                {Number.isFinite(Date.parse(when)) && (
                  <span className="text-kumo-subtle"><LocalTimestamp timestamp={when} /></span>
                )}
              </Row>
            ))}
          </Card>
        </section>
      )}
    </AppShell>
  );
}

export function DeviceFilesPage({ id }: { id: string }) {
  const device = useStore((s) => s.devices.find((d) => d.id === id));
  const allowed = useStore(s => isAdmin(s.me) || device?.fileTransfer === true);
  if (!device) return <NotFound />;
  if (!allowed) return <DeviceOverviewPage id={id} />;
  return (
    <AppShell crumbs={[{ label: "Devices", href: "/devices" }, { label: device.name }, { label: "Files" }]}>
      <DeviceHeader device={device} tab="files" />
      <FileManager key={device.id} id={device.id} name={device.name} />
    </AppShell>
  );
}

const generalLabels = ["General", "Device name"];
const removeLabels = ["Delete device", "Delete from this server"];

export function DeviceSettingsPage({ id }: { id: string }) {
  const owner = useStore(s => isOwnerAccount(s.me) || isAdmin(s.me));
  const device = useStore((s) => s.devices.find((d) => d.id === id));
  // New devices start from the owner's "Stream defaults", so Reset returns to those, as the server does.
  const server = useStore((s) => s.server);
  const defaults = useStore(s => s.sessionDefaults);
  const savedViewer = useStore(s => s.sessionSettings[id] ?? s.sessionDefaults);
  const [viewer, setViewer] = useState(savedViewer);
  useEffect(() => setViewer(savedViewer), [savedViewer]);
  const viewerChanged = Object.entries(viewer).some(([key, value]) => savedViewer[key as keyof SessionSettings] !== value);
  const resetTo = useMemo(() => normalizeSettings(defaultDeviceSettings, server), [server]);
  const [draft, setDraft] = useState<DeviceSettings | undefined>(device && normalizeSettings(defaultDeviceSettings, device.settings));
  const [name, setName] = useState(device?.name ?? "");
  const [policy, setPolicy] = useState<PolicyValues | undefined>(device && policyValues(device));
  const [query, setQuery] = useState("");
  const [saving, setSaving] = useState(false);
  const [decoders, setDecoders] = useState<DecoderReport>();
  useEffect(() => {
    let live = true;
    void decoderReport(Math.round(innerWidth * devicePixelRatio), Math.round(innerHeight * devicePixelRatio),
      viewer.stream_fps || 60, viewer.stream_bitrate).then(report => { if (live) setDecoders(report); });
    return () => { live = false; };
  }, [viewer.stream_fps, viewer.stream_bitrate]);
  useEffect(() => {
    setDraft(device && normalizeSettings(defaultDeviceSettings, device.settings));
    setName(device?.name ?? "");
  }, [device?.id, device?.name, device?.settings]);
  useEffect(() => setPolicy(device && policyValues(device)), [device?.id, device?.policy]);
  if (!device || !draft || !policy) return <NotFound />;

  const color = colorCapabilities(draft, device.health?.codecs, decoders);
  const colorReason = (host: boolean, browser: boolean, feature: string) =>
    !device.health?.codecs ? "Connect the host to check its encoder."
      : !host ? `The selected encoder and codec cannot stream ${feature}.`
      : !decoders ? "Checking browser support."
      : !browser ? `This browser cannot decode ${feature}.` : undefined;
  const colorReasons = {
    hdr_enabled: colorReason(color.hdrHost.length > 0, color.hdr.length > 0, "HDR"),
    chroma_444_enabled: colorReason(color.chromaHost, color.chroma, "4:4:4 video"),
  };
  const saved = normalizeSettings(defaultDeviceSettings, device.settings);
  const savedPolicy = policyValues(device);
  const trimmedName = name.trim();
  const deviceChanged = owner && (name !== device.name || (Object.keys(draft) as (keyof DeviceSettings)[]).some((k) => draft[k] !== saved[k]));
  const policyChanged = owner && (Object.keys(policy) as PolicyKey[]).some(k => policy[k] !== savedPolicy[k]);
  const q = query.trim().toLowerCase();
  const matches = (list: string[]) => !q || list.some(l => l.toLowerCase().includes(q));
  const deviceWords = [...generalLabels, ...policyLabels, ...removeLabels, ...deviceFields.flatMap(f => [f.section, f.label, f.help ?? "", f.tip ?? ""])];
  const viewerWords = sessionFields.flatMap(f => [f.section, f.label, f.help ?? "", f.tip ?? ""]);

  async function save() {
    if (!device || !draft || !policy) return;
    setSaving(true);
    let ok = true;
    if (viewerChanged) {
      if (Object.entries(defaults).every(([key, value]) => viewer[key as keyof SessionSettings] === value)) actions.clearSessionSettings(id);
      else actions.restoreSessionSettings(id, viewer);
    }
    if (deviceChanged) ok = (await actions.saveDeviceSettings(device.id, draft, trimmedName, true)) && ok;
    if (policyChanged) ok = (await actions.saveDevicePolicy(device.id, policyFrom(policy), true)) && ok;
    setSaving(false);
    if (ok) toasts.add({ title: "Settings saved", timeout: 5000 });
  }

  const deviceGroup = matches(deviceWords) && (
    <SettingsGroup key="device" id="device-settings" title="This device" description={owner ? "For everyone who connects to this device." : "Only admins can change device settings."}>
      <SettingsSearchScope query={query}>
        <SettingsSection title="General" labels={generalLabels}>
          <SettingRow label="Device name">
            <Input aria-label="Device name" disabled={!owner} className="w-56" maxLength={60} value={name} onChange={(e) => setName(e.currentTarget.value)}
              error={owner && !trimmedName ? "Enter a device name." : undefined} />
          </SettingRow>
        </SettingsSection>
      </SettingsSearchScope>
      <ScopeSettings locked={!owner} fields={deviceFields} gpus={device.health?.codecs?.gpus} displays={device.displays} disabledReasons={colorReasons} values={draft} query={query}
        onChange={(k, v) => setDraft(d => d && { ...d, [k]: v })} defaults={resetTo} onResetMany={entries => setDraft(d => d && { ...d, ...entries })} showNoMatches={false} />
      <SettingsSearchScope query={query}>
        <DevicePolicySettings values={policy} locked={!owner} onChange={(key, on) => setPolicy(p => p && { ...p, [key]: on })} />
      </SettingsSearchScope>
      {owner && (
        <SettingsSearchScope query={query}>
          <SettingsSection title="Delete device" labels={removeLabels}>
            <SettingRow label="Delete from this server" help="Any active session ends. The computer has to pair again to come back.">
              <Button variant="secondary-destructive" onClick={() => openDialog("remove", { deviceId: device.id })}>
                Delete device
              </Button>
            </SettingRow>
          </SettingsSection>
        </SettingsSearchScope>
      )}
    </SettingsGroup>
  );
  const viewerGroup = matches(viewerWords) && (
    <SettingsGroup key="viewer" id="viewer-settings" title="Your viewer preferences" description="Only for you, in this browser.">
      <ScopeSettings fields={sessionFields} values={viewer} query={query} onChange={(key, value) => setViewer(v => changeSetting(v, key, value))}
        defaults={defaults} onResetMany={values => setViewer(v => ({ ...v, ...values }))} showNoMatches={false} />
    </SettingsGroup>
  );

  return (
    <AppShell crumbs={[{ label: "Devices", href: "/devices" }, { label: device.name, href: `/devices/${device.id}` }, { label: "Settings" }]}>
      <DeviceHeader device={device} tab="settings" />
      <div className="grid w-full max-w-[800px] grid-cols-[minmax(0,1fr)] gap-10">
        <SearchInput label="Search device settings" value={query} onChange={setQuery} className="w-full max-w-80" />
        {!deviceGroup && !viewerGroup && <NoMatches query={query} />}
        {viewerGroup}
        {deviceGroup}
        <SaveBar dirty={viewerChanged || deviceChanged || policyChanged} saving={saving}
          problem={deviceChanged && !trimmedName ? "Enter a device name." : undefined} onSave={() => void save()}
          onDiscard={() => { setViewer(savedViewer); setDraft(saved); setName(device.name); setPolicy(savedPolicy); }} />
      </div>
    </AppShell>
  );
}
