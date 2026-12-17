import { useState } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Button } from "@cloudflare/kumo/components/button";
import { Empty } from "@cloudflare/kumo/components/empty";
import { Table } from "@cloudflare/kumo/components/table";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { Tooltip } from "@cloudflare/kumo/components/tooltip";
import { DotsThreeIcon, PencilSimpleIcon, SlidersHorizontalIcon, TrashIcon, UserMinusIcon, UserPlusIcon, UsersIcon } from "@phosphor-icons/react";
import type { Access, Grant, User } from "../lib/types";
import { accessLabel, isAdmin, isOwner } from "../lib/access";
import { backend } from "../lib/backend";
import { useClock } from "../lib/clock";
import { actions, openDialog, run, useStore } from "../lib/store";
import { Avatar, Card, ConfirmDialog, PageHeader, SearchInput } from "../components/common";
import { AppShell } from "../components/shell";
import { UserPermissions } from "../components/access-permissions";
import { AccessPill } from "../components/access-countdown";
import { DeleteAccountDialog, UsernameDialog } from "../components/account-dialogs";

/** What a person has: Owner, Admin, or for a User Control or View Only. Elevated keys and the other extras are on the permissions, not here. */
function AccessBadge({ access, role }: { access: Access; role: User["role"] }) {
  if (role === "Owner") return <Badge variant="success">Owner</Badge>;
  if (role === "Admin") return <Badge variant="info">Admin</Badge>;
  return <Badge variant={access === "view" ? "outline" : "secondary"}>{access === "view" ? "View Only" : "Control"}</Badge>;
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

/** The devices a person can use: "All devices", or the names in a line that is cut short, with the full list on hover and focus. */
function DevicesCell({ person }: { person: User }) {
  if (person.primaryOwner || person.role === "Owner" || person.allDevices) return <span>All devices</span>;
  const names = [...new Set(liveGrants(person).map((g) => g.device).filter((n): n is string => !!n))];
  if (!names.length) return <span className="text-kumo-subtle">No devices</span>;
  const line = names.join(", ");
  return (
    <Tooltip
      content={<span className="grid gap-0.5">{names.map((n) => <span key={n}>{n}</span>)}</span>}
      render={<span tabIndex={0} aria-label={`Devices: ${line}`} className="block truncate rounded-sm focus-visible:ring-2 focus-visible:ring-kumo-brand focus-visible:outline-none">{line}</span>}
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

export function UsersPage() {
  const users = useStore((s) => s.users);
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
    <AppShell crumbs={[{ label: "Users" }]}>
      <PageHeader
        title="Users"
        actions={
          admin && (
            <Button variant="primary" icon={<UserPlusIcon />} onClick={() => openDialog("invite")}>
              Invite user
            </Button>
          )
        }
      />
      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-3">
        <span className="text-base text-kumo-subtle">
          {users.length} {users.length === 1 ? "person" : "people"}, {connected} connected now
        </span>
        <SearchInput label="Search users" value={search} onChange={setSearch} className="min-w-0 flex-1 sm:w-60 sm:flex-none" />
      </div>
      <Card className="@container">
        {shown.length === 0 ? (
          <Empty
            size="sm"
            icon={<UsersIcon size={32} className="text-kumo-inactive" />}
            title={users.length ? "No users match" : "No users yet"}
            description={users.length ? "Try a name, username or device." : admin ? "Invite someone to give them access." : "People the owner invites appear here."}
            contents={users.length ? <Button onClick={() => setSearch("")}>Clear search</Button> : admin ? <Button variant="primary" icon={<UserPlusIcon />} onClick={() => openDialog("invite")}>Invite user</Button> : undefined}
            className="py-12"
          />
        ) : (
          <div className="overflow-x-auto rounded-[inherit]">
            <Table>
              <Table.Header className="@max-2xl:hidden">
                <Table.Row>
                  <Table.Head>User</Table.Head>
                  <Table.Head>Access</Table.Head>
                  <Table.Head>Devices</Table.Head>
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
                  const canRevoke = mine && !u.you && grants.length > 0;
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
                                    Delete access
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

      <ConfirmDialog
        open={!!approving}
        onOpenChange={(open) => { if (!open) setApproving(null); }}
        title="Approve device access?"
        description={approving ? "Grant " + approving.grants.map((g) => accessLabel[g.access] + " on " + (g.device ?? "this device")).join(", ") + " to " + approving.name + " (" + approving.username + ")" + (approving.grants[0]?.hours ? " for " + approving.grants[0].hours + " hours?" : " without expiration?") : ""}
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
        title={removing?.grants.length === 1 && removing.grants[0]!.device ? `Delete access to ${removing.grants[0]!.device} for ${removing.name}?` : `Delete access for ${removing?.name ?? "this user"}?`}
        description={removing && removing.grants.length > 1 ? `They lose access to ${removing.grants.length} devices right away and any session they have ends.` : "They lose access right away and any session they have ends."}
        confirm="Delete access"
        onConfirm={async () => {
          for (const g of removing?.grants ?? []) await actions.removeUser(g.id);
        }}
      />
    </AppShell>
  );
}
