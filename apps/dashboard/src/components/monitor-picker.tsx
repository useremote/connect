import { useEffect, useMemo, useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { MonitorIcon, PlusIcon, TrashIcon } from "@phosphor-icons/react";
import type { ViewDisplay } from "@remote/shared/displays";
import { selectDisplay, editDisplays } from "../lib/stream";
import { groupDisplays, toViewDisplays } from "../lib/monitor-displays";
import { isOwnerAccount } from "../lib/owner";
import { toasts, useStore } from "../lib/store";
import type { Health } from "../lib/types";

export function MonitorPicker({ id, selected, reason, offer }: {
  id: string; selected: number; reason: string; offer?: Health["virtualDisplay"];
}) {
  const me = useStore(s => s.me);
  const list = useStore(s => s.devices.find(d => d.id === id)?.displays);
  const displays = useMemo(() => toViewDisplays(list), [list]);
  const [armed, setArmed] = useState<string>();
  const [changing, setChanging] = useState(false);
  const { physical, virtual } = groupDisplays(displays);
  const screens = offer?.screens ?? [];
  // Only the owner adds or removes a virtual display (the dashboard and the host check it again), and only while the
  // stream may change displays. Everyone else is not offered the controls at all; the owner sees why they are off.
  const mayManage = isOwnerAccount(me) && !!offer;
  const disabled = reason || (changing ? "Changing displays." : "");
  const manageReason = disabled || offer?.reason || (!offer?.screens ? "This host does not offer virtual displays." :
    offer.state === "unavailable" ? "Virtual displays unavailable." : "");
  const apply = (change: "add" | { remove: number }) => {
    editDisplays(id, change);
    setChanging(true);
    window.setTimeout(() => setChanging(false), 2200);
  };
  const full = screens.length >= 64;
  const rowFor = (d: ViewDisplay) => {
    const screen = screens.find(s => s.stream === Number(d.id));
    const only = screens.length < 2;
    const removeReason = manageReason || (only ? "Keep one display active." : "");
    const confirming = armed === d.id;
    const clear = () => { if (confirming) setArmed(undefined); };
    const remove = () => {
      if (!screen || removeReason) return;
      if (confirming) {
        setArmed(undefined);
        apply({ remove: screen.id });
      } else {
        setArmed(d.id);
      }
    };
    const showDelete = d.virtual && mayManage && !!screen;
    return (
      <DropdownMenu.Item key={d.id} selected={Number(d.id) === selected} disabled={!!disabled}
        aria-keyshortcuts={showDelete && !removeReason ? "Delete" : undefined}
        onClick={() => selectDisplay(id, d.id)}
        onPointerLeave={e => { if (e.pointerType !== "touch") clear(); }}
        onBlur={e => { if (!e.currentTarget.contains(e.relatedTarget)) clear(); }}
        onKeyDown={e => {
          if (showDelete && e.key === "Delete" && !e.repeat) { e.preventDefault(); remove(); }
        }}>
        <span className="flex w-full items-center gap-2">
          <span className="min-w-0 flex-1 truncate">{d.label}</span>
          {showDelete && <Button variant="ghost" size="xs" shape="square" aria-label={confirming ? `Click again to delete ${d.label}` : `Delete ${d.label}`}
            title={removeReason || (confirming ? "Click again to delete" : `Delete ${d.label}`)}
            disabled={!!removeReason} tabIndex={-1}
            icon={<TrashIcon weight={confirming ? "fill" : "regular"} className={confirming ? "text-kumo-danger" : undefined} />}
            onPointerLeave={e => { if (e.pointerType !== "touch") clear(); }}
            onPointerDown={e => e.stopPropagation()}
            onClick={e => { e.stopPropagation(); e.preventDefault(); remove(); }} />}
        </span>
      </DropdownMenu.Item>
    );
  };
  useEffect(() => {
    if (offer?.error) toasts.add({ title: offer.error, timeout: 6000 });
  }, [offer?.error]);
  useEffect(() => {
    if (armed === undefined) return;
    const timeout = window.setTimeout(() => setArmed(undefined), 3000);
    return () => window.clearTimeout(timeout);
  }, [armed]);
  return (
    <DropdownMenu onOpenChange={open => { if (!open) setArmed(undefined); }}>
      <DropdownMenu.Trigger render={<Button variant="ghost" shape="square" aria-label="Select monitor" icon={<MonitorIcon />} />} />
      <DropdownMenu.Content align="end" className="max-h-[75svh] w-72 overflow-y-auto">
        <DropdownMenu.Group>
          <DropdownMenu.Label>Monitors</DropdownMenu.Label>
          {displays.length > 1 && physical.length > 0 &&
            <DropdownMenu.Item selected={selected === -1} disabled={!!disabled} onClick={() => selectDisplay(id, "-1")}>Primary monitor</DropdownMenu.Item>}
          {physical.map(rowFor)}
        </DropdownMenu.Group>
        {virtual.length > 0 && <>
          <DropdownMenu.Separator />
          <DropdownMenu.Group>
            <DropdownMenu.Label>Virtual displays</DropdownMenu.Label>
            {virtual.map(rowFor)}
          </DropdownMenu.Group>
        </>}
        {mayManage && <DropdownMenu.Separator />}
        {mayManage && <DropdownMenu.Item icon={<PlusIcon />} disabled={!!manageReason || full} onClick={() => apply("add")}>Add virtual display</DropdownMenu.Item>}
        {mayManage && (manageReason || full) && <div className="px-3 py-1 text-sm text-kumo-subtle">{manageReason || "Host display limit reached."}</div>}
        {offer?.error && <div role="alert" className="px-3 py-1 text-sm text-kumo-danger">{offer.error}</div>}
      </DropdownMenu.Content>
    </DropdownMenu>
  );
}
