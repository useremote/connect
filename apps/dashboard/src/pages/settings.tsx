import { useEffect, useState } from "react";
import { defaultGlobalSettings, defaultSessionSettings, type PersonalSettings, type ServerSettings, type SettingValue } from "../lib/types";
import { actions, toasts, useStore } from "../lib/store";
import { isAdmin } from "../lib/access";
import { isOwnerAccount } from "../lib/owner";
import { changeSetting, connectAccessOptions, globalFields, personalFields, sessionFields } from "../lib/settings";
import { focusTimingsProblem } from "../lib/stream-focus";
import { NoMatches, PageHeader, SaveBar, SearchInput, SettingRow, SettingsGroup, SettingsSearchScope, SettingsSection } from "../components/common";
import { ScopeSettings } from "../components/scope-settings";
import { UpdateChannelSection } from "../components/update";
import { TransferOwnership } from "../components/transfer-ownership";
import { AppShell } from "../components/shell";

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
const serverDescriptions = { "Stream defaults": "New browsers and devices start with these." };
const ownershipLabels = ["Ownership", "Transfer ownership", "Hand this server to another account. You become an Admin."];
const words = (fields: typeof personal) => fields.flatMap(f => [f.section, f.label, f.help ?? "", f.tip ?? ""]);
const personalWords = words(personal);
const serverWords = [...words(serverFields), ...ownershipLabels, "Updates", "Update channel", "Installed version"];

// ---------- general ----------

/**
 * One page, one Save. Your preferences and the server's settings are stored apart and only admins may change the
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
  // Users never see Admin Control as a default.
  const levels = connectAccessOptions(admin);
  const personalForRole = personal.map(f => f.key === "connect_access" ? { ...f, options: f.options?.filter(([value]) => levels.includes(String(value))) } : f);
  useEffect(() => setPreferences(savedPreferences), [savedPreferences]);
  useEffect(() => setDraft(saved), [saved]);
  const edits = Object.fromEntries(Object.entries(preferences).filter(([key, value]) => value !== savedPreferences[key as keyof PersonalSettings]));
  const preferencesChanged = Object.keys(edits).length > 0;
  const serverChanged = admin && (Object.keys(draft) as (keyof ServerSettings)[]).some((k) => draft[k] !== saved[k]);
  const [query, setQuery] = useState("");
  const q = query.trim().toLowerCase();
  const matches = (list: string[]) => !q || list.some(l => l.toLowerCase().includes(q));
  const personalMatch = matches(personalWords);
  const serverMatch = matches(serverWords);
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
    <div className="grid w-full max-w-[800px] grid-cols-[minmax(0,1fr)] gap-10">
      <SearchInput label="Search settings" value={query} onChange={setQuery} className="w-full max-w-80" />
      {q && !personalMatch && !serverMatch && <NoMatches query={query} />}
      {personalMatch && <SettingsGroup id="personal-settings" title="Your preferences" description="Only for your account.">
        <ScopeSettings fields={personalForRole} values={preferences} query={query} onChange={setPreference}
          defaults={defaults} onResetMany={entries => setPreferences(p => ({ ...p, ...entries }))} showNoMatches={false} />
      </SettingsGroup>}
      {serverMatch && <SettingsGroup id="server-settings" title="Server" description={admin ? "For everyone on this server." : "Only admins can change server settings."}>
        <ScopeSettings locked={!admin} fields={serverFields} values={draft} query={query} onChange={setServer} descriptions={serverDescriptions}
          defaults={defaultGlobalSettings} onResetMany={entries => setDraft(d => ({ ...d, ...entries }))} showNoMatches={false}
          extra={<UpdateChannelSection locked={!admin} />} />
        {owner && (
          <SettingsSearchScope query={query}>
            <SettingsSection title="Ownership" labels={ownershipLabels}>
              <SettingRow label="Transfer ownership" help="Hand this server to another account. You become an Admin.">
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
