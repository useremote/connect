import { useEffect, useState } from "react";
import { defaultGlobalSettings, defaultSessionSettings, type PersonalSettings, type ServerSettings, type SettingValue } from "../lib/types";
import { actions, toasts, useStore } from "../lib/store";
import { isAdmin } from "../lib/access";
import { isOwnerAccount } from "../lib/owner";
import { automaticReset, changeSetting, connectAccessOptions, globalFields, overrideNotes, personalFields, sessionFields } from "../lib/settings";
import { focusTimingsProblem } from "../lib/stream-focus";
import { NoMatches, PageHeader, SaveBar, SearchInput, SettingRow, SettingsGroup, SettingsSearchScope, SettingsSection } from "../components/common";
import { ScopeSettings } from "../components/scope-settings";
import { UpdateChannelSection } from "../components/update";
import { TransferOwnership } from "../components/transfer-ownership";
import { AppShell } from "../components/shell";
import { Button } from "@cloudflare/kumo/components/button";
import { Switch } from "@cloudflare/kumo/components/switch";
import { backend } from "../lib/backend";
import { run } from "../lib/store";
import { StethoscopeIcon } from "@phosphor-icons/react";
import { navigate } from "../lib/router";

export function SettingsPage() {
  return (
    <AppShell crumbs={[{ label: "Settings" }]}>
      <PageHeader title="Settings" />
      <General />
    </AppShell>
  );
}

const personal = [...personalFields, ...sessionFields];
const defaults: PersonalSettings = { ...defaultSessionSettings, theme: "dark", clock: "12h", check_updates: false, fullscreen_on_start: false, connect_access: "view" };
const serverFields = globalFields.filter(field => field.key !== "check_updates" && field.key !== "fullscreen_on_start");
const ownershipLabels = ["Ownership", "Transfer ownership"];
const addingLabels = ["Adding devices", "Admins can add devices"];
const diagnosticsLabels = ["Diagnostics", "Server diagnostics", "Run tests", "Troubleshoot"];
const words = (fields: typeof personal) => fields.flatMap(f => [f.section, f.label, f.help ?? "", f.tip ?? ""]);
const personalWords = words(personal);
const serverWords = [...words(serverFields), ...ownershipLabels, ...addingLabels, ...diagnosticsLabels, "Updates", "Update channel", "Installed version"];

// ---------- general ----------

/**
 * One page, one Save. Preferences and the server's settings are stored apart and only admins may change the
 * server's, but the page saves whatever changed in one go so nobody has to work out which button covers which row.
 */
function General() {
  const saved = useStore((s) => s.server);
  const admin = useStore((s) => isAdmin(s.me));
  const owner = useStore((s) => isOwnerAccount(s.me));
  const [draft, setDraft] = useState(saved);
  const savedPreferences = useStore(s => s.personal);
  const [preferences, setPreferences] = useState(savedPreferences);
  const [saving, setSaving] = useState(false);
  // Users never see Administrative as a default.
  const levels = connectAccessOptions(admin);
  const personalForRole = personal.filter(f => admin || f.key !== "check_updates").map(f => f.key === "connect_access" ? { ...f, options: f.options?.filter(([value]) => levels.includes(String(value))) } : f);
  useEffect(() => setPreferences(savedPreferences), [savedPreferences]);
  useEffect(() => setDraft(saved), [saved]);
  const edits = Object.fromEntries(Object.entries(preferences).filter(([key, value]) => value !== savedPreferences[key as keyof PersonalSettings]));
  const preferencesChanged = Object.keys(edits).length > 0;
  const serverChanged = admin && (Object.keys(draft) as (keyof ServerSettings)[]).some((k) => draft[k] !== saved[k]);
  const [query, setQuery] = useState("");
  const q = query.trim().toLowerCase();
  const matches = (list: string[]) => !q || list.some(l => l.toLowerCase().includes(q));
  const personalMatch = matches(personalWords);
  // Users have no server settings to see.
  const serverMatch = admin && matches(serverWords);
  const problem = serverChanged ? focusTimingsProblem(draft) : undefined;

  const setPreference = (key: string, value: SettingValue) => setPreferences(p => changeSetting(p, key, value));
  const setServer = (key: string, value: SettingValue) => setDraft(d => changeSetting(d, key, value));

  async function save() {
    setSaving(true);
    let ok = true;
    if (preferencesChanged) ok = (await actions.savePreferences(edits, true)) && ok;
    if (serverChanged) ok = (await actions.saveServer(draft, true)) && ok;
    setSaving(false);
    if (ok) toasts.add({ title: "Settings saved", timeout: 5000 });
  }

  return (
    <div className="mx-auto grid w-full max-w-[800px] grid-cols-[minmax(0,1fr)] gap-10">
      <SearchInput label="Search settings" value={query} onChange={setQuery} className="w-full max-w-80" />
      {q && !personalMatch && !serverMatch && <NoMatches query={query} />}
      {personalMatch && <SettingsGroup id="personal-settings" title="Preferences" forceOpen={!!q}>
        <ScopeSettings fields={personalForRole} values={preferences} query={query} onChange={setPreference}
          defaults={defaults} onResetMany={entries => setPreferences(p => ({ ...p, ...entries }))} showNoMatches={false} />
      </SettingsGroup>}
      {serverMatch && <SettingsGroup id="server-settings" title="Server" forceOpen={!!q}>
        <ScopeSettings fields={serverFields} values={draft} query={query} onChange={setServer}
          notes={overrideNotes(draft)} sectionResets={{ "Stream defaults": automaticReset }}
          defaults={defaultGlobalSettings} onResetMany={entries => setDraft(d => ({ ...d, ...entries }))} showNoMatches={false}
          extra={<UpdateChannelSection />} />
        {owner && (
          <SettingsSearchScope query={query}>
            <SettingsSection title="Diagnostics" labels={diagnosticsLabels}>
              <SettingRow label="Server diagnostics" help="Check that Remote Server is set up correctly and can be reached, and fix what can be fixed from here.">
                <Button icon={<StethoscopeIcon />} onClick={() => navigate("/settings/diagnostics")}>Run tests</Button>
              </SettingRow>
            </SettingsSection>
            <SettingsSection title="Adding devices" labels={addingLabels}>
              <AdminsAddDevices />
            </SettingsSection>
            <SettingsSection title="Ownership" labels={ownershipLabels}>
              <SettingRow label="Transfer ownership">
                <TransferOwnership />
              </SettingRow>
            </SettingsSection>
          </SettingsSearchScope>
        )}
      </SettingsGroup>}
      <SaveBar dirty={preferencesChanged || serverChanged} saving={saving} problem={problem} onSave={() => void save()}
        onDiscard={() => { setPreferences(savedPreferences); setDraft(saved); }} />
    </div>
  );
}

/** The Owner's choice, applied at once: whether Admins may create pairing codes. Turning it off withdraws theirs. */
function AdminsAddDevices() {
  const on = useStore(s => s.policies?.adminsAddDevices ?? true);
  const [saving, setSaving] = useState(false);
  return (
    <SettingRow label="Admins can add devices" help="Admins can create pairing codes in Add device. Off, only you can.">
      <Switch aria-label="Admins can add devices" checked={on} disabled={saving} onCheckedChange={async checked => {
        setSaving(true);
        await run(() => backend.savePolicies({ adminsAddDevices: checked }), "Couldn't change who can add devices",
          checked ? "Admins can add devices" : "Only you can add devices");
        setSaving(false);
      }} />
    </SettingRow>
  );
}
