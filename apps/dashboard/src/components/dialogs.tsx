import { Switch } from "@cloudflare/kumo/components/switch";
import { Banner } from "@cloudflare/kumo/components/banner";
import { useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Checkbox } from "@cloudflare/kumo/components/checkbox";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { Input } from "@cloudflare/kumo/components/input";
import { InputGroup } from "@cloudflare/kumo/components/input-group";
import { Select } from "@cloudflare/kumo/components/select";
import { Tooltip } from "@cloudflare/kumo/components/tooltip";
import {
  CaretDownIcon,
  CheckIcon,
  DotsThreeIcon,
  FolderIcon,
  LinkIcon,
  ArrowSquareOutIcon,
  TerminalWindowIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import { isAdmin, isOwner as isOwnerRole, userAccessLabel } from "../lib/access";
import type { Device, DeviceType } from "../lib/types";
import { navigate } from "../lib/router";
import { actions, toasts, closeDialog, deviceById, openDialog, useStore } from "../lib/store";
import { deviceIcons } from "../lib/icons";
import { ConfirmDialog, CopyButton, CopyableValue, cx, req } from "./common";
import { DevicePowerDialog, DevicePowerItems } from "./device-power";
import { DeviceWakeDialog } from "./device-wake";
import { StepUpDialog } from "./confirm-identity";
import { backend, type PairingPreview, type PairingSetup } from "../lib/backend";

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
          Open terminal
        </DropdownMenu.Item>
        <DropdownMenu.Item icon={<FolderIcon />} disabled={device.policy?.privacy.files === false} onClick={() => navigate(`/devices/${device.id}/files`)}>
          {device.policy?.privacy.files === false ? "Transfer files. Off for this device" : "Transfer files"}
        </DropdownMenu.Item>
        <DropdownMenu.Separator />
        <DevicePowerItems device={device} />
        <DropdownMenu.Separator />
        <DropdownMenu.Item icon={<TrashIcon />} variant="danger" onClick={() => openDialog("remove", { deviceId: device.id })}>
          Delete device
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
        title="Delete device?"
        description="The device leaves this server and any active session ends."
        confirm="Delete device"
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
  // The code for Remote Host carries this dashboard's address. Closing the dialog withdraws it; `round` drops
  // answers that arrive after that.
  const [setup, setSetup] = useState<PairingSetup | null>(null);
  const [setupError, setSetupError] = useState("");
  const round = useRef(0);
  const getSetup = async () => {
    const mine = ++round.current;
    setSetup(null);
    setSetupError("");
    try {
      const next = await backend.createPairingCode();
      if (round.current === mine) setSetup(next);
      else void backend.cancelPairingCode().catch(() => {});
    } catch (failure) {
      if (round.current === mine) setSetupError(failure instanceof Error ? failure.message : "Couldn't get a code.");
    }
  };
  useLayoutEffect(() => {
    if (d.open) {
      setCode("");
      setError("");
      setPreview(null);
      void getSetup();
    } else if (round.current) {
      round.current++;
      setSetup(null);
      void backend.cancelPairingCode().catch(() => {});
    }
  }, [d.open]);
  return (
    <Dialog.Root open={d.open} onOpenChange={d.onOpenChange}>
      <Dialog size="lg" className="max-h-[calc(100dvh-2rem)] overflow-y-auto grid gap-6 p-8">
        <DialogHeader title="Add device" description="In Remote Host on the computer, select Pair, then enter this code." />
        <div className="grid gap-2">
          <div className="flex min-h-14 items-center gap-2 rounded-lg bg-kumo-recessed px-4 py-2 ring ring-kumo-line">
            <span className="min-w-0 flex-1 font-mono text-lg font-semibold [overflow-wrap:anywhere] select-all" data-testid="setup-code">
              {setup ? <>{setup.code.slice(0, setup.code.lastIndexOf("/") + 1)}<wbr /><span className="whitespace-nowrap">{setup.code.slice(setup.code.lastIndexOf("/") + 1)}</span></> : (setupError ? "" : <span className="font-sans text-base font-normal text-kumo-subtle">Getting a code…</span>)}
            </span>
            {setup && <CopyButton text={setup.code} label="Copy code" />}
          </div>
          {setupError ? (
            <div className="flex items-center justify-between gap-2">
              <p role="alert" className="text-sm text-kumo-danger">{setupError}</p>
              <Button size="sm" onClick={() => void getSetup()}>Try again</Button>
            </div>
          ) : (
            <div className="flex items-center justify-between gap-2">
              <p className="text-sm text-kumo-subtle">Works once, for {Math.round((setup?.expiresIn ?? 300) / 60)} minutes. The app asks you to confirm this address.</p>
              <Button size="sm" variant="ghost" disabled={!setup} onClick={() => void getSetup()}>New code</Button>
            </div>
          )}
          {setup?.link && (
            <div className="flex flex-wrap items-center gap-4 pt-2" data-testid="setup-link">
              {setup.qr && (
                <div className="flex size-28 shrink-0 items-center justify-center overflow-hidden rounded-lg bg-white p-1.5">
                  <img src={setup.qr} alt="QR code with the pairing link" className="size-full" />
                </div>
              )}
              <div className="grid min-w-0 flex-1 gap-2">
                <p className="text-sm text-kumo-subtle">On the computer you're adding, open this page and choose Open in Remote Host. The link carries this dashboard's certificate, so the app can check it.</p>
                <Button className="justify-self-start" icon={<ArrowSquareOutIcon />} onClick={() => { window.location.href = setup.link!; }}>
                  Open in Remote Host
                </Button>
              </div>
            </div>
          )}
        </div>
        <div className="grid gap-1.5 border-t border-kumo-line pt-6">
          <h3 className="text-base font-semibold">Computer showing a code?</h3>
          <p className="text-base text-kumo-subtle">If the app already found this dashboard, enter the code it shows.</p>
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

const MAX_HOURS = 8760;

/** What a new User can be given besides viewing or controlling. All off until chosen. */
const inviteSwitches = [
  { key: "clipboard", label: "Clipboard sync" },
  { key: "files", label: "File transfers" },
  { key: "terminal", label: "Terminal", needsControl: true },
] as const;
type InviteSwitch = (typeof inviteSwitches)[number]["key"];
const noSwitches: Record<InviteSwitch, boolean> = { clipboard: false, files: false, terminal: false };

/** A dropdown of checkboxes. Nothing checked means every device. */
function DevicePicker({ devices, value, onChange }: { devices: Device[]; value: string[]; onChange: (ids: string[]) => void }) {
  const chosen = devices.filter((x) => value.includes(x.id));
  const summary = chosen.length !== value.length ? "Device unavailable" : chosen.length === 0 ? "All devices" : chosen.length === 1 ? chosen[0]!.name : `${chosen.length} devices`;
  return (
    <div className="grid gap-1.5">
      <span id="invite-devices-label" className="text-base font-medium text-kumo-default">Devices</span>
      <DropdownMenu>
        <DropdownMenu.Trigger
          render={
            <button
              type="button"
              aria-labelledby="invite-devices-label invite-devices-value"
              disabled={devices.length === 0}
              className="flex h-9 w-full items-center justify-between gap-2 rounded-lg bg-kumo-control px-3 text-left text-base text-kumo-default ring ring-kumo-line focus-visible:ring-2 focus-visible:ring-kumo-brand focus-visible:outline-none disabled:opacity-50"
            >
              <span id="invite-devices-value" className="truncate">{devices.length === 0 ? "No devices" : summary}</span>
              <CaretDownIcon size={14} className="text-kumo-subtle" />
            </button>
          }
        />
        <DropdownMenu.Content align="start" className="max-h-72 min-w-(--anchor-width) overflow-y-auto">
          {devices.map((x) => (
            <DropdownMenu.CheckboxItem
              key={x.id}
              closeOnClick={false}
              checked={value.includes(x.id)}
              onCheckedChange={(on) => onChange(on ? [...value, x.id] : value.filter((id) => id !== x.id))}
            >
              {x.name}
            </DropdownMenu.CheckboxItem>
          ))}
        </DropdownMenu.Content>
      </DropdownMenu>
    </div>
  );
}


function InviteDialog() {
  const d = useDialog("invite");
  const admin = useStore((s) => isAdmin(s.me));
  const owner = useStore((s) => isOwnerRole(s.me));
  const devices = useStore((s) => s.devices);
  const [role, setRole] = useState<"User" | "Admin">("User");
  const [switches, setSwitches] = useState(noSwitches);
  const [deviceIds, setDeviceIds] = useState<string[]>([]);
  const [access, setAccess] = useState<"user" | "view" | null>(null);
  const [hours, setHours] = useState("");
  const [busy, setBusy] = useState(false);
  const [invite, setInvite] = useState<{ url: string; pin: string } | null>(null);
  const [copied, setCopied] = useState(false);
  useLayoutEffect(() => {
    if (d.open) {
      setRole("User");
      setSwitches(noSwitches);
      setDeviceIds(d.payload.deviceId ? [d.payload.deviceId] : []);
      setAccess(null);
      setHours("");
      setInvite(null);
      setCopied(false);
    }
  }, [d.open]);

  const trimmed = hours.trim();
  const hoursValue = trimmed === "" ? undefined : Number(trimmed);
  const hoursBad = hoursValue !== undefined && (!Number.isInteger(hoursValue) || hoursValue < 1 || hoursValue > MAX_HOURS);
  const missing = deviceIds.some(id => !devices.some(device => device.id === id));
  const makingAdmin = role === "Admin";
  const ready = !missing && devices.length > 0 && (makingAdmin || !!access) && !hoursBad;

  const create = async () => {
    if (!ready || busy) return;
    setBusy(true);
    // An Admin has every permission on every device, so none of that is sent for one.
    const result = await actions.inviteUser(makingAdmin
      ? { role: "Admin", deviceIds: [], allDevices: true, access: "user", hours: hoursValue, delivery: "copy" }
      : { role: "User", deviceIds, allDevices: deviceIds.length === 0, access: access!, permissions: access === "view" ? { ...switches, elevated: false, terminal: false } : switches,
        hours: hoursValue, delivery: "copy" });
    setBusy(false);
    if (result?.url && "pin" in result && typeof result.pin === "string") setInvite({ url: result.url, pin: result.pin });
  };

  return (
    <Dialog.Root open={d.open && admin} onOpenChange={d.onOpenChange}>
      <Dialog size="lg" className="grid max-h-[calc(100dvh-2rem)] gap-6 overflow-y-auto p-6 sm:p-8">
        {invite ? (
          <>
            <DialogHeader title="Invite link ready" description="Send the PIN separately. The link expires in 10 minutes." />
            <div className="grid gap-1.5">
              <span className="text-base font-medium text-kumo-default">PIN</span>
              <CopyableValue value={invite.pin} label="Copy PIN" />
            </div>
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
            <div className="flex justify-end">
              <Button variant="primary" onClick={closeDialog}>
                Done
              </Button>
            </div>
          </>
        ) : (
          <>
            <DialogHeader title="Invite user" />
            <form
              id="invite"
              className="grid gap-4"
              onSubmit={(e) => {
                e.preventDefault();
                void create();
              }}
            >
              {owner && (
                <Select className="w-full min-w-0" label="Role" value={role} onValueChange={(v) => setRole(v === "Admin" ? "Admin" : "User")}
                  items={{ User: "User", Admin: "Admin" }} />
              )}
              {makingAdmin ? (
                <p className="text-base text-kumo-subtle">An Admin has full control and every permission on every device, including devices paired later. Only invite someone you trust with the whole server.</p>
              ) : (
                <>
                  <Select
                    className="w-full min-w-0"
                    label={req("Access")}
                    placeholder="Choose access"
                    value={access}
                    onValueChange={(v) => setAccess(v === "view" ? "view" : "user")}
                    items={userAccessLabel}
                  />
                  <fieldset className="grid gap-2 border-0 p-0">
                    <legend className="mb-1 text-base font-medium text-kumo-default">Permissions</legend>
                    {inviteSwitches.map(({ key, label, ...rest }) => (
                      <Checkbox key={key} label={label} checked={switches[key] && !(access === "view" && "needsControl" in rest)}
                        disabled={access === "view" && "needsControl" in rest}
                        onCheckedChange={(checked) => setSwitches((s) => ({ ...s, [key]: checked === true }))} />
                    ))}
                  </fieldset>
                  <DevicePicker devices={devices} value={deviceIds} onChange={setDeviceIds} />
                  {missing && <p role="alert" className="text-sm text-kumo-danger">
                    A selected device is no longer available.{" "}
                    <button type="button" className="underline" onClick={() => setDeviceIds([])}>Reset to all devices</button>
                  </p>}
                </>
              )}
              <InputGroup
                label="Access duration"
                error={hoursBad ? { message: `1 to ${MAX_HOURS} hours.`, match: true } : undefined}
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
