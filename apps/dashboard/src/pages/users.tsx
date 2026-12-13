import { useState } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Button } from "@cloudflare/kumo/components/button";
import { Empty } from "@cloudflare/kumo/components/empty";
import { Table } from "@cloudflare/kumo/components/table";
import { UserPlusIcon, UsersThreeIcon } from "@phosphor-icons/react";
import type { Access, User } from "../lib/types";
import { actions, openDialog, useStore } from "../lib/store";
import { Avatar, Card, ConfirmDialog, PageHeader, SearchInput } from "../components/common";
import { AppShell } from "../components/shell";
import { RoleBadge } from "./sessions";

const accessLabel: Record<Access, string> = { full: "Full Access", user: "User Access", view: "View Only" };

function AccessBadge({ user }: { user: User }) {
  if (!user.access) return <span className="text-base text-kumo-subtle">{user.role === "Admin" ? "Owner" : "Not set"}</span>;
  return <Badge variant={user.access === "full" ? "warning" : user.access === "view" ? "outline" : "secondary"}>{accessLabel[user.access]}</Badge>;
}

export function UsersPage() {
  const users = useStore((s) => s.users);
  const isOwner = useStore((s) => s.me?.role === "Admin");
  const [search, setSearch] = useState("");
  const [removing, setRemoving] = useState<User | null>(null);
  const [removeOpen, setRemoveOpen] = useState(false);
  const connected = users.filter((u) => u.lastActive === "Connected now").length;
  const shown = users.filter((u) => !search || [u.name, u.email, u.role].some((v) => v.toLowerCase().includes(search.toLowerCase())));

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
          {users.length} users, {connected} connected now
        </span>
        <SearchInput label="Search users" value={search} onChange={setSearch} className="min-w-0 flex-1 sm:w-60 sm:flex-none" />
      </div>
      <Card>
        {shown.length === 0 ? (
          <Empty size="sm" icon={<UsersThreeIcon size={32} className="text-kumo-inactive" />} title={users.length ? "No users match" : "No users yet"} description={users.length ? "Try another search." : isOwner ? "Invite someone to give them access." : "People the owner invites appear here."} className="py-12" />
        ) : (
          <div className="overflow-x-auto whitespace-nowrap">
            <Table>
              <Table.Header>
                <Table.Row>
                  <Table.Head>User</Table.Head>
                  <Table.Head className="hidden sm:table-cell">Role</Table.Head>
                  <Table.Head className="hidden md:table-cell">Access</Table.Head>
                  <Table.Head className="hidden xl:table-cell">Sign-in methods</Table.Head>
                  <Table.Head className="hidden lg:table-cell">Last active</Table.Head>
                  <Table.Head>
                    <span className="sr-only">Actions</span>
                  </Table.Head>
                </Table.Row>
              </Table.Header>
              <Table.Body data-motion-list="">
                {shown.map((u) => (
                  <Table.Row key={u.id}>
                    <Table.Cell>
                      <div className="flex items-center gap-2.5">
                        <Avatar initials={u.initials} />
                        <div className="grid">
                          <span className="text-base text-kumo-default">
                            {u.name} {u.you && <span className="text-kumo-subtle">(you)</span>}
                          </span>
                          <span className="text-base text-kumo-subtle">{u.email}</span>
                        </div>
                      </div>
                    </Table.Cell>
                    <Table.Cell className="hidden sm:table-cell">
                      <RoleBadge role={u.role} />
                    </Table.Cell>
                    <Table.Cell className="hidden md:table-cell">
                      <div className="grid">
                        <AccessBadge user={u} />
                        {u.expires && <span className="text-sm text-kumo-subtle">Ends {u.expires.toLowerCase()}</span>}
                      </div>
                    </Table.Cell>
                    <Table.Cell className="hidden xl:table-cell">
                      <span className="text-base text-kumo-subtle">{u.methods}</span>
                    </Table.Cell>
                    <Table.Cell className="hidden lg:table-cell">
                      <span className="text-base text-kumo-default">{u.lastActive}</span>
                    </Table.Cell>
                    <Table.Cell>
                      <div className="flex justify-end">
                        {!u.you && isOwner && (
                          <Button
                            variant="secondary-destructive"
                            onClick={() => {
                              setRemoving(u);
                              setRemoveOpen(true);
                            }}
                          >
                            Revoke
                          </Button>
                        )}
                      </div>
                    </Table.Cell>
                  </Table.Row>
                ))}
              </Table.Body>
            </Table>
          </div>
        )}
      </Card>

      <ConfirmDialog
        open={removeOpen}
        onOpenChange={setRemoveOpen}
        title={`Revoke access for ${removing?.name ?? "this user"}?`}
        description="They lose access right away and any session they have ends."
        confirm="Revoke access"
        onConfirm={() => removing && actions.removeUser(removing.id)}
      />
    </AppShell>
  );
}
