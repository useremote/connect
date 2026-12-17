import { Switch } from "@cloudflare/kumo/components/switch";
import type { Device, DevicePolicy } from "../lib/types";
import { SettingRow, SettingsSection } from "./common";

const defaults: DevicePolicy = {
  requireApproval: false,
  privacy: { clipboard: true, files: true, audio: true, elevated: true },
};

export type PolicyKey = keyof DevicePolicy["privacy"] | "requireApproval";
export type PolicyValues = Record<PolicyKey, boolean>;

const fields: ReadonlyArray<{ key: PolicyKey; label: string; help?: string; tip?: string }> = [
  { key: "requireApproval", label: "Require session approval", help: "Users wait for an Owner or Admin to approve each session." },
  { key: "clipboard", label: "Allow clipboard sync" },
  { key: "files", label: "Allow file transfers" },
  { key: "audio", label: "Share device audio" },
  { key: "elevated", label: "Allow elevated keys", tip: "Ctrl+Alt+Del and other keys Windows keeps for itself." },
];

export const policyLabels = ["Access", ...fields.flatMap(({ label, help, tip }) => [label, help ?? "", tip ?? ""])];

/** The device's saved policy as flat switches. */
export function policyValues(device: Device): PolicyValues {
  const policy = device.policy ?? defaults;
  return { requireApproval: policy.requireApproval, ...policy.privacy };
}

export const policyFrom = ({ requireApproval, ...privacy }: PolicyValues): DevicePolicy => ({ requireApproval, privacy });

/** Who may connect and what a session may share. The device page saves it with its other settings. */
export function DevicePolicySettings({ values, onChange, locked = false }: { values: PolicyValues; onChange: (key: PolicyKey, on: boolean) => void; locked?: boolean }) {
  return (
    <SettingsSection title="Access" labels={policyLabels}>
      {fields.map(({ key, label, help, tip }) => (
        <SettingRow key={key} label={label} help={help} tip={tip}>
          <Switch aria-label={label} checked={values[key]} disabled={locked} onCheckedChange={checked => onChange(key, checked)} />
        </SettingRow>
      ))}
    </SettingsSection>
  );
}
