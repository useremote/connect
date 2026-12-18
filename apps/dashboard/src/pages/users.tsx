import { useCallback, useEffect, useState } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Banner } from "@cloudflare/kumo/components/banner";
import { Button } from "@cloudflare/kumo/components/button";
import { Empty } from "@cloudflare/kumo/components/empty";
import { Table } from "@cloudflare/kumo/components/table";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { Tooltip } from "@cloudflare/kumo/components/tooltip";
import { ClockCountdownIcon, CopyIcon, DotsThreeIcon, LinkIcon, PencilSimpleIcon, SlidersHorizontalIcon, TrashIcon, UserMinusIcon, UserPlusIcon, UsersIcon } from "@phosphor-icons/react";
import { Text } from "@cloudflare/kumo/components/text";
import type { Access, Grant, OutgoingInvitation, User } from "../lib/types";
import { accessLabel, isAdmin, isOwner } from "../lib/access";
import { backend } from "../lib/backend";
import { useClock } from "../lib/clock";
import { actions, openDialog, run, toasts, useStore } from "../lib/store";
import { Avatar, Card, ConfirmDialog, PageHeader, SearchInput } from "../components/common";
import { AppShell } from "../components/shell";
import { UserPermissions } from "../components/access-permissions";
import { AccessPill, useNow } from "../components/access-countdown";
import { DeleteAccountDialog, UsernameDialog } from "../components/account-dialogs";

/** What a person has: Owner, Admin, or for a User Control or View only. Elevated keys and the other extras are on the permissions, not here. */
function AccessBadge({ access, role }: { access: Access; role: User["role"] }) {
  if (role === "Owner") return <Badge variant="success">Owner</Badge>;
  if (role === "Admin") return <Badge variant="info">Admin</Badge>;
  return <Badge variant={access === "view" ? "outline" : "secondary"}>{access === "view" ? "View only" : "Control"}</Badge>;
}

/** Grants that still count: the expired ones only show when nothing else is left. */
function liveGrants(person: User) {
  const grants = person.grants ?? [];
  const live = grants.filter((g) => g.status !== "Expired");
  return live.length ? live : grants;
}

/** The access column: one badge, and the countdown pill beside it for temporary access. Nothing else. */
function AccessCell({ person }: { person: User }) {
  const role = person.primaryOwner ? "Owner" : person.role;
  const kinds = role === "User" ? [...new Set(liveGrants(person).map((g) => (g.access === "view" ? "view" : "user") as Access))] : [];
  return (
    <span className="flex flex-wrap items-center gap-1.5 @2xl:flex-nowrap">
      {kinds.length ? kinds.map((k) => <AccessBadge key={k} access={k} role={role} />) : <AccessBadge access="user" role={role} />}
      {role !== "Owner" && <AccessPill expiresAt={person.expiresAt} />}
    </span>
  );
}

/** The computers a person can use: "All computers", or the names in a line that is cut short, with the full list on hover and focus. */
function DevicesCell({ person }: { person: User }) {
  if (person.primaryOwner || person.role === "Owner" || person.allDevices) return <span>All computers</span>;
  const names = [...new Set(liveGrants(person).map((g) => g.device).filter((n): n is string => !!n))];
  if (!names.length) return <span className="text-kumo-subtle">No computers</span>;
  const line = names.join(", ");
  return (
    <Tooltip
      content={<span className="grid gap-0.5">{names.map((n) => <span key={n}>{n}</span>)}</span>}
      render={<span tabIndex={0} aria-label={`Computers: ${line}`} className="block truncate rounded-sm focus-visible:ring-2 focus-visible:ring-kumo-brand focus-visible:outline-none">{line}</span>}
    />
  );
}

/** Awaiting approval, Invited or Expired, beside the name. The link's end is on hover, so the row stays free of dates. */
function StatusBadge({ person }: { person: User }) {
  const status = person.status;
  if (!status || status === "Active") return null;
  const grant = (person.grants ?? []).find((g) => g.inviteUntil);
  const { dateTime } = useClock();
  const badge = <Badge variant={status === "Awaiting approval" ? "warning" : status === "Invited" ? "outline" : "secondary"}>{status}</Badge>;
  if (status !== "Invited" || !grant?.inviteUntil) return badge;
  return <Tooltip content={`Link expires ${dateTime(grant.inviteUntil)}`} render={<span tabIndex={0} className="inline-flex rounded-full focus-visible:ring-2 focus-visible:ring-kumo-brand focus-visible:outline-none">{badge}</span>} />;
}


/** "9:41": minutes and seconds left on a ten-minute link. Empty once it has passed. */
function linkLeft(iso: string, now: number) {
  const total = Math.floor((Date.parse(iso) - now) / 1000);
  if (!Number.isFinite(total) || total <= 0) return "";
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, "0")}`;
}

/** The live countdown on an invitation. The exact time is on hover and focus. */
function LinkCountdown({ expiresAt, now }: { expiresAt: string; now: number }) {
  const { expiry } = useClock();
  const left = linkLeft(expiresAt, now);
  const exact = expiry(expiresAt, now);
  return (
    <Tooltip
      content={`Expires ${exact}`}
      render={
        <span role="timer" tabIndex={0} aria-label={left ? `Expires in ${left}, ${exact}` : "Expired"}
          className="inline-flex shrink-0 rounded-full focus-visible:ring-2 focus-visible:ring-kumo-brand focus-visible:outline-none">
          <Badge variant={Date.parse(expiresAt) - now < 120_000 ? "warning" : "secondary"}>
            <ClockCountdownIcon size={14} className="mr-1 inline" aria-hidden />
            <span className="tabular-nums">{left || "Expired"}</span>
          </Badge>
        </span>
      }
    />
  );
}

const invitationName = (i: OutgoingInvitation) => (i.role === "Admin" ? "Admin invitation" : "Invitation");

/**
 * Invitations nobody has used yet, below the people. Nothing shows while there are none. The Owner sees every one, an Admin only their own; the server
 * decides. The link and PIN are never shown: Copy asks the server for one, after a recent confirmation.
 */
function OutgoingInvitations() {
  const users = useStore((s) => s.users);
  const [rows, setRows] = useState<OutgoingInvitation[] | null>(null);
  const [copying, setCopying] = useState("");
  const [deleting, setDeleting] = useState<OutgoingInvitation | null>(null);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const now = useNow(1000);
  const [loadFailed, setLoadFailed] = useState(false);
  const refresh = useCallback(() => backend.listInvitations().then((list) => { setRows(list); setLoadFailed(false); },
    () => { setRows((old) => old ?? []); setLoadFailed(true); }), []);
  // Again whenever the people change (a new invitation, or one claimed), and every half minute.
  useEffect(() => {
    void refresh();
    const timer = setInterval(() => void refresh(), 30_000);
    return () => clearInterval(timer);
  }, [refresh, users]);
  const live = (rows ?? []).filter((i) => Date.parse(i.expiresAt) > now);

  const copy = async (i: OutgoingInvitation, what: "link" | "pin") => {
    setCopying(i.id + what);
    try {
      const value = await backend.copyInvitation(i.id, what);
      await navigator.clipboard.writeText(value).catch(() => { throw new Error("The browser didn't allow copying. Try again."); });
      toasts.add({ title: what === "link" ? "Link copied" : "PIN copied", timeout: 3000 });
    } catch (e) {
      toasts.add({ title: what === "link" ? "Couldn't copy the link" : "Couldn't copy the PIN", description: e instanceof Error ? e.message : undefined, variant: "error", timeout: 6000 });
      void refresh();
    } finally {
      setCopying("");
    }
  };

  return (
    <>
      {loadFailed && (
        <Banner
          variant="error"
          title="Couldn't load invitations"
          description="Links you made still work. Check your connection, then try again."
          action={<Button size="sm" onClick={() => void refresh()}>Try again</Button>}
        />
      )}
      {live.length > 0 && (
        <section aria-labelledby="invitations-heading" className="grid gap-3">
          <Text as="h2" variant="heading" id="invitations-heading">Invitations</Text>
          <Card className="@container">
            <div className="overflow-x-auto rounded-[inherit]">
              <Table>
                <Table.Header className="@max-2xl:hidden">
                  <Table.Row>
                    <Table.Head>Invitation</Table.Head>
                    <Table.Head className="whitespace-nowrap">Created by</Table.Head>
                    <Table.Head className="whitespace-nowrap">Expires in</Table.Head>
                    <Table.Head className="w-px"><span className="sr-only">Actions</span></Table.Head>
                  </Table.Row>
                </Table.Header>
                <Table.Body data-motion-list="">
                  {live.map((i) => {
                    const name = invitationName(i);
                    const devices = i.allDevices ? "All computers, including ones added later" : i.devices.join(", ") || "No computers";
                    return (
                      <Table.Row key={i.id} data-testid="invitation-row" className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-2 @max-2xl:px-3 @max-2xl:py-3 @2xl:table-row">
                        <Table.Cell className="col-start-1 row-start-1 min-w-0 @max-2xl:p-0! @2xl:w-full @2xl:max-w-0 @2xl:align-middle">
                          <div className="grid min-w-0">
                            <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
                              <span className="wrap-anywhere text-base text-kumo-default">{name}</span>
                              {i.role === "Admin" && <Badge variant="info">Admin</Badge>}
                            </span>
                            <span className="truncate text-base text-kumo-subtle">
                              {devices}{i.pinTries > 0 && `, ${i.pinTries} wrong ${i.pinTries === 1 ? "PIN" : "PINs"}`}
                            </span>
                          </div>
                        </Table.Cell>
                        <Table.Cell className="col-start-1 row-start-2 text-base @max-2xl:p-0! @max-2xl:text-kumo-subtle @2xl:align-middle @2xl:whitespace-nowrap">
                          <span className="@2xl:hidden">By </span>{i.createdBy.name || "Unknown"}{i.createdBy.you && <span className="text-kumo-subtle"> (you)</span>}
                        </Table.Cell>
                        <Table.Cell className="col-start-2 row-start-1 justify-self-end @max-2xl:p-0! @2xl:align-middle">
                          <LinkCountdown expiresAt={i.expiresAt} now={now} />
                        </Table.Cell>
                        <Table.Cell className="col-span-2 col-start-1 row-start-3 @max-2xl:p-0! @2xl:w-px @2xl:align-middle">
                          <div className="flex flex-wrap items-center gap-2 @2xl:flex-nowrap @2xl:justify-end">
                            {i.copyable ? (
                              <>
                                <Button size="sm" icon={<LinkIcon />} loading={copying === i.id + "link"} aria-label={`Copy link for ${name}`} onClick={() => void copy(i, "link")}>Copy link</Button>
                                <Button size="sm" icon={<CopyIcon />} loading={copying === i.id + "pin"} aria-label={`Copy PIN for ${name}`} onClick={() => void copy(i, "pin")}>Copy PIN</Button>
                              </>
                            ) : (
                              <Tooltip content="Made before invitations could be copied again. Delete it and create a new one if you need the link."
                                render={<span tabIndex={0} className="text-base whitespace-nowrap text-kumo-subtle">Can't copy</span>} />
                            )}
                            <Button size="sm" variant="secondary-destructive" icon={<TrashIcon />} aria-label={`Delete ${name}`}
                              onClick={() => { setDeleting(i); setDeleteOpen(true); }}>Delete</Button>
                          </div>
                        </Table.Cell>
                      </Table.Row>
                    );
                  })}
                </Table.Body>
              </Table>
            </div>
          </Card>
        </section>
      )}
      <ConfirmDialog
        open={deleteOpen}
        onOpenChange={setDeleteOpen}
        title="Delete invitation?"
        description={deleting ? `The link and PIN for ${invitationName(deleting)} stop working now.` : ""}
        confirm="Delete invitation"
        onConfirm={async () => {
          if (deleting) await run(() => backend.deleteInvitation(deleting.id), "Couldn't delete the invitation", "Invitation deleted");
          void refresh();
        }}
      />
    </>
  );
}

export function UsersPage() {
  const everyone = useStore((s) => s.users);
  // Unclaimed links are listed under Invitations, not as people.
  const users = everyone.filter((u) => !u.accountId?.startsWith("link "));
  const admin = useStore((s) => isAdmin(s.me));
  const owner = useStore((s) => isOwner(s.me));
  /** The Owner manages everyone else; an Admin manages Users, never the Owner or another Admin. The server checks again. */
  const manages = (u: User) => !u.primaryOwner && u.role !== "Owner" && (owner || u.role === "User");
  const { dateTime } = useClock();
  const [search, setSearch] = useState("");
  const [permitting, setPermitting] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<User | null>(null);
  const [renameOpen, setRenameOpen] = useState(false);
  const [deleting, setDeleting] = useState<User | null>(null);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [removing, setRemoving] = useState<{ name: string; grants: Grant[] } | null>(null);
  const [removeOpen, setRemoveOpen] = useState(false);
  const revoke = (name: string, grants: Grant[]) => { setRemoving({ name, grants }); setRemoveOpen(true); };
  const [approving, setApproving] = useState<{ username: string; userId: string; name: string; grants: Grant[] } | null>(null);
  const connected = useStore((s) => s.sessions.length);
  const q = search.trim().toLowerCase();
  const shown = users.filter((u) => !q || [u.name, u.username, u.role, u.status, ...(u.grants ?? []).map((g) => g.device)].some((v) => v?.toLowerCase().includes(q)));
  const approve = (u: User, grants: Grant[]) => setApproving({ name: u.name, username: u.username ?? "", userId: u.accountId ?? "", grants });

  return (
    <AppShell crumbs={[{ label: "People" }]}>
      <PageHeader
        title="People"
        description="Who can use your computers, and what they can do."
        actions={
          admin && (
            <Button variant="primary" icon={<UserPlusIcon />} onClick={() => openDialog("invite")}>
              Invite someone
            </Button>
          )
        }
      />
      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-3">
        <span className="text-base text-kumo-subtle">
          {users.length} {users.length === 1 ? "person" : "people"}, {connected} connected now
        </span>
        <SearchInput label="Search people" value={search} onChange={setSearch} className="min-w-0 flex-1 sm:w-60 sm:flex-none" />
      </div>
      <Card className="@container">
        {shown.length === 0 ? (
          <Empty
            size="sm"
            icon={<UsersIcon size={32} className="text-kumo-inactive" />}
            title={users.length ? "Nobody matches" : "Nobody else uses Remote yet"}
            description={users.length ? undefined : admin ? "Invite someone to share your computers with them. You choose which computers and what they can do." : undefined}
            contents={users.length ? <Button onClick={() => setSearch("")}>Clear search</Button> : admin ? <Button variant="primary" icon={<UserPlusIcon />} onClick={() => openDialog("invite")}>Invite someone</Button> : undefined}
            className="py-12"
          />
        ) : (
          <div className="overflow-x-auto rounded-[inherit]">
            <Table>
              <Table.Header className="@max-2xl:hidden">
                <Table.Row>
                  <Table.Head>Person</Table.Head>
                  <Table.Head>Access</Table.Head>
                  <Table.Head>Computers</Table.Head>
                  <Table.Head className="hidden @4xl:table-cell">Last sign-in</Table.Head>
                  <Table.Head className="w-px">
                    <span className="sr-only">Actions</span>
                  </Table.Head>
                </Table.Row>
              </Table.Header>
              <Table.Body data-motion-list="">
                {shown.map((u) => {
                  const grants = u.grants ?? [];
                  const pending = grants.filter((g) => g.pendingApproval);
                  const lastSignIn = dateTime(u.lastActive);
                  const mine = admin && manages(u);
                  const canPermit = mine && (u.canChangeRole || grants.some((g) => g.status !== "Expired"));
                  const canRevoke = !u.username && mine && !u.you && grants.length > 0;
                  const canRename = mine && !!u.accountId && !u.accountId.startsWith("link ") && !!u.username;
                  const canApprove = mine && pending.length > 0;
                  const hasMenu = canPermit || canRevoke || canRename;
                  return (
                    // Narrow cards: the person and their menu on the first line, then access, then devices. Wide: a plain table row.
                    <Table.Row key={u.id} className="grid grid-cols-[auto_minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1.5 @max-2xl:px-3 @max-2xl:py-3 @2xl:table-row">
                      <Table.Cell className="col-span-2 col-start-1 row-start-1 min-w-0 @max-2xl:p-0! @2xl:min-w-60 @2xl:align-middle">
                        <div className="flex items-center gap-2.5">
                          <Avatar initials={u.initials} />
                          <div className="grid min-w-0">
                            <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
                              <span className="wrap-anywhere text-base text-kumo-default">
                                {u.name} {u.you && <span className="text-kumo-subtle">(you)</span>}
                              </span>
                              <StatusBadge person={u} />
                            </span>
                            {u.username && u.username !== u.name && <span className="wrap-anywhere text-base text-kumo-subtle">{u.username}</span>}
                          </div>
                        </div>
                      </Table.Cell>
                      <Table.Cell className="col-start-1 row-start-2 @max-2xl:p-0! @max-2xl:pl-[34px]! @2xl:align-middle @2xl:whitespace-nowrap">
                        <AccessCell person={u} />
                      </Table.Cell>
                      <Table.Cell className="col-start-2 row-start-2 min-w-0 @max-2xl:p-0! @max-2xl:text-kumo-subtle @2xl:w-full @2xl:max-w-0 @2xl:min-w-32 @2xl:align-middle">
                        <DevicesCell person={u} />
                      </Table.Cell>
                      <Table.Cell className="hidden whitespace-nowrap text-kumo-subtle @4xl:table-cell @4xl:align-middle">{lastSignIn}</Table.Cell>
                      <Table.Cell className="col-start-3 row-start-1 @max-2xl:p-0! @2xl:w-px @2xl:align-middle">
                        <div className="flex items-center justify-end gap-2">
                          {canApprove && (
                            <Button size="sm" variant="primary" onClick={() => approve(u, pending)}>
                              Approve
                            </Button>
                          )}
                          {hasMenu && (
                            <DropdownMenu>
                              <DropdownMenu.Trigger render={<Button size="sm" variant="ghost" shape="square" aria-label={`More for ${u.name}`} icon={<DotsThreeIcon />} />} />
                              <DropdownMenu.Content align="end">
                                {canPermit && (
                                  <DropdownMenu.Item icon={<SlidersHorizontalIcon />} onClick={() => setPermitting(u.id)}>
                                    Permissions
                                  </DropdownMenu.Item>
                                )}
                                {canRename && (
                                  <DropdownMenu.Item icon={<PencilSimpleIcon />} onClick={() => { setRenaming(u); setRenameOpen(true); }}>
                                    Change username
                                  </DropdownMenu.Item>
                                )}
                                {(canPermit || canRename) && (canRevoke || canRename) && <DropdownMenu.Separator />}
                                {canRevoke && (
                                  <DropdownMenu.Item icon={<UserMinusIcon />} variant="danger" onClick={() => revoke(u.name, grants)}>
                                    Cancel invitation
                                  </DropdownMenu.Item>
                                )}
                                {canRename && (
                                  <DropdownMenu.Item icon={<TrashIcon />} variant="danger" onClick={() => { setDeleting(u); setDeleteOpen(true); }}>
                                    Delete account
                                  </DropdownMenu.Item>
                                )}
                              </DropdownMenu.Content>
                            </DropdownMenu>
                          )}
                          {canPermit && <UserPermissions user={u} open={permitting === u.id} onOpenChange={(open) => setPermitting(open ? u.id : null)} />}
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
      {admin && <OutgoingInvitations />}

      <ConfirmDialog
        open={!!approving}
        onOpenChange={(open) => { if (!open) setApproving(null); }}
        title={approving ? `Approve ${approving.name}?` : "Approve access?"}
        description={approving ? approving.name + (approving.username ? " (" + approving.username + ")" : "") + " gets " + approving.grants.map((g) => accessLabel[g.access] + " on " + (g.device ?? "this computer")).join(", ") + (approving.grants[0]?.hours ? " for " + approving.grants[0].hours + " hours." : ", with no end date.") : ""}
        confirm="Approve access"
        tone="primary"
        onConfirm={() => approving && run(async () => { for (const g of approving.grants) await backend.approveInvite(g.id, approving.userId); }, "Couldn't approve access", "Access approved")}
      />
      <UsernameDialog open={renameOpen} onOpenChange={setRenameOpen} current={renaming?.username ?? ""} who={renaming?.name}
        onSave={username => renaming?.accountId ? actions.renameUser(renaming.accountId, username) : Promise.resolve(false)} />
      <DeleteAccountDialog open={deleteOpen} onOpenChange={setDeleteOpen} username={deleting?.username ?? ""} name={deleting?.name ?? ""}
        onDelete={typed => deleting?.accountId ? actions.deleteUser(deleting.accountId, typed) : Promise.resolve(false)} />
      <ConfirmDialog
        open={removeOpen}
        onOpenChange={setRemoveOpen}
        title="Cancel invitation?"
        description="The invite link will stop working."
        confirm="Cancel invitation"
        onConfirm={async () => {
          const grant = removing?.grants[0];
          if (grant) await run(() => backend.removeUser(grant.id), "Couldn't cancel invitation", "Invitation cancelled");
        }}
      />
    </AppShell>
  );
}
