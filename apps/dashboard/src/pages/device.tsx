import { useEffect, useMemo, useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Empty } from "@cloudflare/kumo/components/empty";
import { Input } from "@cloudflare/kumo/components/input";
import { Meter } from "@cloudflare/kumo/components/meter";
import { Tabs } from "@cloudflare/kumo/components/tabs";
import { Text } from "@cloudflare/kumo/components/text";
import { PencilSimpleIcon } from "@phosphor-icons/react";
import type { Device, DeviceSettings } from "../lib/types";
import { defaultDeviceSettings, normalizeSettings } from "../lib/types";
import { deviceFields } from "../lib/settings";
import { navigate } from "../lib/router";
import { actions, openDialog, useStore } from "../lib/store";
import { deviceIcon } from "../lib/icons";
import { Card, cx, DashboardRefreshButton, LocalTimestamp, Meta, PinToggle, Row, SearchInput, SettingRow, SettingsSearchScope, SettingsSection, StatusBadge } from "../components/common";
import { DeviceMenu } from "../components/dialogs";
import { ScopeSettings } from "../components/scope-settings";
import { AppShell } from "../components/shell";
import { ConnectButton } from "../components/connect-button";
import { DevicePolicySettings } from "../components/device-policy";

function DeviceHeader({ device, tab }: { device: Device; tab: "overview" | "settings" }) {
  // Only the owner may rename a device or change its icon (the server refuses anyone else).
  const owner = useStore(s => s.me?.role === "Admin");
  const Icon = deviceIcon(device.type);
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
          {tab === "overview" && <ConnectButton device={device} />}
        </div>
      </div>
      {owner && <Tabs
        variant="underline"
        value={tab}
        onValueChange={(v) => navigate(v === "overview" ? `/devices/${device.id}` : `/devices/${device.id}/settings`)}
        tabs={[
          { value: "overview", label: "Overview" },
          { value: "settings", label: "Settings" },
        ]}
        listClassName="w-full border-b border-kumo-line"
      />}
    </>
  );
}

function NotFound() {
  return (
    <AppShell crumbs={[{ label: "Devices", href: "/devices" }, { label: "Not found" }]}>
      <Empty title="This device isn't on the server" description="It may have been removed." contents={<Button onClick={() => navigate("/devices")}>Back to devices</Button>} />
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

export function DeviceOverviewPage({ id }: { id: string }) {
  const device = useStore((s) => s.devices.find((d) => d.id === id));
  if (!device) return <NotFound />;
  const offline = device.status === "offline";
  const health = offline ? undefined : device.health;
  const cpu = percentage(health?.cpu);
  const memory = percentage(health?.memory);
  const uptime = formatUptime(health?.uptime);
  const uptimes = ([["System uptime", uptime], ["Engine uptime", formatUptime(health?.engineUptime)],
    ["Remote uptime", formatUptime(health?.appUptime)]] as const).filter(([, value]) => value);
  const hasMeters = cpu !== undefined || memory !== undefined;
  const hasLastSeen = Number.isFinite(Date.parse(device.lastUsed));
  const displays = device.displays ?? [];
  const hasDetails = !!device.organization?.group || !!device.organization?.notes || device.details.length > 0 || hasLastSeen || displays.length > 0;
  return (
    <AppShell crumbs={[{ label: "Devices", href: "/devices" }, { label: device.name }]}>
      <DeviceHeader device={device} tab="overview" />
      <div className={hasDetails ? "grid gap-6 lg:grid-cols-[minmax(0,1fr)_300px]" : "grid"}>
        <section className="grid min-w-0 content-start gap-2.5">
          <Text as="h2" variant="heading">
            Health
          </Text>
          <Card>
            {!hasMeters && !uptime ? (
              <Empty
                size="sm"
                title="Health data unavailable"
                description={offline ? "This device is offline." : "This device hasn’t reported health data."}
                className="py-8"
              />
            ) : (
              <>
                {hasMeters && (
                  <div className="grid gap-x-6 gap-y-4 px-5 py-4 sm:grid-cols-2">
                    {cpu !== undefined && <HealthMeter label="CPU" value={cpu} />}
                    {memory !== undefined && <HealthMeter label="Memory" value={memory} />}
                  </div>
                )}
                {uptimes.length > 0 && (
                  <div className={cx("grid gap-2 px-5 py-3", hasMeters && "border-t border-kumo-hairline")}>
                    {uptimes.map(([label, value]) => (
                      <dl key={label} className="flex items-center justify-between gap-4 text-base">
                        <dt className="text-kumo-subtle">{label}</dt>
                        <dd>{value}</dd>
                      </dl>
                    ))}
                  </div>
                )}
              </>
            )}
          </Card>
        </section>
        {hasDetails && (
          <section className="grid min-w-0 content-start gap-2.5">
            <Text as="h2" variant="heading">Details</Text>
            <Card>
              {device.organization?.group && <Row className="justify-between text-base"><span className="text-kumo-subtle">Group</span><span className="break-all">{device.organization.group}</span></Row>}
              {device.organization?.notes && <Row className="flex-col items-start text-base"><span className="text-kumo-subtle">Private notes</span><span className="break-all">{device.organization.notes}</span></Row>}
              {device.details.map(([key, value]) => <Row key={key} className="flex-wrap justify-between text-base"><span className="text-kumo-subtle">{key}</span><span className="min-w-0 break-words">{value}</span></Row>)}
              {health && <Row className="justify-between text-base"><span className="text-kumo-subtle">Engine</span>{health.enabled ? "Enabled" : "Stopped"}</Row>}
              {hasLastSeen && (
                <Row className="justify-between text-base">
                  <span className="text-kumo-subtle">Last seen</span>
                  <LocalTimestamp timestamp={device.lastUsed} />
                </Row>
              )}
              {displays.length > 0 && (
                <Row className="items-start justify-between text-base">
                  <span className="text-kumo-subtle">Displays</span>
                  <ul className="min-w-0 space-y-2 text-right">
                    {displays.map(display => (
                      <li key={display.id} className="break-words">
                        {display.label}
                        {display.resolution && <div className="text-kumo-subtle">{display.resolution}</div>}
                      </li>
                    ))}
                  </ul>
                </Row>
              )}
            </Card>
          </section>
        )}
      </div>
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

const generalLabels = ["Device name"];
const dangerLabels = ["Remove from this server"];

export function DeviceSettingsPage({ id }: { id: string }) {
  const owner = useStore(s => s.me?.role === "Admin");
  const device = useStore((s) => s.devices.find((d) => d.id === id));
  // New devices start from the owner's "Defaults for new devices", so Reset returns to those, as the server does.
  const server = useStore((s) => s.server);
  const resetTo = useMemo(() => normalizeSettings(defaultDeviceSettings, server), [server]);
  const [draft, setDraft] = useState<DeviceSettings | undefined>(device && normalizeSettings(defaultDeviceSettings, device.settings));
  const [name, setName] = useState(device?.name ?? "");
  const [query, setQuery] = useState("");
  useEffect(() => {
    setDraft(device && normalizeSettings(defaultDeviceSettings, device.settings));
    setName(device?.name ?? "");
  }, [device?.id, device?.name, device?.settings]);
  if (!device || !draft) return <NotFound />;

  if (!owner) return (
    <AppShell crumbs={[{ label: "Devices", href: "/devices" }, { label: device.name }]}>
      <DeviceHeader device={device} tab="settings" />
      <Empty title="Device settings are managed by the owner" contents={<Button onClick={() => navigate(`/devices/${id}`)}>Back to device</Button>} />
    </AppShell>
  );
  const saved = normalizeSettings(defaultDeviceSettings, device.settings);
  const trimmedName = name.trim();
  const dirty = name !== device.name || (Object.keys(draft) as (keyof DeviceSettings)[]).some((k) => draft[k] !== saved[k]);

  return (
    <AppShell crumbs={[{ label: "Devices", href: "/devices" }, { label: device.name }]}>
      <DeviceHeader device={device} tab="settings" />
      <SearchInput label="Search device settings" value={query} onChange={setQuery} className="w-full max-w-80" />
      <SettingsSearchScope query={query}>
        <SettingsSection title="General" labels={generalLabels}>
          <SettingRow label="Device name">
            <Input aria-label="Device name" className="w-56" maxLength={60} value={name} onChange={(e) => setName(e.currentTarget.value)} />
          </SettingRow>
        </SettingsSection>
      </SettingsSearchScope>
      <ScopeSettings fields={deviceFields} gpus={device.health?.codecs?.gpus} values={draft} query={query} onChange={(k, v) => setDraft({ ...draft, [k]: v })} defaults={resetTo} onResetMany={entries => setDraft({ ...draft, ...entries })} />
      <SettingsSearchScope query={query}>
        <DevicePolicySettings key={device.id} device={device} />
      </SettingsSearchScope>
      <SettingsSearchScope query={query}>
        <SettingsSection title="Danger zone" labels={dangerLabels}>
          <SettingRow label="Remove from this server">
            <Button variant="secondary-destructive" onClick={() => openDialog("remove", { deviceId: device.id })}>
              Remove device
            </Button>
          </SettingRow>
        </SettingsSection>
      </SettingsSearchScope>
      <div className="flex justify-end gap-2">
        <Button
          disabled={!dirty}
          onClick={() => {
            setDraft(saved);
            setName(device.name);
          }}
        >
          Cancel
        </Button>
        <Button variant="primary" disabled={!dirty || !trimmedName} title={trimmedName ? undefined : "Enter a device name."} onClick={() => actions.saveDeviceSettings(device.id, draft, trimmedName)}>
          Save changes
        </Button>
      </div>
    </AppShell>
  );
}
