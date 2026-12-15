import { useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Switch } from "@cloudflare/kumo/components/switch";
import { actions } from "../lib/store";
import type { Device, DevicePolicy } from "../lib/types";
import { Row, SettingRow, SettingsSection } from "./common";

const defaults: DevicePolicy = {
  requireApproval: false,
  privacy: { clipboard: true, files: true, audio: true, elevated: true },
};

type Field = keyof DevicePolicy["privacy"] | "requireApproval";
const fields: ReadonlyArray<{ key: Field; label: string; help?: string }> = [
  { key: "requireApproval", label: "Require session approval", help: "Ask the owner to approve a member’s connection before the session starts." },
  { key: "clipboard", label: "Allow clipboard sync" },
  { key: "files", label: "Allow file transfers", help: "Allow people with file transfer permission to exchange files with this device." },
  { key: "audio", label: "Share device audio" },
  { key: "elevated", label: "Allow elevated keys", help: "Allow Ctrl+Alt+Del and other elevated keys in Full Access sessions." },
];

const searchLabels = fields.flatMap(({ label, help }) => help ? [label, help] : [label]);

export function DevicePolicySettings({ device }: { device: Device }) {
  const [edits, setEdits] = useState<Partial<Record<Field, boolean>>>({});
  const [saving, setSaving] = useState(false);
  const policy = device.policy ?? defaults;
  const saved = { requireApproval: policy.requireApproval, ...policy.privacy };
  const next = { ...saved, ...edits };
  const dirty = fields.some(({ key }) => saved[key] !== next[key]);

  function edit(key: Field, checked: boolean) {
    setEdits(previous => {
      const changes = { ...previous };
      if (checked === saved[key]) delete changes[key];
      else changes[key] = checked;
      return changes;
    });
  }

  async function save() {
    if (!dirty || saving) return;
    setSaving(true);
    const { requireApproval, ...privacy } = next;
    if (await actions.saveDevicePolicy(device.id, { requireApproval, privacy })) setEdits({});
    setSaving(false);
  }

  return (
    <SettingsSection title="Privacy and approval" labels={searchLabels}>
      {fields.map(({ key, label, help }) => (
        <SettingRow key={key} label={label} help={help}>
          <Switch aria-label={label} checked={next[key]} disabled={saving} onCheckedChange={checked => edit(key, checked)} />
        </SettingRow>
      ))}
      <Row className="flex-wrap justify-end gap-2">
        <Button disabled={!dirty || saving} onClick={() => setEdits({})}>Discard changes</Button>
        <Button variant="primary" disabled={!dirty || saving} loading={saving} onClick={save}>Save policy</Button>
      </Row>
    </SettingsSection>
  );
}
