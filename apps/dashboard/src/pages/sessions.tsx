import { BrowserSessions } from "../components/browser-sessions";
import { OpenTerminals } from "../components/open-terminals";
import { useEffect, useRef, useState } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Banner } from "@cloudflare/kumo/components/banner";
import { Button } from "@cloudflare/kumo/components/button";
import { Empty } from "@cloudflare/kumo/components/empty";
import { Table } from "@cloudflare/kumo/components/table";
import { MonitorPlayIcon, PowerIcon, XIcon } from "@phosphor-icons/react";
import { accessLabel, isAdmin } from "../lib/access";
import { navigate, useLocation } from "../lib/router";
import { actions, openDialog, setState, useStore } from "../lib/store";
import { useClock } from "../lib/clock";
import { deviceIcon } from "../lib/icons";
import { Avatar, Card, PageHeader, SearchInput, cx } from "../components/common";
import { AppShell } from "../components/shell";
import { RoleBadge } from "../components/role-badge";

export function SessionsPage() {
  const { dateTime } = useClock();
  const sessions = useStore((s) => s.sessions);
  const devices = useStore((s) => s.devices);
  const me = useStore((s) => s.me);
  /** The Owner and Admins approve and deny requests; whether a session can be ended is the server's answer for each row. */
  const admin = isAdmin(me);
  const terminals = useStore((s) => s.devices.some((d) => d.terminal));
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
    .filter(({ s, d }) => !search || [s.user, s.username ?? "", s.client, s.ip, d?.name ?? ""].some((v) => v.toLowerCase().includes(search.toLowerCase())));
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
    <AppShell crumbs={[{ label: "Active connections" }]}>
      <PageHeader title="Active connections" description="Who is connected right now. Ended connections are in History." />
      {banner && (
        <Banner
          variant="secondary"
          title="Connection ended"
          description={banner}
          action={<Button variant="ghost" size="sm" shape="square" aria-label="Dismiss" icon={<XIcon />} onClick={() => setState({ endedBanner: null })} />}
        />
      )}
      {sessions.length > 0 && <div className="flex flex-wrap items-center justify-between gap-3">
        <span className="text-base text-kumo-subtle">
          {active} {active === 1 ? "connection" : "connections"} now{pending > 0 && `, ${pending} waiting for approval`}
        </span>
        <SearchInput label="Search connections" value={search} onChange={setSearch} className="w-full sm:w-60" />
      </div>}
      <Card>
        {rows.length === 0 ? (
          <Empty
            size="sm"
            icon={<MonitorPlayIcon size={32} className="text-kumo-inactive" />}
            title={sessions.length ? "No connections match" : "Nobody is connected right now"}
            description={sessions.length ? undefined : "Connections show here while they last, so you can end one. Past connections are in History."}
            contents={sessions.length ? <Button onClick={() => setSearch("")}>Clear search</Button> : <Button onClick={() => navigate("/history")}>View past connections</Button>}
            className="py-12"
          />
        ) : (
          <div className="overflow-x-auto whitespace-nowrap">
            <Table>
              <Table.Header>
                <Table.Row>
                  <Table.Head>Computer</Table.Head>
                  <Table.Head className="hidden sm:table-cell">Person</Table.Head>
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
                            {s.username && s.username !== s.user && <span className="wrap-anywhere text-sm text-kumo-subtle sm:hidden">{s.username}</span>}
                            <span className="text-base text-kumo-subtle xl:hidden">{accessLabel[s.access]}</span>
                            {s.pending && <div><Badge variant="warning">Waiting for approval</Badge></div>}
                          </div>
                        </div>
                      </Table.Cell>
                      <Table.Cell className="hidden sm:table-cell">
                        <div className="flex items-center gap-2.5">
                          <Avatar initials={s.initials} />
                          <div className="grid justify-items-start gap-0.5">
                            <span className="text-base text-kumo-default">{s.user}</span>
                            {s.username && s.username !== s.user && <span className="wrap-anywhere text-sm text-kumo-subtle">{s.username}</span>}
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
                          <span className="text-base text-kumo-subtle">Since {dateTime(s.since)}</span>
                        </div>
                      </Table.Cell>
                      <Table.Cell className="hidden xl:table-cell">
                        <span className="text-base text-kumo-subtle">{accessLabel[s.access]}</span>
                      </Table.Cell>
                      <Table.Cell>
                        <div className="flex flex-col items-end justify-end gap-2 2xl:flex-row">
                          {s.pending ? s.waitingForComputer ? <span className="text-base text-kumo-subtle">Waiting for the computer</span> : admin && s.canDisconnect !== false && (
                            <>
                              <Button variant="primary" disabled={approving !== null} loading={approving === s.id} onClick={() => void approve(s.id)}>Approve</Button>
                              <Button variant="secondary-destructive" disabled={approving === s.id} onClick={() => openDialog("disconnect", { sessionId: s.id })}>Deny</Button>
                            </>
                          ) : (s.canDisconnect ?? (admin || (me && s.userId === me.id))) && (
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
      {(admin || terminals) && <OpenTerminals />}
      <BrowserSessions />
    </AppShell>
  );
}
