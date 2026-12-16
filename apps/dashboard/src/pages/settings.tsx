import { useEffect, useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { defaultGlobalSettings, type ServerSettings } from "../lib/types";
import { actions, useStore } from "../lib/store";
import { changeSetting, globalFields } from "../lib/settings";
import { PageHeader, SearchInput } from "../components/common";
import { ScopeSettings } from "../components/scope-settings";
import { UpdateChannelSection } from "../components/update";
import { AppShell } from "../components/shell";

export function SettingsPage() {
  return (
    <AppShell crumbs={[{ label: "Settings" }]}>
      <PageHeader title="Settings" />
      <General />
    </AppShell>
  );
}

// ---------- general ----------

function General() {
  const saved = useStore((s) => s.server);
  const isOwner = useStore((s) => s.me?.role === "Admin");
  const [draft, setDraft] = useState(saved);
  const [query, setQuery] = useState("");
  useEffect(() => setDraft(saved), [saved]);
  const dirty = (Object.keys(draft) as (keyof ServerSettings)[]).some((k) => draft[k] !== saved[k]);
  const fields = isOwner ? globalFields : [];

  return (
    <>
      {fields.length > 0 && <SearchInput label="Search settings" value={query} onChange={setQuery} className="w-full max-w-80" />}
      <ScopeSettings fields={fields} values={draft} query={query} onChange={(k, v) => setDraft(changeSetting(draft, k, v))} defaults={defaultGlobalSettings} onResetMany={entries => setDraft({ ...draft, ...entries })} />
      {fields.length > 0 && (
        <div className="flex justify-end gap-2">
          <Button disabled={!dirty} onClick={() => setDraft(saved)}>
            Cancel
          </Button>
          <Button variant="primary" disabled={!dirty} onClick={() => actions.saveServer(draft)}>
            Save changes
          </Button>
        </div>
      )}
      {isOwner && <UpdateChannelSection />}
    </>
  );
}
