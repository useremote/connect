import { useEffect, useState } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Button } from "@cloudflare/kumo/components/button";
import { Empty } from "@cloudflare/kumo/components/empty";
import { Input } from "@cloudflare/kumo/components/input";
import { Meter } from "@cloudflare/kumo/components/meter";
import { Select } from "@cloudflare/kumo/components/select";
import { Switch } from "@cloudflare/kumo/components/switch";
import { Tabs } from "@cloudflare/kumo/components/tabs";
import { Text } from "@cloudflare/kumo/components/text";
import { Tooltip } from "@cloudflare/kumo/components/tooltip";
import { PencilSimpleIcon, SunHorizonIcon } from "@phosphor-icons/react";
import type { Device } from "../lib/types";
import { navigate } from "../lib/router";
import { actions, openDialog, useStore } from "../lib/store";
import { deviceIcon } from "../lib/icons";
import { Card, CopyButton, Meta, NoMatches, PinToggle, Row, SearchInput, SettingRow, SettingsSearchScope, SettingsSection, StatusBadge } from "../components/common";
import { DeviceMenu } from "../components/dialogs";
import { AppShell } from "../components/shell";
import { ConnectButton } from "./devices";

function DeviceHeader({ device, tab }: { device: Device; tab: "overview" | "settings" }) {
  const Icon = deviceIcon(device.type);
  return (
    <>
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div className="grid min-w-0 gap-1.5">
          <div className="flex min-w-0 items-center gap-2">
            <Icon size={20} className="shrink-0 text-kumo-default" aria-hidden />
            <Text as="h1" variant="heading" size="lg" truncate DANGEROUS_className="text-2xl leading-8">
              {device.name}
            </Text>
            <Tooltip
              content="Edit name and icon"
              render={<Button variant="ghost" size="sm" shape="square" aria-label={`Edit ${device.name}`} icon={<PencilSimpleIcon />} onClick={() => openDialog("edit-device", { deviceId: device.id })} />}
            />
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

const settingLabels = {
  general: ["Device name", "Address"],
  display: ["Resolution", "Frame rate", "Stream quality"],
  input: ["Play audio", "Share clipboard", "Capture system shortcuts", "Allow file transfer"],
  danger: ["Remove from this server"],
};

export function DeviceSettingsPage({ id }: { id: string }) {
  const device = useStore((s) => s.devices.find((d) => d.id === id));
  const [draft, setDraft] = useState(device?.settings);
  const [name, setName] = useState(device?.name ?? "");
  const [query, setQuery] = useState("");
  useEffect(() => {
    setDraft(device?.settings);
    setName(device?.name ?? "");
  }, [device?.id, device?.name]);
  if (!device || !draft) return <NotFound />;

  const set = <K extends keyof Device["settings"]>(k: K, v: Device["settings"][K]) => setDraft({ ...draft, [k]: v });
  const dirty = name !== device.name || (Object.keys(draft) as (keyof Device["settings"])[]).some((k) => draft[k] !== device.settings[k]);
  const q = query.trim().toLowerCase();
  const all = ["General", "Display", "Input and audio", "Danger zone", ...Object.values(settingLabels).flat()];
  const anyMatch = !q || all.some((l) => l.toLowerCase().includes(q));
  const sel = (label: string, k: "resolution" | "frameRate" | "quality", options: string[]) => (
    <SettingRow label={label}>
      <Select aria-label={label} className="w-44" value={draft[k]} onValueChange={(v) => set(k, v as string)} items={Object.fromEntries(options.map((o) => [o, o]))} />
    </SettingRow>
  );
  const sw = (label: string, k: "audio" | "clipboard" | "shortcuts" | "files") => (
    <SettingRow label={label}>
      <Switch aria-label={label} checked={draft[k]} onCheckedChange={(v) => set(k, v)} />
    </SettingRow>
  );

  return (
    <AppShell crumbs={[{ label: "Devices", href: "/devices" }, { label: device.name }]}>
      <DeviceHeader device={device} tab="settings" />
      <SearchInput label="Search device settings" value={query} onChange={setQuery} className="w-full max-w-80" />
      <SettingsSearchScope query={query}>
        {anyMatch ? (
          <div className="grid items-start gap-6 lg:grid-cols-2">
            <div className="grid gap-6">
              <SettingsSection title="General" labels={settingLabels.general}>
                <SettingRow label="Device name">
                  <Input aria-label="Device name" className="w-44" value={name} onChange={(e) => setName(e.currentTarget.value)} />
                </SettingRow>
                <SettingRow label="Address">
                  <span className="text-base text-kumo-subtle tabular-nums">{device.address}</span>
                  <CopyButton text={device.address} />
                </SettingRow>
              </SettingsSection>
              <SettingsSection title="Display" labels={settingLabels.display}>
                {sel("Resolution", "resolution", ["Match window", "1920 × 1080", "2560 × 1440", "3840 × 2160"])}
                {sel("Frame rate", "frameRate", ["30 fps", "60 fps", "120 fps", "144 fps"])}
                {sel("Stream quality", "quality", ["Low latency", "Balanced", "Best quality"])}
              </SettingsSection>
            </div>
            <div className="grid gap-6">
              <SettingsSection title="Input and audio" labels={settingLabels.input}>
                {sw("Play audio", "audio")}
                {sw("Share clipboard", "clipboard")}
                {sw("Capture system shortcuts", "shortcuts")}
                {sw("Allow file transfer", "files")}
              </SettingsSection>
              <SettingsSection title="Danger zone" labels={settingLabels.danger}>
                <SettingRow label="Remove from this server">
                  <Button variant="secondary-destructive" onClick={() => openDialog("remove", { deviceId: device.id })}>
                    Remove device
                  </Button>
                </SettingRow>
              </SettingsSection>
            </div>
          </div>
        ) : (
          <NoMatches query={query} />
        )}
      </SettingsSearchScope>
      <div className="flex justify-end gap-2">
        <Button
          disabled={!dirty}
          onClick={() => {
            setDraft(device.settings);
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
