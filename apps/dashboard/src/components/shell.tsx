import { Keys } from "@remote/ui/keys";
import { BuildChannelBadge } from "./build-channel-badge";
import { forwardRef, useEffect, useState, type ComponentPropsWithoutRef, type ReactNode } from "react";
import { Breadcrumbs } from "@cloudflare/kumo/components/breadcrumbs";
import { Button } from "@cloudflare/kumo/components/button";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { Sidebar, useSidebar } from "@cloudflare/kumo/components/sidebar";
import { Tooltip } from "@cloudflare/kumo/components/tooltip";
import {
  CaretUpIcon,
  ClockCounterClockwiseIcon,
  DesktopIcon,
  GearSixIcon,
  MagnifyingGlassIcon,
  MonitorIcon,
  MonitorPlayIcon,
  SignOutIcon,
  UserGearIcon,
  UsersIcon,
} from "@phosphor-icons/react";
import { LinkProvider } from "@cloudflare/kumo/utils";
import { AppLink, navigate, useLocation } from "../lib/router";
import { actions, setState, useStore } from "../lib/store";
import { deviceIcon } from "../lib/icons";
import { Avatar, cx } from "./common";
import { AccessCountdown } from "./access-countdown";
import { RoleBadge } from "./role-badge";
import { UpdateButton } from "./update";
import { BRAND } from "../lib/brand";

export type Crumb = { label: string; href?: string };

// Kumo Breadcrumbs.Link sends its destination as `to`.
const BreadcrumbAnchor = forwardRef<HTMLAnchorElement, ComponentPropsWithoutRef<typeof AppLink>>(
  ({ to, href, ...props }, ref) => <AppLink ref={ref} {...props} href={href ?? to} />,
);

const SIDEBAR_KEY = "remote.sidebar";
/** This browser's choice for the sidebar: icons only, or open. Each browser keeps its own. */
const storedCollapsed = () => {
  try { return localStorage.getItem(SIDEBAR_KEY) === "collapsed"; } catch { return false; }
};
const keepCollapsed = (collapsed: boolean) => {
  try { localStorage.setItem(SIDEBAR_KEY, collapsed ? "collapsed" : "open"); } catch { /* Not kept: it opens the next time. */ }
};

/** True while the sidebar is shrunk to icons. Never on a phone, where it is a sheet that opens over the page. */
function useCollapsed() {
  const { state, isMobile } = useSidebar();
  return !isMobile && state === "collapsed";
}

/**
 * Content that keeps its open width while the sidebar's own width animates, so a label is clipped as it closes and
 * revealed as it opens, never squeezed or re-wrapped. 17px is the 8px of padding on both sides plus the 1px border,
 * which leaves the same width as a menu button.
 */
const FULL_WIDTH = "w-[calc(var(--sidebar-width)-17px)] shrink-0";

const nav = [
  { href: "/devices", label: "Devices", icon: DesktopIcon, match: ["/devices", "/connect", "/session"] },
  { href: "/sessions", label: "Sessions", icon: MonitorPlayIcon, match: ["/sessions"] },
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

function SearchTrigger({ collapsed }: { collapsed: boolean }) {
  const open = () => setState({ paletteOpen: true });
  if (collapsed) return (
    <Tooltip
      content="Search (Ctrl+K)"
      side="right"
      render={
        <button
          type="button"
          data-kumo-component="SearchTrigger"
          aria-label="Search"
          aria-keyshortcuts="Control+K"
          onClick={open}
          className="flex aspect-square w-full items-center justify-center rounded-lg bg-kumo-control text-kumo-subtle ring ring-kumo-line hover:bg-kumo-tint focus-visible:ring-2 focus-visible:ring-kumo-brand focus-visible:outline-none"
        >
          <MagnifyingGlassIcon size={16} />
        </button>
      }
    />
  );
  return (
    <button
      type="button"
      data-kumo-component="SearchTrigger"
      onClick={open}
      className={cx(FULL_WIDTH, "flex h-[34px] items-center gap-2.5 rounded-lg bg-kumo-control pr-1.5 pl-3 text-left text-base text-kumo-subtle ring ring-kumo-line hover:bg-kumo-tint focus-visible:ring-2 focus-visible:ring-kumo-brand focus-visible:outline-none")}
    >
      <MagnifyingGlassIcon size={16} />
      <span className="flex-1">Search</span>
      <Keys keys="Ctrl+K" />
    </button>
  );
}

function AccountMenu({ collapsed }: { collapsed: boolean }) {
  const me = useStore((s) => s.me);
  const trigger = (
    <button
      type="button"
      className={cx(
        "flex h-9 items-center rounded-lg text-left text-base font-medium text-kumo-default hover:bg-kumo-tint focus-visible:ring-2 focus-visible:ring-kumo-brand focus-visible:outline-none",
        collapsed ? "w-9 shrink-0 justify-center" : "min-w-0 flex-1 gap-2.5 px-2",
      )}
      aria-label="Account menu"
    >
      <Avatar initials={me?.initials ?? "?"} />
      {!collapsed && (
        <>
          <span className="flex-1 truncate">{me?.name ?? "Account"}</span>
          <CaretUpIcon size={14} className="text-kumo-subtle" />
        </>
      )}
    </button>
  );
  return (
    <DropdownMenu>
      <Tooltip content={me?.name ?? "Account"} side="right" disabled={!collapsed} render={<DropdownMenu.Trigger render={trigger} />} />
      <DropdownMenu.Content side={collapsed ? "right" : "top"} align={collapsed ? "end" : "start"} className="w-60">
        <div className="flex items-center gap-2.5 px-2 py-2">
          <Avatar initials={me?.initials ?? "?"} />
          <div className="grid min-w-0 gap-0.5">
            <span className="truncate text-base text-kumo-default">{me ? me.username || me.name : "Not signed in"}</span>
            {me && (
              <span className="flex flex-wrap items-center gap-1.5">
                <RoleBadge role={me.role} />
                <AccessCountdown expiresAt={me.expiresAt} />
              </span>
            )}
          </div>
        </div>
        <DropdownMenu.Separator />
        <DropdownMenu.Item icon={<UserGearIcon />} onClick={() => navigate("/account")}>
          Account settings
        </DropdownMenu.Item>
        <DropdownMenu.Item icon={<SignOutIcon />} onClick={() => actions.signOut()}>
          Sign out
        </DropdownMenu.Item>
      </DropdownMenu.Content>
    </DropdownMenu>
  );
}

/** A label that keeps its open width (see FULL_WIDTH) and is cut off with an ellipsis only when it is really too long. */
const Label = ({ children }: { children: ReactNode }) => <span className="block w-[calc(var(--sidebar-width)-5rem)] shrink-0 truncate">{children}</span>;

function AppSidebar() {
  const name = useStore(s => s.server.instance_name);
  const { path } = useLocation();
  const devices = useStore((s) => s.devices);
  const collapsed = useCollapsed();
  const pinned = devices.filter((d) => d.pinned);
  const onSettings = path.startsWith("/settings");
  const brand = name || BRAND;
  // The update check is the owner's. The server refuses it for members.
  return (
    <Sidebar>
      <Sidebar.Header className="h-[58px] border-b border-kumo-line px-4">
        <Tooltip
          content={brand}
          side="right"
          disabled={!collapsed}
          render={
            <a
              href="/devices"
              aria-label={collapsed ? brand : undefined}
              onClick={(e) => (e.preventDefault(), navigate("/devices"))}
              className={cx("flex items-center gap-2 rounded-md text-base font-semibold text-kumo-default focus-visible:ring-2 focus-visible:ring-kumo-brand focus-visible:outline-none", collapsed ? "shrink-0" : "w-[calc(var(--sidebar-width)-2rem)] min-w-0 shrink-0")}
            >
              <BrandMark />
              {!collapsed && (
                <>
                  <span className="truncate">{brand}</span>
                  <BuildChannelBadge />
                </>
              )}
            </a>
          }
        />
      </Sidebar.Header>
      <Sidebar.Content>
        <div className="pb-3">
          <SearchTrigger collapsed={collapsed} />
        </div>
        <Sidebar.Group>
          <Sidebar.Menu>
            {nav.map((n) => (
              <Sidebar.MenuButton key={n.href} href={n.href} icon={n.icon} tooltip={n.label} active={n.match.some((m) => path === m || path.startsWith(m + "/"))}>
                <Label>{n.label}</Label>
              </Sidebar.MenuButton>
            ))}
          </Sidebar.Menu>
        </Sidebar.Group>
        {pinned.length > 0 && (
          <Sidebar.Group>
            {collapsed ? <div className="mx-1 my-2 h-px bg-kumo-line" role="separator" /> : <div className="pt-5 pb-1.5 pl-3 text-xs font-medium text-kumo-subtle">Pinned</div>}
            <Sidebar.Menu>
              {pinned.map((d) => (
                <Sidebar.MenuButton key={d.id} href={`/devices/${d.id}`} icon={deviceIcon(d.type)} tooltip={d.name} active={path === `/devices/${d.id}` || path === `/devices/${d.id}/settings`}>
                  <Label>{d.name}</Label>
                </Sidebar.MenuButton>
              ))}
            </Sidebar.Menu>
          </Sidebar.Group>
        )}
      </Sidebar.Content>
      {/* Open: account, settings and updates in a row. Icons only: the same three, stacked. */}
      <Sidebar.Footer className="h-auto items-start border-t border-kumo-line">
        <div className={cx("flex items-center gap-1", collapsed ? "w-9 shrink-0 flex-col" : FULL_WIDTH)}>
          <AccountMenu collapsed={collapsed} />
          <Tooltip
            content="Settings"
            side={collapsed ? "right" : undefined}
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
          <UpdateButton tooltipSide={collapsed ? "right" : undefined} />
        </div>
      </Sidebar.Footer>
    </Sidebar>
  );
}

/** Opens and closes the sidebar: icons only on a desktop, the sheet on a phone. A button, so the keyboard reaches it. */
function SidebarToggle() {
  const { open, openMobile, isMobile } = useSidebar();
  const expanded = isMobile ? openMobile : open;
  return <Tooltip content={expanded ? "Collapse sidebar" : "Expand sidebar"} disabled={isMobile} render={<Sidebar.Trigger />} />;
}

export function AppShell({ crumbs, children }: { crumbs: Crumb[]; children: ReactNode }) {
  const name = useStore(s => s.server.instance_name);
  const endsAt = useStore(s => s.me?.expiresAt);
  const title = crumbs[crumbs.length - 1]?.label;
  const { path } = useLocation();
  // Settings pages read as one centred column. 864px is the 800px column plus the page padding.
  const narrow = /^\/(settings|account)$|^\/devices\/[^/]+\/settings$/.test(path);
  // Read once per page, so a page that opens in the remembered state doesn't animate into it.
  const [startOpen] = useState(() => !storedCollapsed());
  useEffect(() => {
    document.title = title ? `${title} | ${BRAND}` : BRAND;
  }, [title]);
  return (
    <Sidebar.Provider defaultOpen={startOpen} onOpenChange={(open) => keepCollapsed(!open)} mobileBreakpoint={768} className="h-svh">
      <AppSidebar />
      <div className="flex h-svh min-w-0 flex-1 flex-col bg-kumo-canvas">
        <header className="flex h-[58px] shrink-0 items-center gap-1 border-b border-kumo-line px-3">
          <SidebarToggle />
          <div className="flex min-w-0 items-center gap-2 md:hidden">
            <span className="truncate text-sm font-medium">{name || BRAND}</span>
            <BuildChannelBadge />
          </div>
          <LinkProvider component={BreadcrumbAnchor}>
            <Breadcrumbs className="[&_a]:rounded-sm [&_a:hover]:underline [&_a:focus-visible]:underline">
              {crumbs.map((c, i) => {
                const last = i === crumbs.length - 1;
                // A crumb that names no page links to the matching part of the address, so every segment is a real link.
                const href = c.href ?? (last ? path : "/" + path.split("/").filter(Boolean).slice(0, i + 1).join("/"));
                return (
                  <span key={i} className="contents">
                    {i > 0 && <Breadcrumbs.Separator />}
                    <span aria-current={last ? "page" : undefined} className={cx("flex min-w-0 items-center", last && "font-medium [&_a]:text-kumo-default")}>
                      <Breadcrumbs.Link href={href}>{c.label}</Breadcrumbs.Link>
                    </span>
                  </span>
                );
              })}
            </Breadcrumbs>
          </LinkProvider>
          {/* An account with an end date sees the countdown wherever it goes. The Owner never has one. */}
          {endsAt && <div className="ml-auto shrink-0"><AccessCountdown expiresAt={endsAt} /></div>}
        </header>
        <main className="min-h-0 flex-1 overflow-y-auto">
          <div className={cx("mx-auto grid w-full grid-cols-[minmax(0,1fr)] gap-6 px-4 pt-6 pb-10 md:px-8", narrow ? "max-w-[864px]" : "max-w-[1100px]")}>{children}</div>
        </main>
      </div>
    </Sidebar.Provider>
  );
}
