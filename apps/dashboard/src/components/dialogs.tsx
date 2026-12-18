import { Switch } from "@cloudflare/kumo/components/switch";
import { Banner } from "@cloudflare/kumo/components/banner";
import { useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { Input } from "@cloudflare/kumo/components/input";
import { Tooltip } from "@cloudflare/kumo/components/tooltip";
import {
  DotsThreeIcon,
  FolderIcon,
  TerminalWindowIcon,
  GearIcon,
} from "@phosphor-icons/react";
import { isAdmin } from "../lib/access";
import type { Device, DeviceType } from "../lib/types";
import { navigate } from "../lib/router";
import { actions, closeDialog, deviceById, useStore } from "../lib/store";
import { deviceIcons } from "../lib/icons";
import { ConfirmDialog, cx, req } from "./common";
import { DevicePowerDialog, DevicePowerItems } from "./device-power";
import { DeviceWakeDialog } from "./device-wake";
import { StepUpDialog } from "./confirm-identity";
import { backend, type PairingPreview } from "../lib/backend";
import { PairingSetupProgress } from "./pairing-setup";
import { InviteDialog } from "./invite-dialog";

// ---------- features Remote doesn't have yet ----------

const NOT_AVAILABLE = "Not available yet in Remote.";

/**
 * A control that does nothing yet. It is disabled and says why on hover and keyboard focus.
 * Disabled elements fire no pointer events, so the tooltip hangs off a focusable wrapper.
 */
export function NotAvailable({ children, reason = NOT_AVAILABLE }: { children: React.ReactNode; reason?: string }) {
  return (
    <Tooltip content={reason} render={<span tabIndex={0} className="inline-flex rounded-md focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-kumo-brand" />}>
      {children}
    </Tooltip>
  );
}

// ---------- the More menu used in rows and the device header ----------

export function DeviceMenu({ device, trigger = "ghost" }: { device: Device; trigger?: "ghost" | "secondary" }) {
  const owner = useStore(s => isAdmin(s.me));
  if (!owner) return null;
  return (
    <DropdownMenu>
      <DropdownMenu.Trigger render={<Button variant={trigger} shape="square" aria-label={`More actions for ${device.name}`} icon={<DotsThreeIcon />} />} />
      <DropdownMenu.Content align="end" className="w-56">
        {/* The terminal page says whether this computer allows it now (server/terminal.ts). */}
        <DropdownMenu.Item icon={<TerminalWindowIcon />} onClick={() => navigate(`/devices/${device.id}/terminal`)}>
          Terminal
        </DropdownMenu.Item>
        <DropdownMenu.Item icon={<FolderIcon />} disabled={device.policy?.privacy.files === false} onClick={() => navigate(`/devices/${device.id}/files`)}>
          {device.policy?.privacy.files === false ? "Files (turned off for this computer)" : "Files"}
        </DropdownMenu.Item>
        <DropdownMenu.Separator />
        <DevicePowerItems device={device} />
        <DropdownMenu.Separator />
        <DropdownMenu.Item icon={<GearIcon />} onClick={() => navigate(`/devices/${device.id}/settings`)}>
          Computer settings
        </DropdownMenu.Item>
      </DropdownMenu.Content>
    </DropdownMenu>
  );
}

// ---------- dialog host ----------

function useDialog(kind: string) {
  const dialog = useStore((s) => s.dialog);
  const open = dialog.kind === kind;
  return { open, payload: dialog.payload, onOpenChange: (o: boolean) => !o && closeDialog() };
}

function DialogHeader({ title, description }: { title: string; description?: string }) {
  return (
    <div className="grid gap-1.5">
      <Dialog.Title className="text-lg font-semibold">{title}</Dialog.Title>
      {description && <Dialog.Description className="text-base text-kumo-subtle">{description}</Dialog.Description>}
    </div>
  );
}

function Actions({ children }: { children: React.ReactNode }) {
  return <div className="flex justify-end gap-2">{children}</div>;
}

function DeviceConfirms() {
  const devices = useStore((s) => s.devices);
  const remove = useDialog("remove");
  const xd = devices.find((d) => d.id === remove.payload.deviceId) ?? deviceById(remove.payload.deviceId);

  return (
    <>
      <ConfirmDialog
        {...remove}
        title={xd ? `Remove ${xd.name}?` : "Remove computer?"}
        description="Any active session ends. To use this computer again, add it from Remote Host."
        confirm="Remove computer"
        onConfirm={() => {
          if (!xd) return;
          return actions.removeDevice(xd.id).then(ok => {
            if (ok && window.location.pathname.startsWith(`/devices/${xd.id}`)) navigate("/devices");
          });
        }}
      />
    </>
  );
}

// ---------- edit device ----------

function EditDeviceDialog() {
  const d = useDialog("edit-device");
  const device = useStore((s) => s.devices.find((x) => x.id === d.payload.deviceId));
  const [name, setName] = useState("");
  const [group, setGroup] = useState("");
  const [notes, setNotes] = useState("");
  const [notify, setNotify] = useState(false);
  const [type, setType] = useState<DeviceType>("desktop");
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  useLayoutEffect(() => {
    if (d.open && device) {
      setName(device.name);
      setGroup(device.organization?.group ?? "");
      setNotes(device.organization?.notes ?? "");
      setNotify(device.organization?.notify ?? false);
      setType(device.type);
    }
  }, [d.open]);

  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const i = deviceIcons.findIndex((x) => x.type === type);
    const step = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: 5, ArrowUp: -5 }[e.key];
    if (!step) return;
    e.preventDefault();
    const next = (i + step + deviceIcons.length) % deviceIcons.length;
    setType(deviceIcons[next].type);
    refs.current[next]?.focus();
  };

  return (
    <Dialog.Root open={d.open} onOpenChange={d.onOpenChange}>
      <Dialog size="lg" className="grid max-h-[calc(100dvh-2rem)] gap-6 overflow-y-auto p-6 sm:p-8">
        <DialogHeader title="Edit device" />
        <form
          id="edit-device"
          className="grid gap-5"
          onSubmit={async (e) => {
            e.preventDefault();
            if (device && (await actions.editDevice(device.id, name, type, { group: group.trim(), notes: notes.trim(), notify }))) closeDialog();
          }}
        >
          <Input label={req("Name")} value={name} onChange={(e) => setName(e.currentTarget.value)} required maxLength={60} />
          <Input label="Group" value={group} onChange={e => setGroup(e.currentTarget.value)} maxLength={50} />
          <Input label="Private notes" value={notes} onChange={e => setNotes(e.currentTarget.value)} maxLength={500} />
          <div className="flex items-center justify-between gap-3 text-base">
            <span id="availability-label">Show online and offline alerts while viewing the dashboard</span>
            <Switch aria-labelledby="availability-label" checked={notify} onCheckedChange={setNotify} />
          </div>
          <div className="grid gap-1.5">
            <span id="icon-label" className="text-base font-medium text-kumo-default">
              Icon
            </span>
            <div role="radiogroup" aria-labelledby="icon-label" className="grid grid-cols-5 gap-2" onKeyDown={onKey}>
              {deviceIcons.map((opt, i) => {
                const selected = opt.type === type;
                const I = opt.icon;
                return (
                  <button
                    key={opt.type}
                    ref={(el) => {
                      refs.current[i] = el;
                    }}
                    type="button"
                    role="radio"
                    aria-checked={selected}
                    tabIndex={selected ? 0 : -1}
                    onClick={() => setType(opt.type)}
                    className={cx(
                      "flex flex-col items-center gap-1.5 rounded-lg px-1 pt-3 pb-2.5 text-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-kumo-brand",
                      selected ? "bg-kumo-tint text-kumo-default ring-2 ring-kumo-brand" : "bg-kumo-base text-kumo-subtle ring ring-kumo-line hover:bg-kumo-tint",
                    )}
                  >
                    <I size={20} className="text-kumo-default" />
                    {opt.label}
                  </button>
                );
              })}
            </div>
          </div>
        </form>
        <Actions>
          <Button onClick={closeDialog}>Cancel</Button>
          <Button variant="primary" type="submit" form="edit-device">
            Save
          </Button>
        </Actions>
      </Dialog>
    </Dialog.Root>
  );
}

// ---------- add device, invite, revoke, disconnect ----------

function AddDeviceDialog() {
  const d = useDialog("add-device");
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  // Pairing has two steps: the code shows which computer is waiting and where it connected from, then the owner pairs it.
  const [preview, setPreview] = useState<PairingPreview | null>(null);
  const fallback = useRef<HTMLDetailsElement>(null);
  const round = useRef(0);
  useLayoutEffect(() => {
    round.current++;
    if (!d.open) return;
    setCode("");
    setBusy(false);
    setError("");
    setPreview(null);
    if (fallback.current) fallback.current.open = false;
  }, [d.open]);
  return (
    <Dialog.Root open={d.open} onOpenChange={d.onOpenChange}>
      <Dialog size="lg" className="grid max-h-[calc(100dvh-2rem)] gap-5 overflow-y-auto p-5 sm:p-8">
        <DialogHeader title="Add device" description="Install Remote Host on the computer you want to reach before pairing it." />
        <PairingSetupProgress open={d.open} onClose={closeDialog} />
        <details ref={fallback} className="border-t border-kumo-line pt-4">
          <summary className="cursor-pointer text-base font-medium">My computer is showing a code</summary>
          <p className="mt-2 text-base text-kumo-subtle">If Remote Host already found this dashboard, enter the code it shows.</p>
          <form
            id="add-device"
            className="mt-3 grid gap-4"
            onSubmit={async (e) => {
              e.preventDefault();
              if (busy) return;
              setBusy(true);
              setError("");
              const mine = round.current;
              if (!preview) {
                try {
                  const result = await backend.previewDevice(code.trim());
                  if (round.current === mine) setPreview(result);
                } catch (failure) {
                  if (round.current === mine) setError(failure instanceof Error ? failure.message : "Couldn't check that code.");
                }
                if (round.current === mine) setBusy(false);
                return;
              }
              const ok = await actions.addDevice(code.trim());
              if (round.current !== mine) return;
              setBusy(false);
              if (ok) closeDialog();
            }}
          >
            <Input
              label={req("Pairing code")}
              placeholder="XXXXX-XXXXX"
              value={code}
              onChange={(e) => {
                setCode(e.currentTarget.value.toUpperCase());
                setPreview(null);
                setError("");
              }}
              autoComplete="off"
              autoCapitalize="characters"
              spellCheck={false}
              maxLength={13}
              disabled={busy}
              required
            />
            {error && <p role="alert" className="text-sm text-kumo-danger">{error}</p>}
            {preview && (
              <div className="grid gap-3" aria-live="polite">
                <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1 text-base">
                  <dt className="text-kumo-subtle">Computer</dt>
                  <dd className="truncate font-medium">{preview.name}</dd>
                  <dt className="text-kumo-subtle">Connected from</dt>
                  <dd className="font-mono break-all" data-testid="pairing-ip">
                    {preview.ip}{preview.sameAddress ? <span className="font-sans text-kumo-subtle"> (same address as this browser)</span>
                      : preview.sameNetwork && <span className="font-sans text-kumo-subtle"> (same network as this browser)</span>}
                  </dd>
                </dl>
                <Banner
                  variant="alert"
                  size="sm"
                  title="Only pair a code from your own computer"
                  description="Pairing lets this computer connect to your dashboard and receive your keystrokes when you control it. Never enter a code someone sent you or read out to you. If you don't recognize the address, close this dialog."
                />
              </div>
            )}
            <Button className="justify-self-start" variant="primary" type="submit" loading={busy}>
              {preview ? "Pair device" : "Check the computer's code"}
            </Button>
          </form>
        </details>
        <Actions><Button onClick={closeDialog}>Close</Button></Actions>
      </Dialog>
    </Dialog.Root>
  );
}

function SimpleConfirms() {
  const disconnect = useDialog("disconnect");
  const sessions = useStore((s) => s.sessions);
  const devices = useStore((s) => s.devices);
  const ses = sessions.find((s) => s.id === disconnect.payload.sessionId);
  const dev = devices.find((x) => x.id === ses?.deviceId);
  return (
    <>
      <ConfirmDialog
        {...disconnect}
        title={ses?.pending ? `Deny ${ses.user}'s connection request?` : `Disconnect ${ses?.user ?? "this session"}?`}
        description={ses?.pending
          ? `${ses.user} will need a new approval to connect to ${dev?.name ?? "the device"}.`
          : `Their session on ${dev?.name ?? "the device"} ends right away. They can connect again if they still have access.`}
        confirm={ses?.pending ? "Deny request" : "Disconnect"}
        onConfirm={() => actions.disconnect(disconnect.payload.sessionId)}
      />
    </>
  );
}

export function GlobalDialogs() {
  return (
    <>
      <DevicePowerDialog />
      <DeviceWakeDialog />
      <DeviceConfirms />
      <EditDeviceDialog />
      <AddDeviceDialog />
      <StepUpDialog />
      <InviteDialog />
      <SimpleConfirms />
    </>
  );
}
