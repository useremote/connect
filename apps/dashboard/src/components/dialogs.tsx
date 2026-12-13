import { useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { Input } from "@cloudflare/kumo/components/input";
import { InputGroup } from "@cloudflare/kumo/components/input-group";
import { Select } from "@cloudflare/kumo/components/select";
import { Radio } from "@cloudflare/kumo/components/radio";
import {
  ArrowClockwiseIcon,
  CheckIcon,
  CopyIcon,
  DotsThreeVerticalIcon,
  FolderIcon,
  MoonIcon,
  PowerIcon,
  LinkIcon,
  SunHorizonIcon,
  TerminalWindowIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type { Access, Device, DeviceType } from "../lib/types";
import { navigate } from "../lib/router";
import { actions, closeDialog, deviceById, openDialog, useStore } from "../lib/store";
import { backend } from "../lib/backend";
import { deviceIcons } from "../lib/icons";
import { ConfirmDialog, CopyButton, cx, req } from "./common";

// ---------- the More menu used in rows and the device header ----------

export function DeviceMenu({ device, trigger = "ghost" }: { device: Device; trigger?: "ghost" | "secondary" }) {
  const owner = useStore(s => s.me?.role === "Admin");
  if (device.access !== "full") return null;
  const offline = device.status === "offline";
  return (
    <DropdownMenu>
      <DropdownMenu.Trigger render={<Button variant={trigger} shape="square" aria-label={`More actions for ${device.name}`} icon={<DotsThreeVerticalIcon weight="bold" />} />} />
      <DropdownMenu.Content align="end" className="w-56">
        <DropdownMenu.Item icon={<TerminalWindowIcon />} disabled={offline} onClick={() => actions.openTool(device.id, "terminal")}>
          Open terminal
        </DropdownMenu.Item>
        <DropdownMenu.Item icon={<FolderIcon />} disabled={offline} onClick={() => actions.openTool(device.id, "files")}>
          Transfer files
        </DropdownMenu.Item>
        <DropdownMenu.Separator />
        {offline ? (
          <DropdownMenu.Item icon={<SunHorizonIcon />} onClick={() => openDialog("wake", { deviceId: device.id })}>
            Wake
          </DropdownMenu.Item>
        ) : (
          <DropdownMenu.Item icon={<ArrowClockwiseIcon />} onClick={() => openDialog("restart", { deviceId: device.id })}>
            Restart
          </DropdownMenu.Item>
        )}
        <DropdownMenu.Item icon={<MoonIcon />} disabled={offline} onClick={() => openDialog("power", { deviceId: device.id, what: "Sleep" })}>
          Sleep
        </DropdownMenu.Item>
        <DropdownMenu.Item icon={<PowerIcon />} disabled={offline} onClick={() => openDialog("power", { deviceId: device.id, what: "Shut down" })}>
          Shut down
        </DropdownMenu.Item>
        {owner && <DropdownMenu.Separator />}
        {owner && <DropdownMenu.Item icon={<TrashIcon />} variant="danger" onClick={() => openDialog("remove", { deviceId: device.id })}>
          Remove device
        </DropdownMenu.Item>}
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
  const sessions = useStore((s) => s.sessions);
  const restart = useDialog("restart");
  const wake = useDialog("wake");
  const remove = useDialog("remove");
  const inUse = useDialog("in-use");

  const rd = devices.find((d) => d.id === restart.payload.deviceId);
  const rs = sessions.find((s) => s.deviceId === rd?.id);
  const wd = devices.find((d) => d.id === wake.payload.deviceId);
  const xd = devices.find((d) => d.id === remove.payload.deviceId) ?? deviceById(remove.payload.deviceId);
  const ud = devices.find((d) => d.id === inUse.payload.deviceId);
  const us = sessions.find((s) => s.deviceId === ud?.id);

  return (
    <>
      <ConfirmDialog
        {...restart}
        title={`Restart ${rd?.name ?? "device"}?`}
        description={rs ? `${rs.user} is connected and will be disconnected. The device usually comes back in about a minute.` : "The device usually comes back in about a minute."}
        confirm="Restart"
        onConfirm={() => rd && actions.restart(rd.id)}
      />
      <ConfirmDialog
        {...wake}
        tone="primary"
        title={`Wake ${wd?.name ?? "device"}?`}
        description={`Remote sends a Wake-on-LAN packet from ${wd?.wakeRelay ?? "another online device"}, which is on the same network. Wake-on-LAN must be turned on in the device's firmware.`}
        confirm="Send wake signal"
        onConfirm={() => wd && actions.wake(wd.id)}
      />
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
      <ConfirmDialog
        {...inUse}
        title={`${ud?.name ?? "This device"} is in use`}
        description={us ? `${us.user} has been connected for ${us.minutes} minutes. Taking over ends their session.` : "Someone is connected. Taking over ends their session."}
        confirm="Take over"
        onConfirm={async () => {
          if (ud && (await actions.takeOver(ud.id))) navigate(`/connect/${ud.id}`);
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
  const [type, setType] = useState<DeviceType>("desktop");
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  useLayoutEffect(() => {
    if (d.open && device) {
      setName(device.name);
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
      <Dialog size="lg" className="grid gap-6 p-8">
        <DialogHeader title="Edit device" />
        <form
          id="edit-device"
          className="grid gap-5"
          onSubmit={async (e) => {
            e.preventDefault();
            if (device && (await actions.editDevice(device.id, name, type))) closeDialog();
          }}
        >
          <Input label={req("Name")} value={name} onChange={(e) => setName(e.currentTarget.value)} required maxLength={60} />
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

/** A read-only value with a copy button inside the field. */
function CopyField({ label, value, secret = false }: { label: string; value: string; secret?: boolean }) {
  const [copied, setCopied] = useState(false);
  useLayoutEffect(() => {
    if (!copied) return;
    const t = setTimeout(() => setCopied(false), 1500);
    return () => clearTimeout(t);
  }, [copied]);
  const name = "Copy " + label.toLowerCase();
  return (
    <InputGroup label={label}>
      <InputGroup.Input type={secret ? "password" : "text"} value={value} readOnly placeholder="Loading" />
      <InputGroup.Addon align="end">
        <InputGroup.Button
          icon={copied ? <CheckIcon className="text-kumo-success" /> : <CopyIcon />}
          aria-label={name}
          tooltip={copied ? "Copied" : name}
          disabled={!value}
          onClick={() => navigator.clipboard?.writeText(value).then(() => setCopied(true), () => {})}
        />
      </InputGroup.Addon>
    </InputGroup>
  );
}

function AddDeviceDialog() {
  const d = useDialog("add-device");
  const [name, setName] = useState("");
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [host, setHost] = useState<{ address: string; key: string } | null>(null);
  const [hostError, setHostError] = useState("");
  useLayoutEffect(() => {
    if (d.open) {
      setName("");
      setCode("");
      setHostError("");
      backend.hostConnection().then(setHost, () => setHostError("Couldn't load the host key. Close this dialog and try again."));
    }
  }, [d.open]);
  return (
    <Dialog.Root open={d.open} onOpenChange={d.onOpenChange}>
      <Dialog size="lg" className="grid gap-6 p-8">
        <DialogHeader title="Add device" description="In the Remote app on the computer, select Dashboard and paste this address and host key. Then select Start and Pair, and enter the code it shows here." />
        <div className="grid gap-3">
          <CopyField label="Dashboard address" value={host?.address ?? ""} />
          <CopyField label="Host key" value={host?.key ?? ""} secret />
          {hostError && <p role="alert" className="text-base text-kumo-danger">{hostError}</p>}
        </div>
        <form
          id="add-device"
          className="grid gap-4"
          onSubmit={async (e) => {
            e.preventDefault();
            setBusy(true);
            const ok = await actions.addDevice(name.trim(), code.trim());
            setBusy(false);
            if (ok) closeDialog();
          }}
        >
          <Input label={req("Device name")} placeholder="Living room PC" value={name} onChange={(e) => setName(e.currentTarget.value)} required />
          <Input
            label={req("Pairing code")}
            placeholder="000-000"
            value={code}
            onChange={(e) => setCode(e.currentTarget.value)}
            description="Codes expire 10 minutes after they appear."
            inputMode="numeric"
            pattern="[0-9]{3}-?[0-9]{3}"
            required
          />
        </form>
        <Actions>
          <Button onClick={closeDialog}>Cancel</Button>
          <Button variant="primary" type="submit" form="add-device" loading={busy}>
            Pair device
          </Button>
        </Actions>
      </Dialog>
    </Dialog.Root>
  );
}

const accessChoices: { value: Access; label: string; description: string }[] = [
  { value: "full", label: "Full Access", description: "View, control and manage this device, including elevated controls." },
  { value: "user", label: "User Access", description: "View the screen and use a standard keyboard and mouse." },
  { value: "view", label: "View Only", description: "Watch the screen without sending input." },
];

const MAX_HOURS = 8760;

function InviteDialog() {
  const d = useDialog("invite");
  const isOwner = useStore((s) => s.me?.role === "Admin");
  const devices = useStore((s) => s.devices);
  const [email, setEmail] = useState("");
  const [deviceId, setDeviceId] = useState("");
  const [access, setAccess] = useState<Access | null>(null);
  const [hours, setHours] = useState("");
  const [busy, setBusy] = useState<"email" | "copy" | null>(null);
  const [link, setLink] = useState<string | null>(null);
  const formRef = useRef<HTMLFormElement>(null);
  useLayoutEffect(() => {
    if (d.open) {
      setEmail("");
      setDeviceId(d.payload.deviceId || devices[0]?.id || "");
      setAccess(null);
      setHours("");
      setLink(null);
    }
  }, [d.open]);

  const trimmed = hours.trim();
  const hoursValue = trimmed === "" ? undefined : Number(trimmed);
  const hoursBad = hoursValue !== undefined && (!Number.isInteger(hoursValue) || hoursValue < 1 || hoursValue > MAX_HOURS);
  const ready = !!email.trim() && !!deviceId && !!access && !hoursBad;


  const submit = async (delivery: "email" | "copy") => {
    if (!access || !formRef.current?.reportValidity() || !ready) return;
    setBusy(delivery);
    const result = await actions.inviteUser({ email: email.trim(), deviceId, access, hours: hoursValue, delivery });
    setBusy(null);
    if (!result) return;
    if (delivery === "email") return closeDialog();
    if (result.url) {
      setLink(result.url);
      void navigator.clipboard?.writeText(result.url).catch(() => undefined);
    } else closeDialog();
  };

  return (
    <Dialog.Root open={d.open && isOwner} onOpenChange={d.onOpenChange}>
      <Dialog size="lg" className="grid gap-4 p-5 sm:px-6">
        {link ? (
          <>
            <DialogHeader title="Invite link ready" description={`Send it to ${email.trim()}. You can revoke their access from Users at any time.`} />
            <div className="flex items-center gap-2">
              <Input aria-label="Invite link" value={link} readOnly className="flex-1" onFocus={(e) => e.currentTarget.select()} />
              <CopyButton text={link} label="Copy link" />
            </div>
            <Actions>
              <Button variant="primary" onClick={closeDialog}>
                Done
              </Button>
            </Actions>
          </>
        ) : (
          <>
            <DialogHeader title="Invite user" description="They must sign in with the invited email address." />
            <form
              ref={formRef}
              id="invite"
              className="grid gap-3"
              onSubmit={(e) => {
                e.preventDefault();
                void submit("email");
              }}
            >
              <Input label={req("Email")} type="email" placeholder="name@example.com" value={email} onChange={(e) => setEmail(e.currentTarget.value)} required />
              <div className="grid gap-3 sm:grid-cols-2">
                <Select
                  className="w-full min-w-0" label={req("Device")}
                  value={deviceId}
                  disabled={devices.length === 0}
                  onValueChange={(v) => setDeviceId(v as string)}
                  items={Object.fromEntries(devices.map((x) => [x.id, x.name]))}
                  description={devices.length === 0 ? "Add a device first." : undefined}
                />
                <div className="grid content-start gap-2 text-base"><span className="font-medium">Role</span>
                  <span className="flex h-9 items-center" aria-live="polite">{hoursValue !== undefined && !hoursBad ? "Temporary User" : "User"}</span>
                </div>
              </div>
              <Radio.Group legend="Access" appearance="card" value={access ?? ""} onValueChange={(v) => setAccess(v as Access)} description={access ? undefined : "Choose what they can do on the device."}>
                {accessChoices.map((c) => (
                  <Radio.Item key={c.value} value={c.value} label={c.label} description={c.description} />
                ))}
              </Radio.Group>
              <Input
                label="Access duration in hours"
                type="number"
                inputMode="numeric"
                min={1}
                max={MAX_HOURS}
                step={1}
                placeholder="Hours"
                value={hours}
                onChange={(e) => setHours(e.currentTarget.value)}
                error={hoursBad ? `Enter a whole number of hours from 1 to ${MAX_HOURS}.` : undefined}
                description={hoursValue !== undefined && !hoursBad ? `Access ends in ${hoursValue} ${hoursValue === 1 ? "hour" : "hours"}.` : "Leave empty for ongoing access."}
              />
            </form>
            <div className="sticky bottom-0 flex flex-wrap justify-end gap-2 border-t border-kumo-line bg-kumo-base pt-3">
              <Button onClick={closeDialog}>Cancel</Button>
              <Button icon={<LinkIcon />} disabled={!ready} loading={busy === "copy"} onClick={() => void submit("copy")}>
                Copy link
              </Button>
              <Button variant="primary" type="submit" form="invite" disabled={!ready} loading={busy === "email"}>
                Send invite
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
  const power = useDialog("power");
  const sessions = useStore((s) => s.sessions);
  const devices = useStore((s) => s.devices);
  const ses = sessions.find((s) => s.id === disconnect.payload.sessionId);
  const dev = devices.find((x) => x.id === ses?.deviceId);
  const powerDev = devices.find((x) => x.id === power.payload.deviceId);
  const sleep = power.payload.what === "Sleep";
  const inUse = sessions.some((s) => s.deviceId === power.payload.deviceId);
  const canWake = !!powerDev?.details.some(([k, v]) => k === "Wake-on-LAN" && v.startsWith("On"));
  return (
    <>
      <ConfirmDialog
        {...power}
        title={`${sleep ? "Put" : "Shut down"} ${powerDev?.name ?? "this device"}${sleep ? " to sleep" : ""}?`}
        description={`${inUse ? "Active sessions on it end. " : ""}${sleep ? (canWake ? "Wake it from the device menu when you need it again." : "Wake-on-LAN is off, so wake it at the device.") : canWake ? "You can wake it again with Wake-on-LAN." : "Someone has to turn it back on at the device."}`}
        confirm={sleep ? "Sleep" : "Shut down"}
        onConfirm={() => actions.power(power.payload.deviceId, sleep ? "Sleep" : "Shut down")}
      />
      <ConfirmDialog
        {...disconnect}
        title={`Disconnect ${ses?.user ?? "this session"}?`}
        description={`Their session on ${dev?.name ?? "the device"} ends right away. They can connect again if they still have access.`}
        confirm="Disconnect"
        onConfirm={() => actions.disconnect(disconnect.payload.sessionId)}
      />
    </>
  );
}

export function GlobalDialogs() {
  return (
    <>
      <DeviceConfirms />
      <EditDeviceDialog />
      <AddDeviceDialog />
      <InviteDialog />
      <SimpleConfirms />
    </>
  );
}
