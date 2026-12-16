import { BrowserSessions } from "../components/browser-sessions";
import { OpenTerminals } from "../components/open-terminals";
import { useEffect, useRef, useState } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Banner } from "@cloudflare/kumo/components/banner";
import { Button } from "@cloudflare/kumo/components/button";
import { Empty } from "@cloudflare/kumo/components/empty";
import { Table } from "@cloudflare/kumo/components/table";
import { CellSignalHighIcon, PowerIcon, XIcon } from "@phosphor-icons/react";
import { accessLabel } from "../lib/access";
import type { Role } from "../lib/types";
import { navigate, useLocation } from "../lib/router";
import { actions, openDialog, setState, useStore } from "../lib/store";
import { deviceIcon } from "../lib/icons";
import { Avatar, Card, PageHeader, SearchInput, cx } from "../components/common";
import { AppShell } from "../components/shell";

export function RoleBadge({ role }: { role: Role }) {
  const variant = role === "Admin" ? "info" : role === "Temporary User" ? "warning" : "secondary";
  return <Badge variant={variant}>{role}</Badge>;
}

export function SessionsPage() {
  const sessions = useStore((s) => s.sessions);
  const devices = useStore((s) => s.devices);
  const me = useStore((s) => s.me);
  const owner = me?.role === "Admin";
  const banner = useStore((s) => s.endedBanner);
  const { query } = useLocation();
  const [search, setSearch] = useState("");
  const [highlight, setHighlight] = useState(query.get("highlight"));
  const [approving, setApproving] = useState<string | null>(null);
  const rowRef = useRef<HTMLTableRowElement>(null);

  useEffect(() => {
    if (!highlight) return;
    rowRef.current?.scrollIntoView({ block: "center", behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "instant" : "smooth" });
    const clear = () => {
      setHighlight(null);
      navigate("/sessions", { replace: true });
    };
    const t = setTimeout(clear, 4000);
    window.addEventListener("pointerdown", clear, { once: true });
    return () => {
      clearTimeout(t);
      window.removeEventListener("pointerdown", clear);
    };
  }, [highlight]);

  useEffect(() => () => setState({ endedBanner: null }), []);

  const rows = sessions
    .map((s) => ({ s, d: devices.find((d) => d.id === s.deviceId) }))
    .filter(({ s, d }) => !search || [s.user, s.email ?? "", s.client, s.ip, d?.name ?? ""].some((v) => v.toLowerCase().includes(search.toLowerCase())));
  const pending = sessions.filter(s => s.pending).length;
  const active = sessions.length - pending;

  const approve = async (id: string) => {
    setApproving(id);
    try {
      await actions.approveSession(id);
    } finally {
      setApproving(null);
    }
  };

  return (
    <AppShell crumbs={[{ label: "Sessions" }]}>
      <PageHeader title="Sessions" />
      {banner && (
        <Banner
          variant="secondary"
          title="Session ended"
          description={banner}
          action={<Button variant="ghost" size="sm" shape="square" aria-label="Dismiss" icon={<XIcon />} onClick={() => setState({ endedBanner: null })} />}
        />
      )}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <span className="text-base text-kumo-subtle">
          {active} active {active === 1 ? "session" : "sessions"}{pending > 0 && `, ${pending} awaiting approval`}
        </span>
        <SearchInput label="Search sessions" value={search} onChange={setSearch} className="w-full sm:w-60" />
      </div>
      <Card>
        {rows.length === 0 ? (
          <Empty
            size="sm"
            icon={<CellSignalHighIcon size={32} className="text-kumo-inactive" />}
            title={sessions.length ? "No sessions match" : "Nobody is connected"}
            className="py-12"
          />
        ) : (
          <div className="overflow-x-auto whitespace-nowrap">
            <Table>
              <Table.Header>
                <Table.Row>
                  <Table.Head>Device</Table.Head>
                  <Table.Head className="hidden sm:table-cell">User</Table.Head>
                  <Table.Head className="hidden xl:table-cell">Client</Table.Head>
                  <Table.Head className="hidden lg:table-cell">Duration</Table.Head>
                  <Table.Head className="hidden xl:table-cell">Access</Table.Head>
                  <Table.Head>
                    <span className="sr-only">Actions</span>
                  </Table.Head>
                </Table.Row>
              </Table.Header>
              <Table.Body data-motion-list="">
                {rows.map(({ s, d }) => {
                  const Icon = deviceIcon(d?.type ?? "desktop");
                  const lit = highlight === s.deviceId;
                  return (
                    <Table.Row key={s.id} ref={lit ? rowRef : undefined} className={cx(lit && "bg-kumo-brand/12 shadow-[inset_2px_0_0_var(--color-kumo-brand)]")}>
                      <Table.Cell>
                        <div className="flex items-center gap-3">
                          <Icon size={16} className="text-kumo-subtle" aria-hidden />
                          <div className="grid">
                            <span className="text-base text-kumo-default">{d?.name}</span>
                            {d?.os && <span className="hidden text-base text-kumo-subtle sm:inline">{d.os}</span>}
                            <span className="text-base text-kumo-subtle sm:hidden">{s.user}</span>
                            {s.email && s.email !== s.user && <span className="wrap-anywhere text-sm text-kumo-subtle sm:hidden">{s.email}</span>}
                            {s.emailVerified === false && <span className="text-sm sm:hidden">Email not verified</span>}
                            <span className="text-base text-kumo-subtle xl:hidden">{accessLabel[s.access]}</span>
                            {s.pending && <div><Badge variant="warning">Awaiting approval</Badge></div>}
                          </div>
                        </div>
                      </Table.Cell>
                      <Table.Cell className="hidden sm:table-cell">
                        <div className="flex items-center gap-2.5">
                          <Avatar initials={s.initials} />
                          <div className="grid justify-items-start gap-0.5">
                            <span className="text-base text-kumo-default">{s.user}</span>
                            {s.email && s.email !== s.user && <span className="wrap-anywhere text-sm text-kumo-subtle">{s.email}</span>}
                            {s.emailVerified === false && <Badge variant="warning">Email not verified</Badge>}
                            <RoleBadge role={s.role} />
                          </div>
                        </div>
                      </Table.Cell>
                      <Table.Cell className="hidden xl:table-cell">
                        <div className="grid">
                          {s.client && <span className="text-base text-kumo-default">{s.client}</span>}
                          {s.ip && <span className="text-base text-kumo-subtle tabular-nums">{s.ip}</span>}
                        </div>
                      </Table.Cell>
                      <Table.Cell className="hidden lg:table-cell">
                        <div className="grid">
                          <span className="text-base text-kumo-default">{s.minutes} min</span>
                          <span className="text-base text-kumo-subtle">Since {new Date(s.since).toLocaleString()}</span>
                        </div>
                      </Table.Cell>
                      <Table.Cell className="hidden xl:table-cell">
                        <span className="text-base text-kumo-subtle">{accessLabel[s.access]}</span>
                      </Table.Cell>
                      <Table.Cell>
                        <div className="flex flex-col items-end justify-end gap-2 2xl:flex-row">
                          {s.pending ? owner && (
                            <>
                              <Button variant="primary" disabled={approving !== null} loading={approving === s.id} onClick={() => void approve(s.id)}>Approve</Button>
                              <Button variant="secondary-destructive" disabled={approving === s.id} onClick={() => openDialog("disconnect", { sessionId: s.id })}>Deny</Button>
                            </>
                          ) : (owner || (me && s.userId === me.id)) && (
                            <Button variant="destructive" icon={<PowerIcon />} onClick={() => openDialog("disconnect", { sessionId: s.id })}>
                              Disconnect
                            </Button>
                          )}
                        </div>
                      </Table.Cell>
                    </Table.Row>
                  );
                })}
              </Table.Body>
            </Table>
          </div>
        )}
      </Card>
      {owner && <OpenTerminals />}
      <BrowserSessions />
    </AppShell>
  );
}
