import { Button } from "@cloudflare/kumo/components/button";
import { Empty } from "@cloudflare/kumo/components/empty";
import { Select } from "@cloudflare/kumo/components/select";
import { Text } from "@cloudflare/kumo/components/text";
import { Table } from "@cloudflare/kumo/components/table";
import { ArrowUpRightIcon, DesktopIcon, PlusIcon } from "@phosphor-icons/react";
import type { Device } from "../lib/types";
import { AppLink, navigate, useLocation } from "../lib/router";
import { actions, openDialog, useStore } from "../lib/store";
import { isAdmin } from "../lib/access";
import { deviceIcon } from "../lib/icons";
import { Card, CopyButton, DashboardRefreshButton, LocalTimestamp, PinToggle, SearchInput, StatusBadge, statusLabel } from "../components/common";
import { DeviceMenu } from "../components/dialogs";
import { AppShell } from "../components/shell";
import { ConnectButton } from "../components/connect-button";

const statusFilter: Record<string, string> = { all: "All statuses", ...statusLabel };

function setQuery(key: string, value: string) {
  const url = new URL(window.location.href);
  if (!value || (key === "status" && value === "all")) url.searchParams.delete(key);
  else url.searchParams.set(key, value);
  navigate(url.pathname + url.search, { replace: true });
}

export function DevicesPage() {
  const owner = useStore(s => isAdmin(s.me));
  const devices = useStore((s) => s.devices);
  const mayAdd = useStore(s => s.mayAddDevices);
  const { query } = useLocation();
  const status = query.get("status") ?? "all";
  const group = query.get("group") ?? "";
  const groups = [...new Set(devices.map(d => d.organization?.group).filter((g): g is string => !!g))].sort();
  const q = query.get("q") ?? "";

  const filtered = devices.filter(
    (d) => (!group || d.organization?.group === group) && (status === "all" || d.status === status) && (!q || [d.name, d.os, d.address, d.organization?.group ?? "", d.organization?.notes ?? ""].some((v) => v.toLowerCase().includes(q.toLowerCase()))),
  );
  const available = filtered.filter((d) => d.status === "online").length;
  const connected = filtered.filter((d) => d.status === "connected").length;
  const showAddress = filtered.some((d) => d.address);
  const showActivity = filtered.some((d) => d.status === "connected" || Number.isFinite(Date.parse(d.lastUsed)));

  return (
    <AppShell crumbs={[{ label: "Computers" }]}>
      <div className="flex flex-wrap items-start justify-between gap-x-4 gap-y-3">
        <Text as="h1" variant="heading" size="lg" DANGEROUS_className="text-2xl leading-8">Computers</Text>
        <div className="flex flex-wrap items-center gap-2">
          <DashboardRefreshButton />
          {mayAdd && devices.length > 0 && (
            <Button id="add-computer" variant="primary" icon={<PlusIcon />} onClick={() => openDialog("add-device")}>
              Add device
            </Button>
          )}
        </div>
      </div>
      {devices.length > 0 && <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-3 text-base text-kumo-subtle">
          <span>
            {filtered.length} {filtered.length === 1 ? "computer" : "computers"}
          </span>
          <span aria-hidden className="h-3 w-px bg-kumo-line" />
          <span className="flex items-center gap-1.5">
            <span aria-hidden className="size-1.5 rounded-full bg-kumo-success" />
            {available} available
          </span>
          <span className="flex items-center gap-1.5">
            <span aria-hidden className="size-1.5 rounded-full bg-kumo-warning" />
            {connected} connected
          </span>
        </div>
        <div className="flex w-full items-center gap-2 sm:w-auto">
          <SearchInput label="Search computers" value={q} onChange={(v) => setQuery("q", v)} className="min-w-0 flex-1 sm:w-60 sm:flex-none" />
          <Select aria-label="Filter by status" className="w-36 shrink-0 sm:w-40" value={status} onValueChange={(v) => setQuery("status", v as string)} items={statusFilter} />
        </div>
      </div>}

      {devices.length > 0 && (groups.length > 0 || group) && <Select aria-label="Filter by group" className="w-full sm:w-60" value={group}
        items={[{ value: "", label: "All groups" }, ...groups.map(value => ({ value, label: value }))]}
        onValueChange={v => setQuery("group", v as string)} />}
      <Card>
        {filtered.length === 0 ? (
          <Empty
            size="sm"
            icon={<DesktopIcon size={32} className="text-kumo-inactive" />}
            title={devices.length === 0 ? "No computers yet" : "No computers match"}
            description={devices.length === 0 && !mayAdd ? owner ? "Only the Owner can add computers." : "Ask an administrator to share a computer with you." : undefined}
            contents={
              mayAdd && devices.length === 0 ? (
                <div className="grid justify-items-center gap-4 text-center text-base">
                  <p className="text-kumo-subtle">
                    Install Remote Host on the computer you want to reach.<br />Then add it here to connect from this dashboard.
                  </p>
                  <Button id="add-computer" variant="primary" icon={<PlusIcon />} onClick={() => openDialog("add-device")}>
                    Add your first computer
                  </Button>
                </div>
              ) : devices.length > 0 ? (
                <Button onClick={() => navigate("/devices", { replace: true })}>Clear filters</Button>
              ) : undefined
            }
            className="py-12"
          />
        ) : (
          <div className="overflow-x-auto whitespace-nowrap">
            <Table>
              <Table.Header>
                <Table.Row>
                  <Table.Head>Name</Table.Head>
                  {/* Phones keep name, status and actions in view. Status moves under the name. */}
                  <Table.Head className="hidden sm:table-cell">Status</Table.Head>
                  {showAddress && <Table.Head className="hidden lg:table-cell">Address</Table.Head>}
                  {showActivity && <Table.Head className="hidden xl:table-cell">Activity</Table.Head>}
                  <Table.Head>
                    <span className="sr-only">Actions</span>
                  </Table.Head>
                </Table.Row>
              </Table.Header>
              <Table.Body data-motion-list="">
                {filtered.map((d) => (
                  <DeviceRow key={d.id} device={d} showAddress={showAddress} showActivity={showActivity} />
                ))}
              </Table.Body>
            </Table>
          </div>
        )}
      </Card>
    </AppShell>
  );
}

function DeviceRow({ device: d, showAddress, showActivity }: { device: Device; showAddress: boolean; showActivity: boolean }) {
  const Icon = deviceIcon(d.type);
  return (
    <Table.Row>
      <Table.Cell className="w-full min-w-0 max-w-0 sm:w-auto sm:max-w-none">
        <div className="flex min-w-0 items-center gap-1.5 sm:gap-3">
          <Icon size={16} className="shrink-0 text-kumo-subtle" aria-hidden />
          <div className="grid min-w-0">
            <div className="flex min-w-0 items-center gap-1">
              <AppLink href={`/devices/${d.id}`} className="min-w-0 whitespace-normal text-base font-medium text-kumo-default [overflow-wrap:anywhere] hover:underline focus-visible:underline focus-visible:outline-none sm:truncate">
                {d.name}
              </AppLink>
              <span className="hidden shrink-0 sm:inline-flex"><PinToggle pinned={d.pinned} name={d.name} onToggle={() => actions.togglePin(d.id)} /></span>
            </div>
            {d.organization?.group && <span className="truncate text-base text-kumo-subtle">{d.organization.group}</span>}
            {d.expiresAt && <span className="truncate text-base text-kumo-subtle" data-testid="device-expires">Paired until <LocalTimestamp timestamp={d.expiresAt} /></span>}
            {d.os && <span className="hidden text-base text-kumo-subtle sm:inline">{d.os}</span>}
            <span className="pt-1 sm:hidden">
              <StatusBadge status={d.status} />
            </span>
          </div>
        </div>
      </Table.Cell>
      <Table.Cell className="hidden sm:table-cell">
        <StatusBadge status={d.status} />
      </Table.Cell>
      {showAddress && (
        <Table.Cell className="hidden lg:table-cell">
          {d.address && (
            <div className="flex items-center gap-1">
              <span className="text-base text-kumo-default tabular-nums">{d.address}</span>
              <CopyButton text={d.address} />
            </div>
          )}
        </Table.Cell>
      )}
      {showActivity && (
        <Table.Cell className="hidden xl:table-cell">
          {d.status === "connected" ? (
            <Button variant="ghost" size="sm" className="-ml-2 text-base font-normal !text-kumo-muted" onClick={() => navigate(`/sessions?highlight=${d.id}`)}>
              In use
              <ArrowUpRightIcon size={14} aria-hidden />
            </Button>
          ) : Number.isFinite(Date.parse(d.lastUsed)) ? (
            <span className="text-base text-kumo-subtle">Last seen <LocalTimestamp timestamp={d.lastUsed} /></span>
          ) : null}
        </Table.Cell>
      )}
      <Table.Cell>
        <div className="flex flex-wrap items-center justify-end gap-1 sm:flex-nowrap sm:gap-2">
          <ConnectButton device={d} allowTakeover />
          <DeviceMenu device={d} />
        </div>
      </Table.Cell>
    </Table.Row>
  );
}
