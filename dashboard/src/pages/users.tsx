import { useState } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Button } from "@cloudflare/kumo/components/button";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { Empty } from "@cloudflare/kumo/components/empty";
import { Table } from "@cloudflare/kumo/components/table";
import { DotsThreeVerticalIcon, LinkIcon, TrashIcon, UserPlusIcon, UsersThreeIcon } from "@phosphor-icons/react";
import type { Role, User } from "../lib/types";
import { actions, openDialog, useStore } from "../lib/store";
import { Avatar, Card, ConfirmDialog, PageHeader, SearchInput, SectionHeading } from "../components/common";
import { AppShell } from "../components/shell";
import { RoleBadge } from "./sessions";

const roles: Role[] = ["Admin", "User", "Temporary user", "Guest"];

function UserMenu({ user, onRemove }: { user: User; onRemove: () => void }) {
  return (
    <DropdownMenu>
      <DropdownMenu.Trigger render={<Button variant="ghost" shape="square" aria-label={`Actions for ${user.name}`} icon={<DotsThreeVerticalIcon weight="bold" />} />} />
      <DropdownMenu.Content align="end" className="w-52">
        <DropdownMenu.Sub>
          <DropdownMenu.SubTrigger>Change role</DropdownMenu.SubTrigger>
          <DropdownMenu.SubContent>
            {roles.map((r) => (
              <DropdownMenu.Item key={r} selected={user.role === r} onClick={() => user.role !== r && actions.changeRole(user.id, r)}>
                {r}
              </DropdownMenu.Item>
            ))}
          </DropdownMenu.SubContent>
        </DropdownMenu.Sub>
        <DropdownMenu.Separator />
        <DropdownMenu.Item variant="danger" icon={<TrashIcon />} onClick={onRemove}>
          Remove user
        </DropdownMenu.Item>
      </DropdownMenu.Content>
    </DropdownMenu>
  );
}

export function UsersPage() {
  const users = useStore((s) => s.users);
  const links = useStore((s) => s.guestLinks);
  const devices = useStore((s) => s.devices);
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
          <Button variant="primary" icon={<UserPlusIcon />} onClick={() => openDialog("invite")}>
            Invite user
          </Button>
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
          <Empty size="sm" icon={<UsersThreeIcon size={32} className="text-kumo-inactive" />} title={users.length ? "No users match" : "No users yet"} description={users.length ? "Try another search." : "Invite someone to give them access."} className="py-12" />
        ) : (
          <div className="overflow-x-auto whitespace-nowrap">
            <Table>
              <Table.Header>
                <Table.Row>
                  <Table.Head>User</Table.Head>
                  <Table.Head className="hidden sm:table-cell">Role</Table.Head>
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
                    <Table.Cell className="hidden xl:table-cell">
                      <span className="text-base text-kumo-subtle">{u.methods}</span>
                    </Table.Cell>
                    <Table.Cell className="hidden lg:table-cell">
                      <span className="text-base text-kumo-default">{u.lastActive}</span>
                    </Table.Cell>
                    <Table.Cell>
                      <div className="flex justify-end">
                        {!u.you && (
                          <UserMenu
                            user={u}
                            onRemove={() => {
                              setRemoving(u);
                              setRemoveOpen(true);
                            }}
                          />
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

      <section className="grid grid-cols-[minmax(0,1fr)] gap-3 pt-2">
        <SectionHeading
          title="Guest links"
          description="Temporary access without an account."
          actions={
            <Button icon={<LinkIcon />} onClick={() => openDialog("share")}>
              Create link
            </Button>
          }
        />
        <Card>
          {links.length === 0 ? (
            <Empty size="sm" icon={<LinkIcon size={32} className="text-kumo-inactive" />} title="No guest links" description="Links you create show up here until they expire." className="py-10" />
          ) : (
            <div className="overflow-x-auto whitespace-nowrap">
              <Table>
                <Table.Header>
                  <Table.Row>
                    <Table.Head>Link</Table.Head>
                    <Table.Head className="hidden lg:table-cell">Device</Table.Head>
                    <Table.Head className="hidden sm:table-cell">Access</Table.Head>
                    <Table.Head className="hidden md:table-cell">Expires</Table.Head>
                    <Table.Head className="hidden xl:table-cell">Uses</Table.Head>
                    <Table.Head>
                      <span className="sr-only">Actions</span>
                    </Table.Head>
                  </Table.Row>
                </Table.Header>
                <Table.Body data-motion-list="">
                  {links.map((g) => (
                    <Table.Row key={g.id}>
                      <Table.Cell>
                        <div className="grid">
                          <span className="text-base text-kumo-default">{g.label}</span>
                          <span className="text-sm text-kumo-subtle">{g.url}</span>
                        </div>
                      </Table.Cell>
                      <Table.Cell className="hidden lg:table-cell">
                        <span className="text-base text-kumo-default">{devices.find((d) => d.id === g.deviceId)?.name ?? "Removed device"}</span>
                      </Table.Cell>
                      <Table.Cell className="hidden sm:table-cell">
                        <Badge variant={g.access === "View only" ? "secondary" : "warning"}>{g.access}</Badge>
                      </Table.Cell>
                      <Table.Cell className="hidden md:table-cell">
                        <span className="text-base text-kumo-default">{g.expires}</span>
                      </Table.Cell>
                      <Table.Cell className="hidden xl:table-cell">
                        <span className="text-base text-kumo-default tabular-nums">{g.uses}</span>
                      </Table.Cell>
                      <Table.Cell>
                        <div className="flex justify-end">
                          <Button variant="secondary-destructive" onClick={() => openDialog("revoke-link", { linkId: g.id })}>
                            Revoke
                          </Button>
                        </div>
                      </Table.Cell>
                    </Table.Row>
                  ))}
                </Table.Body>
              </Table>
            </div>
          )}
        </Card>
      </section>

      <ConfirmDialog
        open={removeOpen}
        onOpenChange={setRemoveOpen}
        title={`Remove ${removing?.name ?? "user"}?`}
        description="They lose access right away and any session they have ends."
        confirm="Remove user"
        onConfirm={() => removing && actions.removeUser(removing.id)}
      />
    </AppShell>
  );
}
