import { useEffect, useState } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Button } from "@cloudflare/kumo/components/button";
import { Empty } from "@cloudflare/kumo/components/empty";
import { Input } from "@cloudflare/kumo/components/input";
import { Meter } from "@cloudflare/kumo/components/meter";
import { Tabs } from "@cloudflare/kumo/components/tabs";
import { Text } from "@cloudflare/kumo/components/text";
import { Tooltip } from "@cloudflare/kumo/components/tooltip";
import { PencilSimpleIcon, SunHorizonIcon } from "@phosphor-icons/react";
import type { Device, DeviceSettings } from "../lib/types";
import { defaultDeviceSettings, normalizeSettings } from "../lib/types";
import { deviceFields } from "../lib/settings";
import { navigate } from "../lib/router";
import { actions, openDialog, useStore } from "../lib/store";
import { deviceIcon } from "../lib/icons";
import { Card, Meta, PinToggle, Row, SearchInput, SettingRow, SettingsSearchScope, SettingsSection, StatusBadge } from "../components/common";
import { DeviceMenu } from "../components/dialogs";
import { ScopeSettings } from "../components/scope-settings";
import { AppShell } from "../components/shell";
import { ConnectButton } from "./devices";

function DeviceHeader({ device, tab }: { device: Device; tab: "overview" | "settings" }) {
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
            {device.access === "full" && <Tooltip
              content="Edit name and icon"
              render={<Button variant="ghost" size="sm" shape="square" aria-label={`Edit ${device.name}`} icon={<PencilSimpleIcon />} onClick={() => openDialog("edit-device", { deviceId: device.id })} />}
            />}
            <StatusBadge status={device.status} />
          </div>
          <Meta>
            {device.os}
            {device.address}
            {device.host}
          </Meta>
        </div>
        <div className="flex items-center gap-2">
          <PinToggle size="base" pinned={device.pinned} name={device.name} onToggle={() => actions.togglePin(device.id)} />
          <DeviceMenu device={device} trigger="secondary" />
          {tab === "overview" && <ConnectButton device={device} />}
        </div>
      </div>
      <Tabs
        variant="underline"
        value={tab}
        onValueChange={(v) => navigate(v === "overview" ? `/devices/${device.id}` : `/devices/${device.id}/settings`)}
        tabs={[
          { value: "overview", label: "Overview" },
          { value: "settings", label: "Settings" },
        ]}
        listClassName="w-full border-b border-kumo-line"
      />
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

function HealthMeter({ label, value, display }: { label: string; value: number; display: string }) {
  return (
    <Meter
      label={label}
      value={value}
      customValue={display}
      indicatorClassName={value >= 85 ? "from-kumo-warning via-kumo-warning to-kumo-warning" : undefined}
    />
  );
}

export function DeviceOverviewPage({ id }: { id: string }) {
  const device = useStore((s) => s.devices.find((d) => d.id === id));
  if (!device) return <NotFound />;
  const h = device.health;
  const online = device.status !== "offline" && h;
  return (
    <AppShell crumbs={[{ label: "Devices", href: "/devices" }, { label: device.name }]}>
      <DeviceHeader device={device} tab="overview" />
      <div className="grid gap-6 lg:grid-cols-[1fr_300px]">
        <div className="grid content-start gap-6">
          <section className="grid grid-cols-[minmax(0,1fr)] gap-2.5">
            <Text as="h2" variant="heading">
              Health
            </Text>
            <Card>
              {online ? (
                <div className="grid gap-x-6 gap-y-4 px-5 py-4 sm:grid-cols-2">
                  <HealthMeter label="CPU" value={h.cpu} display={`${h.cpu}%`} />
                  <HealthMeter label="Memory" value={(h.memory[0] / h.memory[1]) * 100} display={`${h.memory[0]} of ${h.memory[1]} GB`} />
                  <HealthMeter label="Disk" value={(h.disk[0] / h.disk[1]) * 100} display={`${h.disk[0]} of ${h.disk[1]} ${h.disk[2]}`} />
                  {h.gpu ? (
                    <HealthMeter label="GPU" value={h.gpu.load} display={`${h.gpu.load}%, ${h.gpu.note}`} />
                  ) : (
                    <HealthMeter label="Temperature" value={parseInt(device.details.find((x) => x[0] === "Temperature")?.[1] ?? "0")} display={device.details.find((x) => x[0] === "Temperature")?.[1] ?? ""} />
                  )}
                </div>
              ) : (
                <Empty
                  size="sm"
                  icon={<SunHorizonIcon size={24} className="text-kumo-subtle" />}
                  title={`Health shows up when ${device.name} is online.`}
                  contents={
                    <Button icon={<SunHorizonIcon />} onClick={() => openDialog("wake", { deviceId: device.id })}>
                      Wake
                    </Button>
                  }
                  className="py-8"
                />
              )}
            </Card>
          </section>
          <section className="grid grid-cols-[minmax(0,1fr)] gap-2.5">
            <Text as="h2" variant="heading">
              Recent activity
            </Text>
            <Card>
              {device.activity.map(([text, when]) => (
                <Row key={text + when} className="justify-between">
                  <span className="text-base text-kumo-default">{text}</span>
                  <span className="shrink-0 text-base text-kumo-subtle">{when}</span>
                </Row>
              ))}
            </Card>
          </section>
        </div>
        <section className="grid content-start gap-2.5">
          <Text as="h2" variant="heading">
            Details
          </Text>
          <Card>
            {device.details.map(([k, v, tone]) => (
              <Row key={k} className="justify-between">
                <span className="text-base text-kumo-subtle">{k}</span>
                {tone === "warning" ? <Badge variant="warning">{v}</Badge> : <span className="text-right text-base text-kumo-default">{v}</span>}
              </Row>
            ))}
          </Card>
        </section>
      </div>
    </AppShell>
  );
}

const generalLabels = ["Device name"];
const dangerLabels = ["Remove from this server"];

export function DeviceSettingsPage({ id }: { id: string }) {
  const owner = useStore(s => s.me?.role === "Admin");
  const device = useStore((s) => s.devices.find((d) => d.id === id));
  const [draft, setDraft] = useState<DeviceSettings | undefined>(device && normalizeSettings(defaultDeviceSettings, device.settings));
  const [name, setName] = useState(device?.name ?? "");
  const [query, setQuery] = useState("");
  useEffect(() => {
    setDraft(device && normalizeSettings(defaultDeviceSettings, device.settings));
    setName(device?.name ?? "");
  }, [device?.id, device?.name, device?.settings]);
  if (!device || !draft) return <NotFound />;

  if (device.access !== "full") return (
    <AppShell crumbs={[{ label: "Devices", href: "/devices" }, { label: device.name }]}>
      <DeviceHeader device={device} tab="settings" />
      <ScopeSettings fields={[]} values={{}} query="" onChange={() => {}} />
    </AppShell>
  );
  const saved = normalizeSettings(defaultDeviceSettings, device.settings);
  const dirty = name !== device.name || (Object.keys(draft) as (keyof DeviceSettings)[]).some((k) => draft[k] !== saved[k]);

  return (
    <AppShell crumbs={[{ label: "Devices", href: "/devices" }, { label: device.name }]}>
      <DeviceHeader device={device} tab="settings" />
      <SearchInput label="Search device settings" value={query} onChange={setQuery} className="w-full max-w-80" />
      <SettingsSearchScope query={query}>
        <SettingsSection title="General" labels={generalLabels}>
          <SettingRow label="Device name">
            <Input aria-label="Device name" className="w-56" value={name} onChange={(e) => setName(e.currentTarget.value)} />
          </SettingRow>
        </SettingsSection>
      </SettingsSearchScope>
      <ScopeSettings fields={deviceFields} values={draft} query={query} onChange={(k, v) => setDraft({ ...draft, [k]: v })} />
      {owner && <SettingsSearchScope query={query}>
        <SettingsSection title="Danger zone" labels={dangerLabels}>
          <SettingRow label="Remove from this server">
            <Button variant="secondary-destructive" onClick={() => openDialog("remove", { deviceId: device.id })}>
              Remove device
            </Button>
          </SettingRow>
        </SettingsSection>
      </SettingsSearchScope>}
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
        <Button variant="primary" disabled={!dirty} onClick={() => actions.saveDeviceSettings(device.id, draft, name)}>
          Save changes
        </Button>
      </div>
    </AppShell>
  );
}
