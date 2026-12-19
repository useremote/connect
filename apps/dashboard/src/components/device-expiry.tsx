// "Remove automatically": when a computer paired with a code is removed. Only the account that paired it, or the
// Owner, changes it, after confirming it's them. The server checks both and records each change.
import { useState } from "react";
import { Select } from "@cloudflare/kumo/components/select";
import { backend, REMOVE_AFTER, type RemoveAfter } from "../lib/backend";
import { isOwnerAccount } from "../lib/owner";
import { run, useStore } from "../lib/store";
import type { Device } from "../lib/types";
import { SettingRow } from "./common";
import { useClock } from "../lib/clock";

const CHOICES: Record<RemoveAfter, string> = { ...REMOVE_AFTER, never: "Keep this computer" };

export function DeviceExpiry({ device }: { device: Device }) {
  const me = useStore(s => s.me);
  const [saving, setSaving] = useState(false);
  const { dateTime } = useClock();
  const allowed = !!me && (isOwnerAccount(me) || device.ownerId === me.id);
  if (!allowed && !device.expiresAt) return null;
  const help = device.expiresAt
    ? `Paired until ${dateTime(device.expiresAt)}, then removed. Remote Host asks before each connection.`
    : "Stays paired until someone removes it.";
  return (
    <SettingRow label="Remove automatically" help={help}>
      {allowed && (
        <Select aria-label="Remove automatically" className="w-48" disabled={saving} placeholder={device.expiresAt ? "Change" : "Never"}
          items={device.expiresAt ? CHOICES : REMOVE_AFTER} value={null}
          onValueChange={async value => {
            if (typeof value !== "string" || !(value in REMOVE_AFTER)) return;
            if (value === "never" && !device.expiresAt) return;
            setSaving(true);
            await run(() => backend.setDeviceExpiry(device.id, value as RemoveAfter), "Couldn't change when it's removed",
              value === "never" ? "Computer kept" : `Computer removed after ${REMOVE_AFTER[value as RemoveAfter].toLowerCase()}`);
            setSaving(false);
          }} />
      )}
    </SettingRow>
  );
}
