import { useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { Select } from "@cloudflare/kumo/components/select";
import { actions, openDialog, useStore } from "../lib/store";
import type { Device } from "../lib/types";

export function ShareComputer({ device }: { device: Device }) {
  const users = useStore(s => s.users);
  const devices = useStore(s => s.devices);
  const [open, setOpen] = useState(false);
  const [id, setId] = useState("");
  const [saving, setSaving] = useState(false);
  const people = users.filter(user => user.role === "User" && user.accountId && !user.pendingApproval && !user.allDevices &&
    user.grants?.some(grant => grant.status === "Active") &&
    !user.grants.some(grant => grant.deviceId === device.id));
  const person = people.find(user => user.accountId === id);
  async function share() {
    if (!person?.accountId || saving) return;
    const existing = person.grants?.map(grant => grant.deviceId).filter(id => devices.some(device => device.id === id && !device.support)) ?? [];
    setSaving(true);
    if (await actions.saveUserPermissions(person.accountId, { devices: [...new Set([...existing, device.id])] })) setOpen(false);
    setSaving(false);
  }
  return (
    <Dialog.Root open={open} onOpenChange={next => {
      if (saving) return;
      if (next) setId("");
      setOpen(next);
    }}>
      <Dialog.Trigger render={<Button variant="secondary">Share this computer</Button>} />
      <Dialog size="base" className="grid max-h-[calc(100dvh-2rem)] gap-5 overflow-y-auto p-5 sm:p-8">
        <div className="grid gap-1.5">
          <Dialog.Title className="break-words text-lg font-semibold">Share {device.name}</Dialog.Title>
          <Dialog.Description className="text-base text-kumo-subtle">
            {people.length ? "Add this computer to someone's existing access, or invite someone new." : "Invite someone to give them access to this computer."}
          </Dialog.Description>
        </div>
        {people.length > 0 && <Select label="Person" className="w-full" value={id} disabled={saving}
          items={[{ value: "", label: "Choose a person" }, ...people.map(user => ({ value: user.accountId!, label: user.name }))]}
          onValueChange={value => setId(value ?? "")} />}
        {person && <p className="text-base text-kumo-subtle">This computer will use {person.name}?s existing access settings.</p>}
        <div className="flex flex-wrap justify-end gap-2">
          <Button disabled={saving} onClick={() => {
            setOpen(false);
            openDialog("invite", { deviceId: device.id });
          }} variant={people.length ? "secondary" : "primary"}>Invite someone</Button>
          {people.length > 0 && <Button variant="primary" disabled={!person} loading={saving} onClick={() => void share()}>Share computer</Button>}
        </div>
      </Dialog>
    </Dialog.Root>
  );
}
