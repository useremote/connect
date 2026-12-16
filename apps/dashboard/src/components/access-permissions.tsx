import { useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Checkbox } from "@cloudflare/kumo/components/checkbox";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { Input } from "@cloudflare/kumo/components/input";
import { Select } from "@cloudflare/kumo/components/select";
import { Text } from "@cloudflare/kumo/components/text";
import { CaretDownIcon } from "@phosphor-icons/react";
import { accessAtMost, accessLabel, accessModes, isAccess } from "../lib/access";
import { actions, useStore } from "../lib/store";
import type { Access, DevicePolicy, Grant, GrantPermissions, TemporaryPermission } from "../lib/types";
import { Card, ConfirmDialog, LocalTimestamp, Row } from "./common";

const labels = { clipboard: "Clipboard sync", files: "File transfers", elevated: "Elevated keys" } as const;
type Permission = keyof typeof labels;
const permissions = Object.keys(labels) as Permission[];
// Matches the server: file transfers and elevated keys are opt-in for each person.
const defaults: Required<GrantPermissions> = { clipboard: true, files: false, elevated: false };
const maxMinutes = 7 * 24 * 60;

function permissionLimit(key: Permission, access: Access, privacy?: DevicePolicy["privacy"]) {
  if (privacy?.[key] === false) return "Blocked by device privacy.";
  if (key === "elevated" && access !== "full") return "Requires Full Access.";
  if (access === "view") return "Requires User Access or Full Access.";
}

export function GrantPermissionsMenu({ grant, name, email }: { grant: Grant; name: string; email?: string }) {
  const [open, setOpen] = useState(false);
  const [temporary, setTemporary] = useState(false);
  const [edits, setEdits] = useState<GrantPermissions>({});
  const [upgrade, setUpgrade] = useState<Access | "current">("current");
  const [minutes, setMinutes] = useState("");
  const [saving, setSaving] = useState(false);
  const policy = useStore(s => s.devices.find(device => device.id === grant.deviceId)?.policy);
  const currentAccess = useStore(s => s.overrides.reduce((highest, override) => {
    if (!override.active || override.email !== email || override.deviceId !== grant.deviceId || !override.access) return highest;
    return accessAtMost(override.access, highest) ? highest : override.access;
  }, grant.access));
  const saved = { ...defaults, ...grant.permissions };
  const changes: GrantPermissions = {};
  const limits: Partial<Record<Permission, string>> = {};
  const access = upgrade === "current" || accessAtMost(upgrade, currentAccess) ? currentAccess : upgrade;
  for (const key of permissions) {
    const limit = temporary
      ? permissionLimit(key, access, policy?.privacy) ?? (saved[key] ? "Already allowed by this grant." : undefined)
      : undefined;
    limits[key] = limit;
    if (temporary ? !limit && edits[key] : edits[key] !== undefined && edits[key] !== saved[key]) {
      changes[key] = edits[key];
    }
  }
  const duration = Number(minutes);
  const durationValid = /^\d+$/.test(minutes) && Number.isInteger(duration) && duration >= 1 && duration <= maxMinutes;
  const hasChanges = Object.keys(changes).length > 0;
  const canGrantTemporary = !!email && grant.status === "Active";
  const ready = temporary ? canGrantTemporary && durationValid && (hasChanges || upgrade !== "current") : hasChanges;
  const deviceName = grant.device ?? "this device";
  const modes = accessModes.filter(mode => !accessAtMost(mode, grant.access));

  function start(isTemporary: boolean) {
    setTemporary(isTemporary);
    setEdits({});
    setUpgrade("current");
    setMinutes("");
    setOpen(true);
  }

  async function save() {
    if (!ready || saving) return;
    setSaving(true);
    const ok = temporary && email
      ? await actions.grantTemporaryPermission({
        deviceId: grant.deviceId,
        email,
        minutes: duration,
        access: upgrade === "current" ? undefined : upgrade,
        permissions: hasChanges ? changes : undefined,
      })
      : await actions.saveGrantPermissions(grant.id, changes);
    setSaving(false);
    if (ok) setOpen(false);
  }

  return (
    <>
      <DropdownMenu>
        <DropdownMenu.Trigger render={
          <Button size="sm" variant="ghost" aria-label={`Permissions for ${name} on ${deviceName}`}>
            Permissions <CaretDownIcon aria-hidden />
          </Button>
        } />
        <DropdownMenu.Content align="start">
          <DropdownMenu.Item onClick={() => start(false)}>Edit permissions</DropdownMenu.Item>
          {canGrantTemporary && <DropdownMenu.Item onClick={() => start(true)}>Grant temporary access</DropdownMenu.Item>}
        </DropdownMenu.Content>
      </DropdownMenu>
      <Dialog.Root open={open} onOpenChange={value => { if (!saving) setOpen(value); }}>
        <Dialog size="lg" className="grid max-h-[calc(100dvh-4rem)] gap-5 overflow-y-auto p-5 sm:p-6">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">{temporary ? "Grant temporary access" : "Edit permissions"}</Dialog.Title>
            <Dialog.Description className="wrap-anywhere text-base text-kumo-subtle">
              {name} on {deviceName}. {temporary
                ? "Add access or permissions for a limited time."
                : "Device privacy and the selected session access level also apply."}
            </Dialog.Description>
          </div>
          <form className="grid gap-4" onSubmit={event => { event.preventDefault(); void save(); }}>
            {temporary && modes.length > 0 && (
              <Select label="Access level" className="w-full min-w-0" value={upgrade} disabled={saving}
                items={{ current: "No access level change", ...Object.fromEntries(modes.map(mode => [mode, accessLabel[mode]])) }}
                onValueChange={value => setUpgrade(isAccess(value) ? value : "current")} />
            )}
            <fieldset className="grid gap-2">
              <legend className="mb-2 text-base font-medium">{temporary ? "Additional permissions" : "Allowed permissions"}</legend>
              {permissions.map(key => (
                <Checkbox key={key}
                  label={<span className="text-base">{labels[key]}{limits[key] && <span className="block text-kumo-subtle">{limits[key]}</span>}</span>}
                  checked={temporary ? !limits[key] && edits[key] === true : edits[key] ?? saved[key]}
                  disabled={saving || !!limits[key]}
                  onCheckedChange={checked => setEdits(previous => ({ ...previous, [key]: checked }))} />
              ))}
            </fieldset>
            {temporary && (
              <Input label="Duration in minutes" inputMode="numeric" placeholder="60" value={minutes} disabled={saving}
                description="Enter a whole number from 1 to 10,080 minutes (7 days)."
                error={minutes && !durationValid ? "Enter a valid duration." : undefined}
                onChange={event => setMinutes(event.currentTarget.value)} />
            )}
            <div className="flex flex-wrap justify-end gap-2">
              <Button type="button" disabled={saving} onClick={() => setOpen(false)}>Cancel</Button>
              <Button type="submit" variant="primary" disabled={!ready || saving} loading={saving}>
                {temporary ? "Grant access" : "Save permissions"}
              </Button>
            </div>
          </form>
        </Dialog>
      </Dialog.Root>
    </>
  );
}

export function TemporaryPermissions() {
  const overrides = useStore(s => s.overrides);
  const [selected, setSelected] = useState<TemporaryPermission>();
  const [open, setOpen] = useState(false);
  const [revoking, setRevoking] = useState(false);
  const active = overrides.filter(override => override.active);

  async function revoke() {
    if (!selected || revoking) return;
    setRevoking(true);
    await actions.revokeTemporaryPermission(selected.id);
    setRevoking(false);
  }

  return (
    <section aria-labelledby="temporary-permissions" className="grid min-w-0 gap-2.5">
      <Text as="h2" id="temporary-permissions" variant="heading">Temporary permissions</Text>
      <Card>
        {active.length === 0
          ? <Row className="text-base text-kumo-subtle">No active temporary permissions. Use a device’s Permissions menu to grant temporary access.</Row>
          : active.map(override => {
            const allowed = permissions.filter(key => override.permissions?.[key]).map(key => labels[key]);
            const summary = [override.access && accessLabel[override.access], ...allowed].filter(Boolean).join(", ");
            const device = override.device ?? "this device";
            return (
              <Row key={override.id} className="flex-wrap justify-between gap-y-2">
                <div className="grid min-w-0 gap-0.5 text-base wrap-anywhere">
                  <span className="font-medium">{override.email} on {device}</span>
                  <span id={`temporary-details-${override.id}`} className="grid gap-0.5 text-kumo-subtle">
                    <span>{summary}</span>
                    <span>Expires <LocalTimestamp timestamp={override.expires} /></span>
                  </span>
                </div>
                <Button size="sm" variant="secondary-destructive" disabled={revoking}
                  aria-label={`Revoke temporary permissions for ${override.email} on ${device}`}
                  aria-describedby={`temporary-details-${override.id}`}
                  onClick={() => { setSelected(override); setOpen(true); }}>Revoke</Button>
              </Row>
            );
          })}
      </Card>
      <ConfirmDialog open={open} onOpenChange={setOpen} title="Revoke temporary permissions?"
        description={selected && `Remove this temporary access for ${selected.email} on ${selected.device ?? "this device"} now?`}
        confirm="Revoke temporary permissions" onConfirm={revoke} />
    </section>
  );
}
