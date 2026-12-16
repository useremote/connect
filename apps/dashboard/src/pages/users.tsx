import { useState } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Button } from "@cloudflare/kumo/components/button";
import { Empty } from "@cloudflare/kumo/components/empty";
import { Table } from "@cloudflare/kumo/components/table";
import { UserPlusIcon, UsersThreeIcon } from "@phosphor-icons/react";
import type { Access, Grant, User } from "../lib/types";
import { accessLabel } from "../lib/access";
import { actions, openDialog, useStore } from "../lib/store";
import { Avatar, Card, ConfirmDialog, PageHeader, SearchInput } from "../components/common";
import { AppShell } from "../components/shell";
import { GrantPermissionsMenu, TemporaryPermissions } from "../components/access-permissions";
import { RoleBadge } from "./sessions";

const when = (iso?: string) => (iso && Number.isFinite(Date.parse(iso)) ? new Date(iso).toLocaleString() : "");

function term(g: Grant) {
  if (g.inviteUntil) return "Link expires " + when(g.inviteUntil);
  return g.expires ? "Access ends " + when(g.expires) : g.hours ? g.hours + " hours of access" : "No access expiration";
}

function AccessBadge({ access }: { access: Access }) {
  return <Badge variant={access === "full" ? "warning" : access === "view" ? "outline" : "secondary"}>{accessLabel[access]}</Badge>;
}

/** Each device the person may use, with its access, state and term. */
function Grants({ person, isOwner, onApprove, onRemove }: { person: User; isOwner: boolean; onApprove: (g: Grant) => void; onRemove: (g: Grant) => void }) {
  const grants = person.grants ?? [];
  if (!grants.length) return <span className="text-base text-kumo-subtle">{person.role === "Admin" ? "Owner" : "Not set"}</span>;
  const several = grants.length > 1;
  return (
    <ul className="grid gap-1.5">
      {grants.map((g) => (
        <li key={g.id} className="grid justify-items-start gap-0.5">
          <span className="flex flex-wrap items-center gap-2">
            <AccessBadge access={g.access} />
            {g.device && <span className="wrap-anywhere text-base text-kumo-default">{g.device}</span>}
            {g.status !== "Active" && <span className="text-base text-kumo-subtle">{g.status}</span>}
            {isOwner && several && g.pendingApproval && (
              <Button size="sm" variant="primary" onClick={() => onApprove(g)}>
                Approve
              </Button>
            )}
            {isOwner && several && (
              <Button size="sm" variant="ghost" aria-label={`Remove access to ${g.device ?? "this device"}`} onClick={() => onRemove(g)}>
                Remove
              </Button>
            )}
          </span>
          <span className="text-base text-kumo-subtle">{term(g)}</span>
          {isOwner && g.status !== "Expired" && <GrantPermissionsMenu grant={g} name={person.name} email={person.email} />}
        </li>
      ))}
    </ul>
  );
}

export function UsersPage() {
  const users = useStore((s) => s.users);
  const isOwner = useStore((s) => s.me?.role === "Admin");
  const [search, setSearch] = useState("");
  const [removing, setRemoving] = useState<{ name: string; grants: Grant[] } | null>(null);
  const [removeOpen, setRemoveOpen] = useState(false);
  const revoke = (name: string, grants: Grant[]) => { setRemoving({ name, grants }); setRemoveOpen(true); };
  const [approving, setApproving] = useState<{ email: string; name: string; emailVerified?: boolean; grant: Grant } | null>(null);
  const connected = useStore((s) => s.sessions.length);
  const q = search.toLowerCase();
  const shown = users.filter((u) => !q || [u.name, u.email, u.role, ...(u.grants ?? []).map((g) => g.device)].some((v) => v?.toLowerCase().includes(q)));
  const grantsOf = (u: User) => u.grants ?? [];
  const approve = (u: User, grant: Grant) => setApproving({ name: u.name, emailVerified: u.emailVerified, email: u.email ?? "", grant });

  return (
    <AppShell crumbs={[{ label: "Users" }]}>
      <PageHeader
        title="Users"
        actions={
          isOwner && (
            <Button variant="primary" icon={<UserPlusIcon />} onClick={() => openDialog("invite")}>
              Invite user
            </Button>
          )
        }
      />
      <div className="flex flex-wrap items-center justify-between gap-3">
        <span className="text-base text-kumo-subtle">
          {users.length} {users.length === 1 ? "person" : "people"}, {connected} connected now
        </span>
        <SearchInput label="Search users" value={search} onChange={setSearch} className="min-w-0 flex-1 sm:w-60 sm:flex-none" />
      </div>
      <Card>
        {shown.length === 0 ? (
          <Empty size="sm" icon={<UsersThreeIcon size={32} className="text-kumo-inactive" />} title={users.length ? "No users match" : "No users yet"} description={users.length ? "Try another search." : isOwner ? "Invite someone to give them access." : "People the owner invites appear here."} className="py-12" />
        ) : (
          <div className="overflow-x-auto md:whitespace-nowrap">
            <Table>
              <Table.Header>
                <Table.Row>
                  <Table.Head>User</Table.Head>
                  <Table.Head className="hidden sm:table-cell">Role</Table.Head>
                  <Table.Head className="hidden md:table-cell">Access</Table.Head>
                  <Table.Head className="hidden xl:table-cell">Sign-in methods</Table.Head>
                  <Table.Head className="hidden lg:table-cell">Last sign-in</Table.Head>
                  <Table.Head>
                    <span className="sr-only">Actions</span>
                  </Table.Head>
                </Table.Row>
              </Table.Header>
              <Table.Body data-motion-list="">
                {shown.map((u) => {
                  const grants = grantsOf(u);
                  const single = grants.length === 1 ? grants[0] : undefined;
                  const lastSignIn = when(u.lastActive);
                  const list = <Grants person={u} isOwner={isOwner} onApprove={(g) => approve(u, g)} onRemove={(g) => revoke(u.name, [g])} />;
                  return (
                    <Table.Row key={u.id}>
                      <Table.Cell className="align-top">
                        <div className="flex items-start gap-2.5">
                          <Avatar initials={u.initials} />
                          <div className="grid min-w-0">
                            <span className="wrap-anywhere text-base text-kumo-default">
                              {u.name} {u.you && <span className="text-kumo-subtle">(you)</span>}
                            </span>
                            {u.email && u.email !== u.name && <span className="wrap-anywhere text-base text-kumo-subtle">{u.email}</span>}
                            {u.emailVerified === false && <Badge variant="warning">Email not verified</Badge>}
                            {lastSignIn && <span className="text-base text-kumo-subtle lg:hidden">Signed in {lastSignIn}</span>}
                            <div className="mt-1 md:hidden">{list}</div>
                          </div>
                        </div>
                      </Table.Cell>
                      <Table.Cell className="hidden align-top sm:table-cell">
                        <RoleBadge role={u.role} />
                      </Table.Cell>
                      <Table.Cell className="hidden align-top md:table-cell">{list}</Table.Cell>
                      <Table.Cell className="hidden align-top xl:table-cell">
                        {u.methods && <span className="text-base text-kumo-subtle">{u.methods}</span>}
                      </Table.Cell>
                      <Table.Cell className="hidden align-top lg:table-cell">
                        {lastSignIn && <span className="text-base text-kumo-default">{lastSignIn}</span>}
                      </Table.Cell>
                      <Table.Cell className="align-top">
                        <div className="flex justify-end gap-2">
                          {isOwner && single?.pendingApproval && <Button variant="primary" onClick={() => approve(u, single)}>Approve</Button>}
                          {!u.you && isOwner && grants.length > 0 && (
                            <Button variant="secondary-destructive" onClick={() => revoke(u.name, grants)}>
                              Revoke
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

      {isOwner && <TemporaryPermissions />}

      <ConfirmDialog
        open={!!approving}
        onOpenChange={(open) => { if (!open) setApproving(null); }}
        title="Approve device access?"
        description={approving ? "Grant " + accessLabel[approving.grant.access] + " on " + (approving.grant.device ?? "this device") + " to " + approving.name + " <" + approving.email + ">" + (approving.grant.hours ? " for " + approving.grant.hours + " hours?" : " without expiration?") + (approving.emailVerified === false ? " Email not verified." : "") : ""}
        confirm="Approve access"
        tone="primary"
        onConfirm={() => approving && actions.approveInvite(approving.grant.id, approving.email)}
      />
      <ConfirmDialog
        open={removeOpen}
        onOpenChange={setRemoveOpen}
        title={removing?.grants.length === 1 && removing.grants[0]!.device ? `Revoke access to ${removing.grants[0]!.device} for ${removing.name}?` : `Revoke access for ${removing?.name ?? "this user"}?`}
        description={removing && removing.grants.length > 1 ? `They lose access to ${removing.grants.length} devices right away and any session they have ends.` : "They lose access right away and any session they have ends."}
        confirm="Revoke access"
        onConfirm={async () => {
          for (const g of removing?.grants ?? []) await actions.removeUser(g.id);
        }}
      />
    </AppShell>
  );
}
