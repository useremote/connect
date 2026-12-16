import { useEffect, useState } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Button } from "@cloudflare/kumo/components/button";
import { Tabs } from "@cloudflare/kumo/components/tabs";
import { defaultGlobalSettings, type ServerSettings } from "../lib/types";
import { navigate } from "../lib/router";
import { actions, useStore } from "../lib/store";
import { changeSetting, globalFields } from "../lib/settings";
import { Card, PageHeader, Row, SearchInput, SectionHeading } from "../components/common";
import { NotAvailable } from "../components/dialogs";
import { ScopeSettings } from "../components/scope-settings";
import { UpdateChannelSection } from "../components/update";
import { AppShell } from "../components/shell";

type Tab = "general" | "health";

export function SettingsPage({ tab }: { tab: Tab }) {
  return (
    <AppShell crumbs={[{ label: "Settings" }]}>
      <PageHeader title="Settings" description="Applies to every device and user on this server." />
      <Tabs
        variant="underline"
        value={tab}
        onValueChange={(v) => navigate(v === "general" ? "/settings" : `/settings/${v}`)}
        tabs={[
          { value: "general", label: "General" },
          { value: "health", label: "Health" },
        ]}
        listClassName="w-full border-b border-kumo-line"
      />
      {tab === "general" ? <General /> : <Health />}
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

// ---------- health ----------

function Health() {
  const services = useStore(s => s.services);
  const hostInfo = useStore(s => s.hostInfo);
  return (
    <>
      <section className="grid gap-3">
        <SectionHeading title="Dashboard" />
        <Card>
          {services.map(service => (
            <Row key={service.id} className="flex-wrap gap-y-2 py-3">
              <span className="flex-1">{service.name} {service.version}</span>
              <Badge appearance="dot" variant="success">Running</Badge>
              <span className="text-kumo-subtle">Up {service.uptime}</span>
              <NotAvailable reason="Not available yet in Remote. Restart the dashboard through your hosting service.">
                <Button disabled>Restart</Button>
              </NotAvailable>
            </Row>
          ))}
        </Card>
      </section>
      <section className="grid gap-3">
        <SectionHeading title="Streaming" />
        <Card>
          {hostInfo.map(([k, v]) => (
            <Row key={k} className="justify-between">
              <span className="text-kumo-subtle">{k}</span>
              <span>{v}</span>
            </Row>
          ))}
        </Card>
      </section>
    </>
  );
}
