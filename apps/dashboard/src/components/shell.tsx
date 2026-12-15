import { useEffect, useState, type ReactNode } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Breadcrumbs } from "@cloudflare/kumo/components/breadcrumbs";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { Input } from "@cloudflare/kumo/components/input";
import { Sidebar } from "@cloudflare/kumo/components/sidebar";
import { Tooltip } from "@cloudflare/kumo/components/tooltip";
import {
  CaretUpIcon,
  CellSignalHighIcon,
  ClockCounterClockwiseIcon,
  DesktopIcon,
  GearSixIcon,
  KeyIcon,
  MagnifyingGlassIcon,
  MonitorIcon,
  PencilSimpleIcon,
  SignOutIcon,
  UsersIcon,
} from "@phosphor-icons/react";
import { navigate, useLocation } from "../lib/router";
import { actions, setState, useStore } from "../lib/store";
import { deviceIcon } from "../lib/icons";
import { Avatar, cx, req } from "./common";
import { UpdateButton } from "./update";
import { BRAND, CHANNEL_TAG } from "../lib/brand";

export type Crumb = { label: string; href?: string };

const nav = [
  { href: "/devices", label: "Devices", icon: DesktopIcon, match: ["/devices", "/connect", "/session"] },
  { href: "/sessions", label: "Sessions", icon: CellSignalHighIcon, match: ["/sessions"] },
  { href: "/users", label: "Users", icon: UsersIcon, match: ["/users"] },
  { href: "/history", label: "History", icon: ClockCounterClockwiseIcon, match: ["/history"] },
];

export function BrandMark() {
  return (
    <span className="inline-flex size-6 shrink-0 items-center justify-center rounded-md bg-kumo-brand text-white" aria-hidden>
      <MonitorIcon size={14} />
    </span>
  );
}

function SearchTrigger() {
  return (
    <button
      type="button"
      data-kumo-component="SearchTrigger"
      onClick={() => setState({ paletteOpen: true })}
      className="flex h-[34px] w-full items-center gap-2 rounded-lg bg-kumo-control pr-1.5 pl-2.5 text-left text-base text-kumo-subtle ring ring-kumo-line hover:bg-kumo-tint focus-visible:ring-2 focus-visible:ring-kumo-brand focus-visible:outline-none"
    >
      <MagnifyingGlassIcon size={14} />
      <span className="flex-1">Search</span>
      <kbd className="kbd">Ctrl K</kbd>
    </button>
  );
}

function EditProfileDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog size="base" className="p-8">
        <ProfileForm onDone={() => onOpenChange(false)} />
      </Dialog>
    </Dialog.Root>
  );
}

/** Mounts each time the dialog opens, so it always starts from the saved profile. */
function ProfileForm({ onDone }: { onDone: () => void }) {
  const me = useStore((s) => s.me);
  // Password sign-in uses the email, so it's required once a password is set.
  const emailRequired = useStore((s) => !!s.authSettings?.password);
  const [name, setName] = useState(me?.name ?? "");
  const [email, setEmail] = useState(me?.email ?? "");
  const [saving, setSaving] = useState(false);
  return (
    <form
      className="grid gap-6"
      onSubmit={async (e) => {
        e.preventDefault();
        setSaving(true);
        const saved = await actions.updateProfile(name.trim(), email.trim());
        setSaving(false);
        if (saved) onDone();
      }}
    >
      <div className="grid gap-1.5">
        <Dialog.Title className="text-lg font-semibold">Edit profile</Dialog.Title>
        <Dialog.Description className="text-base text-kumo-subtle">How you appear in Remote.</Dialog.Description>
      </div>
      <div className="grid gap-4">
        <Input label={req("Name")} autoComplete="name" value={name} onChange={(e) => setName(e.currentTarget.value)} maxLength={80} required autoFocus />
        <Input label={emailRequired ? req("Email") : "Email"} required={emailRequired || undefined} type="email" autoComplete="email" value={email} onChange={(e) => setEmail(e.currentTarget.value)} maxLength={254} />
      </div>
      <div className="flex justify-end gap-2">
        <Button type="button" onClick={onDone}>
          Cancel
        </Button>
        <Button type="submit" variant="primary" loading={saving} disabled={!name.trim()}>
          Save
        </Button>
      </div>
    </form>
  );
}

function AccountMenu() {
  const me = useStore((s) => s.me);
  const [editing, setEditing] = useState(false);
  return (
    <>
      <EditProfileDialog open={editing} onOpenChange={setEditing} />
      <DropdownMenu>
        <DropdownMenu.Trigger
          render={
            <button
              type="button"
              className="flex h-9 min-w-0 flex-1 items-center gap-2.5 rounded-lg px-2 text-left text-base font-medium text-kumo-default hover:bg-kumo-tint focus-visible:ring-2 focus-visible:ring-kumo-brand focus-visible:outline-none"
              aria-label="Account menu"
            >
              <Avatar initials={me?.initials ?? "?"} />
              <span className="flex-1 truncate">{me?.name ?? "Account"}</span>
              <CaretUpIcon size={16} className="text-kumo-subtle" />
            </button>
          }
        />
        <DropdownMenu.Content side="top" align="start" className="w-60">
          <div className="flex items-center gap-2.5 px-2 py-2">
            <Avatar initials={me?.initials ?? "?"} />
            <div className="grid min-w-0 gap-0.5">
              <span className="truncate text-base text-kumo-default">{me ? me.email || me.name : "Not signed in"}</span>
              {me && (
                <span>
                  <Badge variant={me.role === "Admin" ? "info" : "secondary"}>{me.role}</Badge>
                </span>
              )}
            </div>
          </div>
          <DropdownMenu.Separator />
          <DropdownMenu.Item icon={<PencilSimpleIcon />} onClick={() => setEditing(true)}>
            Edit profile
          </DropdownMenu.Item>
          <DropdownMenu.Item icon={<KeyIcon />} onClick={() => navigate("/account/authentication")}>
            Authentication
          </DropdownMenu.Item>
          <DropdownMenu.Item icon={<SignOutIcon />} onClick={() => actions.signOut()}>
            Sign out
          </DropdownMenu.Item>
        </DropdownMenu.Content>
      </DropdownMenu>
    </>
  );
}

function AppSidebar() {
  const name = useStore(s => s.server.instance_name);
  const { path } = useLocation();
  const devices = useStore((s) => s.devices);
  const pinned = devices.filter((d) => d.pinned);
  const onSettings = path.startsWith("/settings");
  // The update check is the owner's. The server refuses it for members.
  const isOwner = useStore((s) => s.me?.role === "Admin");
  return (
    <Sidebar>
      <Sidebar.Header className="h-[58px] border-b border-kumo-line px-4">
        <a href="/devices" onClick={(e) => (e.preventDefault(), navigate("/devices"))} className="flex items-center gap-2.5 text-base font-semibold text-kumo-default">
          <BrandMark />
          {name ? name + CHANNEL_TAG : BRAND}
        </a>
      </Sidebar.Header>
      <Sidebar.Content>
        <div className="pb-[9px]">
          <SearchTrigger />
        </div>
        <Sidebar.Group>
          <Sidebar.Menu>
            {nav.map((n) => (
              <Sidebar.MenuButton key={n.href} href={n.href} icon={n.icon} active={n.match.some((m) => path === m || path.startsWith(m + "/"))}>
                {n.label}
              </Sidebar.MenuButton>
            ))}
          </Sidebar.Menu>
        </Sidebar.Group>
        {pinned.length > 0 && (
          <Sidebar.Group>
            <div className="pt-4 pb-1 pl-3 text-xs font-medium text-kumo-subtle">Pinned</div>
            <Sidebar.Menu>
              {pinned.map((d) => (
                <Sidebar.MenuButton key={d.id} href={`/devices/${d.id}`} icon={deviceIcon(d.type)} active={path === `/devices/${d.id}` || path === `/devices/${d.id}/settings`}>
                  {d.name}
                </Sidebar.MenuButton>
              ))}
            </Sidebar.Menu>
          </Sidebar.Group>
        )}
      </Sidebar.Content>
      <Sidebar.Footer className="border-t border-kumo-line">
        <div className="flex w-full items-center gap-1">
          <AccountMenu />
          <Tooltip
            content="Settings"
            render={
              <Button
                variant="ghost"
                shape="square"
                aria-label="Settings"
                aria-current={onSettings ? "page" : undefined}
                className={cx(onSettings && "bg-kumo-tint")}
                icon={<GearSixIcon />}
                onClick={() => navigate("/settings")}
              />
            }
          />
          {isOwner && <UpdateButton />}
        </div>
      </Sidebar.Footer>
    </Sidebar>
  );
}

export function AppShell({ crumbs, children }: { crumbs: Crumb[]; children: ReactNode }) {
  const title = crumbs[crumbs.length - 1]?.label;
  useEffect(() => {
    document.title = title ? `${title} | ${BRAND}` : BRAND;
  }, [title]);
  return (
    <Sidebar.Provider defaultOpen mobileBreakpoint={768} className="h-svh">
      <AppSidebar />
      <div className="flex h-svh min-w-0 flex-1 flex-col bg-kumo-canvas">
        <header className="flex h-[58px] shrink-0 items-center gap-2 border-b border-kumo-line px-4 md:px-8">
          <Sidebar.Trigger className="md:hidden" />
          <Breadcrumbs>
            {crumbs.map((c, i) => (
              <span key={i} className="contents">
                {i > 0 && <Breadcrumbs.Separator />}
                {c.href && i < crumbs.length - 1 ? <Breadcrumbs.Link href={c.href}>{c.label}</Breadcrumbs.Link> : <Breadcrumbs.Current>{c.label}</Breadcrumbs.Current>}
              </span>
            ))}
          </Breadcrumbs>
        </header>
        <main className="min-h-0 flex-1 overflow-y-auto">
          <div className="mx-auto grid w-full max-w-[1100px] grid-cols-[minmax(0,1fr)] gap-6 px-4 pt-6 pb-10 md:px-8">{children}</div>
        </main>
      </div>
    </Sidebar.Provider>
  );
}
