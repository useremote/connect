import { Keys } from "@remote/ui/keys";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { CommandPalette } from "@cloudflare/kumo/components/command-palette";
import {
  ClockCounterClockwiseIcon,
  GearSixIcon,
  MonitorPlayIcon,
  PlusIcon,
  UserGearIcon,
  UserPlusIcon,
  UsersIcon,
} from "@phosphor-icons/react";
import { navigate } from "../lib/router";
import { accessLabel, connectAccessFor, defaultConnectionAccess, isAdmin } from "../lib/access";
import { getState, openDialog, setState, useStore } from "../lib/store";
import { deviceIcon } from "../lib/icons";
import { connectModeUnavailable, startConnect } from "../pages/connect";

interface Item {
  id: string;
  title: string;
  hint: string;
  unavailable?: string;
  icon: ReactNode;
  run: () => void;
}
interface Group {
  id: string;
  label: string;
  items: Item[];
}

export function AppCommandPalette() {
  const open = useStore((s) => s.paletteOpen);
  const devices = useStore((s) => s.devices);
  const isOwner = useStore((s) => isAdmin(s.me));
  const preferredAccess = useStore((s) => defaultConnectionAccess(s.personal));
  const [search, setSearch] = useState("");

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setState({ paletteOpen: !getState().paletteOpen });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const groups = useMemo<Group[]>(() => {
    const Icon = (I: ReturnType<typeof deviceIcon>) => <I size={16} />;
    const all: Group[] = [
      {
        id: "devices",
        label: "Devices",
        // One entry per device, at the person's default connection access, and never more than this device gives them.
        items: devices.map((d) => {
          const access = connectAccessFor(preferredAccess, d.access);
          return {
            id: d.id,
            title: `Connect to ${d.name}`,
            hint: accessLabel[access],
            unavailable: connectModeUnavailable(d, access),
            icon: Icon(deviceIcon(d.type)),
            run: () => startConnect(d.id, access),
          };
        }),
      },
      {
        id: "pages",
        label: "Pages",
        items: [
          { id: "p-sessions", title: "Sessions", hint: "Page", icon: <MonitorPlayIcon size={16} />, run: () => navigate("/sessions") },
          { id: "p-users", title: "Users", hint: "Page", icon: <UsersIcon size={16} />, run: () => navigate("/users") },
          { id: "p-history", title: "History", hint: "Page", icon: <ClockCounterClockwiseIcon size={16} />, run: () => navigate("/history") },
          { id: "p-settings", title: "Settings", hint: "Page", icon: <GearSixIcon size={16} />, run: () => navigate("/settings") },
          { id: "p-auth", title: "Account settings", hint: "Page", icon: <UserGearIcon size={16} />, run: () => navigate("/account") },
        ],
      },
      {
        id: "actions",
        label: "Actions",
        items: [
          ...(isOwner ? [{ id: "a-add", title: "Add device", hint: "Action", icon: <PlusIcon size={16} />, run: () => openDialog("add-device") }] : []),
          ...(isOwner ? [{ id: "a-invite", title: "Invite user", hint: "Action", icon: <UserPlusIcon size={16} />, run: () => openDialog("invite") }] : []),
        ],
      },
    ];
    const q = search.trim().toLowerCase();
    if (!q) return all;
    return all.map((g) => ({ ...g, items: g.items.filter((i) => i.title.toLowerCase().includes(q) || i.hint.toLowerCase().includes(q)) })).filter((g) => g.items.length);
  }, [devices, search, isOwner, preferredAccess]);

  const close = () => {
    setState({ paletteOpen: false });
    setSearch("");
  };
  const select = (item: Item) => {
    if (item.unavailable) return;
    close();
    item.run();
  };

  return (
    <CommandPalette.Root
      open={open}
      onOpenChange={(o) => (o ? setState({ paletteOpen: true }) : close())}
      items={groups}
      value={search}
      onValueChange={setSearch}
      itemToStringValue={(g: Group) => g.label}
      getSelectableItems={(gs: Group[]) => gs.flatMap((g) => g.items)}
      onSelect={(item: Item) => select(item)}
    >
      <CommandPalette.Input placeholder="Search devices, pages and actions" autoComplete="off" spellCheck={false} />
      <CommandPalette.List>
        <CommandPalette.Results>
          {(group: Group) => (
            <CommandPalette.Group key={group.id} items={group.items}>
              <CommandPalette.GroupLabel>{group.label}</CommandPalette.GroupLabel>
              <CommandPalette.Items>
                {(item: Item) => {
                  const label = (
                    <span className="flex w-full items-center gap-3">
                      <span className="text-kumo-subtle">{item.icon}</span>
                      <span className="grid flex-1 gap-0.5">
                        <span>{item.title}</span>
                        {item.unavailable && <span className="text-sm">{item.unavailable}</span>}
                      </span>
                      <span className="shrink-0 text-sm text-kumo-subtle">{item.hint}</span>
                    </span>
                  );
                  return (
                    <CommandPalette.Item key={item.id} value={item} disabled={!!item.unavailable} onClick={() => select(item)}>
                      {label}
                    </CommandPalette.Item>
                  );
                }}
              </CommandPalette.Items>
            </CommandPalette.Group>
          )}
        </CommandPalette.Results>
        <CommandPalette.Empty>Nothing matches “{search}”.</CommandPalette.Empty>
      </CommandPalette.List>
      <CommandPalette.Footer>
        <span className="flex items-center gap-2">
          <Keys keys={["↑", "↓"]} />
          <span>Move</span>
        </span>
        <span className="flex items-center gap-2">
          <Keys keys="Enter" />
          <span>Open</span>
        </span>
        <span className="flex items-center gap-2">
          <Keys keys="Esc" />
          <span>Close</span>
        </span>
      </CommandPalette.Footer>
    </CommandPalette.Root>
  );
}
