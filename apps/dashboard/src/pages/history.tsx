import { useState } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Button } from "@cloudflare/kumo/components/button";
import { Empty } from "@cloudflare/kumo/components/empty";
import { Select } from "@cloudflare/kumo/components/select";
import { Table } from "@cloudflare/kumo/components/table";
import { Tabs } from "@cloudflare/kumo/components/tabs";
import { ClockCounterClockwiseIcon, DownloadSimpleIcon } from "@phosphor-icons/react";
import type { AuditEvent } from "../lib/types";
import { navigate } from "../lib/router";
import { useStore } from "../lib/store";
import { Card, PageHeader, SearchInput } from "../components/common";
import { AppShell } from "../components/shell";

function HistoryTabs({ value }: { value: "sessions" | "events" }) {
  return (
    <Tabs
      variant="underline"
      value={value}
      onValueChange={(v) => navigate(v === "events" ? "/history/events" : "/history")}
      tabs={[
        { value: "sessions", label: "Sessions" },
        { value: "events", label: "Events" },
      ]}
      listClassName="w-full border-b border-kumo-line"
    />
  );
}

const tagVariant: Record<AuditEvent["tag"], "secondary" | "info" | "warning"> = {
  Invite: "secondary",
  Session: "info",
  Device: "secondary",
  Pairing: "warning",
  "Sign-in": "warning",
  Settings: "secondary",
  User: "secondary",
};

function NoRows({ empty }: { empty: boolean }) {
  return empty ? (
    <Empty size="sm" icon={<ClockCounterClockwiseIcon size={32} className="text-kumo-inactive" />} title="Nothing here yet" description="Entries appear as people use Remote." className="py-12" />
  ) : (
    <Empty size="sm" icon={<ClockCounterClockwiseIcon size={32} className="text-kumo-inactive" />} title="Nothing matches" description="Try another search or filter." className="py-12" />
  );
}

export function HistoryPage({ tab }: { tab: "sessions" | "events" }) {
  return (
    <AppShell crumbs={[{ label: "History" }]}>
      <PageHeader title="History" />
      <HistoryTabs value={tab} />
      {tab === "sessions" ? <SessionHistory /> : <Events />}
    </AppShell>
  );
}

function SessionHistory() {
  const history = useStore((s) => s.history);
  const [search, setSearch] = useState("");
  const rows = history.filter((h) => !search || [h.device, h.user, h.client].some((v) => v.toLowerCase().includes(search.toLowerCase())));
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <span className="text-base text-kumo-subtle">{rows.length} {rows.length === 1 ? "session" : "sessions"}</span>
        <div className="flex w-full items-center gap-2 sm:w-auto">
          <SearchInput label="Search history" value={search} onChange={setSearch} className="min-w-0 flex-1 sm:w-60 sm:flex-none" />
        </div>
      </div>
      <Card>
        {rows.length === 0 ? (
          <NoRows empty={history.length === 0} />
        ) : (
          <div className="overflow-x-auto whitespace-nowrap">
            <Table>
              <Table.Header>
                <Table.Row>
                  <Table.Head>Device</Table.Head>
                  <Table.Head>User</Table.Head>
                  <Table.Head>Started</Table.Head>
                  <Table.Head>Ended</Table.Head>
                  <Table.Head>Duration</Table.Head>
                  <Table.Head>Client</Table.Head>
                  <Table.Head>Result</Table.Head>
                </Table.Row>
              </Table.Header>
              <Table.Body data-motion-list="">
                {rows.map((h) => (
                  <Table.Row key={h.id}>
                    <Table.Cell>{h.device}</Table.Cell>
                    <Table.Cell>{h.user}</Table.Cell>
                    <Table.Cell>
                      <span className="text-kumo-subtle">{new Date(h.started).toLocaleString()}</span>
                    </Table.Cell>
                    <Table.Cell>{new Date(h.ended).toLocaleString()}</Table.Cell>
                    <Table.Cell>{h.duration}</Table.Cell>
                    <Table.Cell>
                      <span className="text-kumo-subtle">{h.client}</span>
                    </Table.Cell>
                    <Table.Cell>
                      <Badge appearance="dot" variant="neutral">
                        {h.result}
                      </Badge>
                    </Table.Cell>
                  </Table.Row>
                ))}
              </Table.Body>
            </Table>
          </div>
        )}
      </Card>
    </>
  );
}

function exportCsv(rows: AuditEvent[]) {
  const esc = (v: string) => `"${v.replace(/^(?=\s*[=+@-])/, "'").replace(/"/g, '""')}"`;
  const csv = [["Time", "User", "Event", "Details", "Target", "Source IP"], ...rows.map((e) => [e.time, e.user, e.tag, e.text, e.target, e.ip])]
    .map((r) => r.map(esc).join(","))
    .join("\n");
  const url = URL.createObjectURL(new Blob([csv], { type: "text/csv" }));
  const a = document.createElement("a");
  a.href = url;
  a.download = "remote-events.csv";
  a.click();
  URL.revokeObjectURL(url);
}

function Events() {
  const events = useStore((s) => s.events);
  const [search, setSearch] = useState("");
  const [kind, setKind] = useState("all");
  const rows = events.filter(
    (e) => (kind === "all" || e.tag === kind) && (!search || [e.user, e.tag, e.text, e.target, e.ip].some((v) => v.toLowerCase().includes(search.toLowerCase()))),
  );
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <span className="text-base text-kumo-subtle">{rows.length} {rows.length === 1 ? "event" : "events"}</span>
        <div className="flex w-full items-center gap-2 sm:w-auto">
          <SearchInput label="Search events" value={search} onChange={setSearch} className="min-w-0 flex-1 sm:w-60 sm:flex-none" />
          <Select
            aria-label="Event type"
            className="w-36 shrink-0 sm:w-40"
            value={kind}
            onValueChange={(v) => setKind(v as string)}
            items={{ all: "All events", Session: "Sessions", "Sign-in": "Sign-ins", Device: "Devices", Pairing: "Pairing", Invite: "Invites", Settings: "Settings", User: "Users" }}
          />
          <Button icon={<DownloadSimpleIcon />} onClick={() => exportCsv(rows)}>
            Export CSV
          </Button>
        </div>
      </div>
      <Card>
        {rows.length === 0 ? (
          <NoRows empty={events.length === 0} />
        ) : (
          <div className="overflow-x-auto whitespace-nowrap">
            <Table>
              <Table.Header>
                <Table.Row>
                  <Table.Head>Time</Table.Head>
                  <Table.Head>User</Table.Head>
                  <Table.Head>Event</Table.Head>
                  <Table.Head>Target</Table.Head>
                  <Table.Head>Source</Table.Head>
                </Table.Row>
              </Table.Header>
              <Table.Body data-motion-list="">
                {rows.map((e) => (
                  <Table.Row key={e.id}>
                    <Table.Cell>
                      <span className="whitespace-nowrap text-kumo-subtle">{new Date(e.time).toLocaleString()}</span>
                    </Table.Cell>
                    <Table.Cell>{e.user}</Table.Cell>
                    <Table.Cell>
                      <span className="flex items-center gap-2">
                        <Badge variant={tagVariant[e.tag]}>{e.tag}</Badge>
                        {e.text}
                      </span>
                    </Table.Cell>
                    <Table.Cell>{e.target}</Table.Cell>
                    <Table.Cell>
                      <span className="text-kumo-subtle tabular-nums">{e.ip}</span>
                    </Table.Cell>
                  </Table.Row>
                ))}
              </Table.Body>
            </Table>
          </div>
        )}
      </Card>
    </>
  );
}
