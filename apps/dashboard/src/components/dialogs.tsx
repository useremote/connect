import { Switch } from "@cloudflare/kumo/components/switch";
import { Banner } from "@cloudflare/kumo/components/banner";
import { useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { Input } from "@cloudflare/kumo/components/input";
import { InputGroup } from "@cloudflare/kumo/components/input-group";
import { Select } from "@cloudflare/kumo/components/select";
import { Tooltip } from "@cloudflare/kumo/components/tooltip";
import {
  CheckIcon,
  EnvelopeSimpleIcon,
  DotsThreeVerticalIcon,
  FolderIcon,
  LinkIcon,
  TerminalWindowIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type { Access, Device, DeviceType } from "../lib/types";
import { navigate } from "../lib/router";
import { actions, toasts, closeDialog, deviceById, openDialog, useStore } from "../lib/store";
import { deviceIcons } from "../lib/icons";
import { ConfirmDialog, cx, req } from "./common";
import { DevicePowerDialog, DevicePowerItems } from "./device-power";
import { DeviceWakeDialog } from "./device-wake";
import { StepUpDialog } from "./confirm-identity";
import { backend, type PairingPreview } from "../lib/backend";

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

/**
 * A disabled menu item. Kumo sets pointer-events: none on disabled items, so the tooltip hangs off a wrapper
 * that still receives hover. Arrow keys skip disabled items, so keyboard users never land on them.
 */
function NotAvailableItem({ icon, label }: { icon: React.ReactElement; label: string }) {
  return (
    <Tooltip side="left" content={NOT_AVAILABLE} render={<div className="rounded-md" />}>
      <DropdownMenu.Item icon={icon} disabled>
        {label}
      </DropdownMenu.Item>
    </Tooltip>
  );
}

// ---------- the More menu used in rows and the device header ----------

export function DeviceMenu({ device, trigger = "ghost" }: { device: Device; trigger?: "ghost" | "secondary" }) {
  const owner = useStore(s => s.me?.role === "Admin");
  if (!owner) return null;
  return (
    <DropdownMenu>
      <DropdownMenu.Trigger render={<Button variant={trigger} shape="square" aria-label={`More actions for ${device.name}`} icon={<DotsThreeVerticalIcon weight="bold" />} />} />
      <DropdownMenu.Content align="end" className="w-56">
        {/* The terminal page says whether this computer allows it now (server/terminal.ts). */}
        <DropdownMenu.Item icon={<TerminalWindowIcon />} onClick={() => navigate(`/devices/${device.id}/terminal`)}>
          Open terminal
        </DropdownMenu.Item>
        <NotAvailableItem icon={<FolderIcon />} label="Transfer files" />
        <DropdownMenu.Separator />
        <DevicePowerItems device={device} />
        <DropdownMenu.Separator />
        <DropdownMenu.Item icon={<TrashIcon />} variant="danger" onClick={() => openDialog("remove", { deviceId: device.id })}>
          Remove device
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
        title="Remove device?"
        description="The device leaves this server and any active session ends. You can pair it again later."
        confirm="Remove device"
        onConfirm={() => {
          if (!xd) return;
          if (window.location.pathname.startsWith(`/devices/${xd.id}`)) navigate("/devices");
          actions.removeDevice(xd.id);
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
  useLayoutEffect(() => {
    if (d.open) {
      setCode("");
      setError("");
      setPreview(null);
    }
  }, [d.open]);
  return (
    <Dialog.Root open={d.open} onOpenChange={d.onOpenChange}>
      <Dialog size="lg" className="grid gap-6 p-8">
        <DialogHeader title="Add device" description="Select Pair in the Remote app on the computer, then enter its code." />
        <div className="grid gap-2">
          <p className="text-base text-kumo-subtle">Copy the setup string or open the downloaded setup file in Remote. Confirm the address before pairing.</p>
          <Input label="Dashboard setup" readOnly value={"remote-setup:" + location.origin} onFocus={e => e.currentTarget.select()} />
          <div className="flex flex-wrap gap-2">
            <Button onClick={() => void navigator.clipboard.writeText("remote-setup:" + location.origin).then(
              () => toasts.add({ title: "Setup copied", timeout: 5000 }),
              () => toasts.add({ title: "Select and copy the setup text manually", timeout: 5000 })
            )}>Copy setup</Button>
            <Button onClick={() => {
              const link = document.createElement("a");
              link.href = URL.createObjectURL(new Blob(["remote-setup:" + location.origin], { type: "text/plain" }));
              link.download = "dashboard.remote-setup";
              link.click();
              setTimeout(() => URL.revokeObjectURL(link.href), 1000);
            }}>Download setup</Button>
          </div>
        </div>
        <form
          id="add-device"
          className="grid gap-4"
          onSubmit={async (e) => {
            e.preventDefault();
            if (busy) return;
            setBusy(true);
            setError("");
            if (!preview) {
              try {
                setPreview(await backend.previewDevice(code.trim()));
              } catch (failure) {
                setError(failure instanceof Error ? failure.message : "Couldn't check that code.");
              }
              setBusy(false);
              return;
            }
            const ok = await actions.addDevice(code.trim());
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
                description="Pairing lets this computer connect to your dashboard and receive your keystrokes when you control it. Never enter a code someone sent you or read out to you. If you don't recognize the address, cancel."
              />
            </div>
          )}
        </form>
        <Actions>
          <Button onClick={closeDialog}>Cancel</Button>
          <Button variant="primary" type="submit" form="add-device" loading={busy}>
            {preview ? "Pair device" : "Continue"}
          </Button>
        </Actions>
      </Dialog>
    </Dialog.Root>
  );
}

const accessChoices: Record<Access, string> = { full: "Full Access", user: "User Access", view: "View Only" };

const MAX_HOURS = 8760;

function InviteDialog() {
  const d = useDialog("invite");
  const isOwner = useStore((s) => s.me?.role === "Admin");
  const devices = useStore((s) => s.devices);
  const [email, setEmail] = useState("");
  const [deviceId, setDeviceId] = useState("");
  const [access, setAccess] = useState<Access | null>(null);
  const [hours, setHours] = useState("");
  const [busy, setBusy] = useState(false);
  const [invite, setInvite] = useState<{ url: string } | null>(null);
  const [copied, setCopied] = useState(false);
  useLayoutEffect(() => {
    if (d.open) {
      setEmail("");
      setDeviceId(d.payload.deviceId || devices[0]?.id || "");
      setAccess(null);
      setHours("");
      setInvite(null);
      setCopied(false);
    }
  }, [d.open]);

  const trimmed = hours.trim();
  const hoursValue = trimmed === "" ? undefined : Number(trimmed);
  const hoursBad = hoursValue !== undefined && (!Number.isInteger(hoursValue) || hoursValue < 1 || hoursValue > MAX_HOURS);
  const ready = !!deviceId && !!access && !!email.trim() && !hoursBad;

  const create = async () => {
    if (!access || !ready || busy) return;
    setBusy(true);
    const result = await actions.inviteUser({ email: email.trim(), deviceId, access, hours: hoursValue, delivery: "copy" });
    setBusy(false);
    if (result?.url) setInvite({ url: result.url });
  };

  return (
    <Dialog.Root open={d.open && isOwner} onOpenChange={d.onOpenChange}>
      <Dialog size="lg" className="grid max-h-[calc(100dvh-2rem)] gap-6 overflow-y-auto p-6 sm:p-8">
        {invite ? (
          <>
            <DialogHeader
              title="Invite link ready"
              description={"Share this link with " + email.trim() + ". It expires in 7 days. Approve the request in Users after they sign in. Email delivery is disabled."}
            />
            <div className="flex items-center gap-2">
              <Input aria-label="Invite link" value={invite.url} readOnly className="min-w-0 flex-1" onFocus={(e) => e.currentTarget.select()} />
              <Button
                icon={copied ? <CheckIcon /> : <LinkIcon />}
                onClick={() => {
                  void navigator.clipboard.writeText(invite.url).then(() => setCopied(true),
                    () => toasts.add({ title: "Select and copy the link manually", timeout: 5000 }));
                }}
              >
                {copied ? "Copied" : "Copy link"}
              </Button>
            </div>
            <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
              <Button icon={<EnvelopeSimpleIcon />} disabled>Send email</Button>
              <Button variant="primary" onClick={closeDialog}>
                Done
              </Button>
            </div>
          </>
        ) : (
          <>
            <DialogHeader title="Invite user" description="Create a link for one device. Recipients sign in before they get access." />
            <form
              id="invite"
              className="grid gap-4"
              onSubmit={(e) => {
                e.preventDefault();
                void create();
              }}
            >
              <Select
                className="w-full min-w-0"
                label={req("Access")}
                placeholder="Choose access"
                value={access}
                onValueChange={(v) => setAccess(v as Access)}
                items={accessChoices}
              />
              <Input label={req("Email")} type="email" placeholder="name@example.com" value={email}
                onChange={(e) => setEmail(e.currentTarget.value)} required maxLength={254} autoComplete="off" />
              <InputGroup
                label="Access duration"
                description="Leave empty for no expiration. The link itself always expires after 7 days."
                error={hoursBad ? { message: `Enter a whole number of hours from 1 to ${MAX_HOURS}.`, match: true } : undefined}
              >
                <InputGroup.Input
                  inputMode="numeric"
                  pattern="[0-9]*"
                  autoComplete="off"
                  placeholder="No expiration"
                  value={hours}
                  onChange={(e) => setHours(e.currentTarget.value)}
                />
                <InputGroup.Addon align="end">hours</InputGroup.Addon>
              </InputGroup>
              <Select
                className="w-full min-w-0"
                label={req("Device")}
                value={deviceId}
                disabled={devices.length === 0}
                onValueChange={(v) => setDeviceId(v as string)}
                items={Object.fromEntries(devices.map((x) => [x.id, x.name]))}
                description={devices.length === 0 ? "Add a device first." : undefined}
              />
            </form>
            <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
              <Button onClick={closeDialog}>Cancel</Button>
              <Button variant="primary" type="submit" form="invite" disabled={!ready} loading={busy}>
                Create invite
              </Button>
            </div>
          </>
        )}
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
