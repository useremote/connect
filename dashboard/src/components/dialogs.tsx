import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { Input } from "@cloudflare/kumo/components/input";
import { Select } from "@cloudflare/kumo/components/select";
import { Switch } from "@cloudflare/kumo/components/switch";
import {
  ArrowClockwiseIcon,
  DotsThreeVerticalIcon,
  FolderIcon,
  MoonIcon,
  PowerIcon,
  ShareNetworkIcon,
  SunHorizonIcon,
  TerminalWindowIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type { Device, DeviceType } from "../lib/types";
import { navigate } from "../lib/router";
import { actions, closeDialog, deviceById, openDialog, useStore } from "../lib/store";
import { deviceIcons } from "../lib/icons";
import { ConfirmDialog, CopyButton, cx, req } from "./common";

// ---------- the More menu used in rows and the device header ----------

export function DeviceMenu({ device, trigger = "ghost" }: { device: Device; trigger?: "ghost" | "secondary" }) {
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
        <DropdownMenu.Item icon={<ShareNetworkIcon />} onClick={() => openDialog("share", { deviceId: device.id })}>
          Share access link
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
  useEffect(() => {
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

// ---------- share access link ----------

function ShareDialog() {
  const d = useDialog("share");
  const devices = useStore((s) => s.devices);
  const [deviceId, setDeviceId] = useState("");
  const [label, setLabel] = useState("");
  const [expires, setExpires] = useState("1 hour");
  const [uses, setUses] = useState("Once");
  const [viewOnly, setViewOnly] = useState(true);
  const [ask, setAsk] = useState(true);
  const [created, setCreated] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (d.open) {
      setDeviceId(d.payload.deviceId || devices[0]?.id || "");
      setLabel("");
      setExpires("1 hour");
      setUses("Once");
      setViewOnly(true);
      setAsk(true);
      setCreated(null);
    }
  }, [d.open]);
  const device = devices.find((x) => x.id === deviceId);
  const name = device?.name ?? "the device";

  return (
    <Dialog.Root open={d.open} onOpenChange={d.onOpenChange}>
      <Dialog size="lg" className="grid gap-6 p-8">
        {created ? (
          <>
            <DialogHeader title="Link created" description="Send it to the person who needs access. You can revoke it from Users at any time." />
            <div className="grid gap-2">
              <div className="flex items-center gap-2">
                <Input aria-label="Guest link" value={created} readOnly className="flex-1" onFocus={(e) => e.currentTarget.select()} />
                <CopyButton text={created} label="Copy link" />
              </div>
              <p className="text-sm text-kumo-subtle">
                {name}, {viewOnly ? "view only" : "full control"}
                {ask ? ", asks for approval" : ""}. Expires in {expires}, {uses === "Once" ? "works once" : uses === "No limit" ? "no use limit" : `works ${uses.toLowerCase()}`}.
              </p>
            </div>
            <Actions>
              <Button variant="primary" onClick={closeDialog}>
                Done
              </Button>
            </Actions>
          </>
        ) : (
          <>
            <DialogHeader title="Share access link" description={`Anyone with the link can connect to ${name} until it expires. They don't need an account.`} />
            <form
              id="share-form"
              className="grid gap-4"
              onSubmit={async (e) => {
                e.preventDefault();
                if (!device) return;
                setBusy(true);
                const link = await actions.createGuestLink({ deviceId: device.id, label: label.trim(), viewOnly, expires, uses, askApproval: ask });
                setBusy(false);
                if (link) setCreated(link.url);
              }}
            >
              {!d.payload.deviceId && (
                <Select label="Device" value={deviceId} onValueChange={(v) => setDeviceId(v as string)} items={Object.fromEntries(devices.map((x) => [x.id, x.name]))} />
              )}
              <Input label="Label" placeholder="For example, Support call" value={label} onChange={(e) => setLabel(e.currentTarget.value)} maxLength={60} />
              <div className="grid grid-cols-2 gap-3">
                <Select label="Expires after" value={expires} onValueChange={(v) => setExpires(v as string)} items={{ "15 minutes": "15 minutes", "1 hour": "1 hour", "24 hours": "24 hours", "7 days": "7 days" }} />
                <Select label="Can be used" value={uses} onValueChange={(v) => setUses(v as string)} items={{ Once: "Once", "5 times": "5 times", "10 times": "10 times", "No limit": "No limit" }} />
              </div>
              <SwitchRow label="View only" help="They can watch but not control." checked={viewOnly} onChange={setViewOnly} />
              <SwitchRow label="Ask the person at the device" help={`Someone at ${name} must allow it.`} checked={ask} onChange={setAsk} />
            </form>
            <Actions>
              <Button onClick={closeDialog}>Cancel</Button>
              <Button variant="primary" type="submit" form="share-form" loading={busy} disabled={!device}>
                Create link
              </Button>
            </Actions>
          </>
        )}
      </Dialog>
    </Dialog.Root>
  );
}

export function SwitchRow({ label, help, checked, onChange }: { label: string; help?: string; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <div className="flex items-center justify-between gap-3">
      <div className="grid gap-0.5">
        <span className="text-base font-medium text-kumo-default">{label}</span>
        {help && <span className="text-sm text-kumo-subtle">{help}</span>}
      </div>
      <Switch aria-label={label} checked={checked} onCheckedChange={onChange} />
    </div>
  );
}

// ---------- add device, invite, revoke, disconnect ----------

function AddDeviceDialog() {
  const d = useDialog("add-device");
  const [name, setName] = useState("");
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (d.open) {
      setName("");
      setCode("");
    }
  }, [d.open]);
  return (
    <Dialog.Root open={d.open} onOpenChange={d.onOpenChange}>
      <Dialog size="lg" className="grid gap-6 p-8">
        <DialogHeader title="Add device" description="Install the Remote agent on the computer, then enter the pairing code it shows." />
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

function InviteDialog() {
  const d = useDialog("invite");
  const [email, setEmail] = useState("");
  const [role, setRole] = useState("User");
  const [expiry, setExpiry] = useState("Never");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (d.open) {
      setEmail("");
      setRole("User");
      setExpiry("Never");
    }
  }, [d.open]);
  return (
    <Dialog.Root open={d.open} onOpenChange={d.onOpenChange}>
      <Dialog size="lg" className="grid gap-6 p-8">
        <DialogHeader title="Invite user" description="They get a link to create their account and choose how to sign in." />
        <form
          id="invite"
          className="grid gap-4"
          onSubmit={async (e) => {
            e.preventDefault();
            setBusy(true);
            const ok = await actions.inviteUser(email, role, expiry);
            setBusy(false);
            if (ok) closeDialog();
          }}
        >
          <Input label={req("Email")} type="email" placeholder="name@example.com" value={email} onChange={(e) => setEmail(e.currentTarget.value)} required />
          <div className="grid grid-cols-2 gap-3">
            <Select label="Role" value={role} onValueChange={(v) => setRole(v as string)} items={{ Admin: "Admin", User: "User", "Temporary user": "Temporary user", Guest: "Guest" }} />
            <Select label="Access expires" value={expiry} onValueChange={(v) => setExpiry(v as string)} items={{ Never: "Never", "In 24 hours": "In 24 hours", "In 7 days": "In 7 days", "In 30 days": "In 30 days" }} />
          </div>
          <p className="-mt-2 text-sm text-kumo-subtle">Temporary users and guests lose access at this time.</p>
        </form>
        <Actions>
          <Button onClick={closeDialog}>Cancel</Button>
          <Button variant="primary" type="submit" form="invite" loading={busy}>
            Send invite
          </Button>
        </Actions>
      </Dialog>
    </Dialog.Root>
  );
}

function SimpleConfirms() {
  const revoke = useDialog("revoke-link");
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
        {...revoke}
        title="Revoke this link?"
        description="It stops working right away, and anyone using it is disconnected."
        confirm="Revoke"
        onConfirm={() => actions.revokeLink(revoke.payload.linkId)}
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
      <ShareDialog />
      <AddDeviceDialog />
      <InviteDialog />
      <SimpleConfirms />
    </>
  );
}
