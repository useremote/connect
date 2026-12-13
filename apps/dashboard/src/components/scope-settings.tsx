import { useEffect, useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { Input } from "@cloudflare/kumo/components/input";
import { Select } from "@cloudflare/kumo/components/select";
import { Switch } from "@cloudflare/kumo/components/switch";
import { isActive, sectionsOf, unavailable, type Field } from "../lib/settings";
import type { SettingValue } from "../lib/types";
import { NoMatches, SettingRow, SettingsSearchScope, SettingsSection } from "./common";

function NumberControl({ field, value, disabled, onChange }: { field: Field; value: number; disabled: boolean; onChange: (v: number) => void }) {
  const scale = field.scale ?? 1;
  const shown = String(+(value / scale).toFixed(2));
  const [text, setText] = useState(shown);
  useEffect(() => setText(shown), [shown]);
  const parsed = Number(text);
  const whole = scale === 1 && (field.step ?? 1) >= 1;
  const bad = text.trim() === "" || !Number.isFinite(parsed) || parsed < (field.min ?? -Infinity) || parsed > (field.max ?? Infinity) || (whole && !Number.isInteger(parsed));
  return (
    <div className="flex items-center gap-2">
      <Input
        aria-label={field.label}
        type="number"
        inputMode={whole ? "numeric" : "decimal"}
        className="w-28"
        min={field.min}
        max={field.max}
        step={field.step}
        disabled={disabled}
        value={text}
        error={bad ? `Enter ${whole ? "a whole number" : "a number"} from ${field.min} to ${field.max}.` : undefined}
        onChange={(e) => {
          const next = e.currentTarget.value;
          setText(next);
          const n = Number(next);
          const ok = next.trim() !== "" && Number.isFinite(n) && n >= (field.min ?? -Infinity) && n <= (field.max ?? Infinity) && (!whole || Number.isInteger(n));
          if (ok) onChange(Math.round(n * scale * 1000) / 1000);
        }}
        onBlur={() => bad && setText(shown)}
      />
      {field.unit && <span className="w-9 text-sm text-kumo-subtle">{field.unit}</span>}
    </div>
  );
}

function Control({ field, value, disabled, onChange }: { field: Field; value: SettingValue; disabled: boolean; onChange: (v: SettingValue) => void }) {
  if (field.control === "switch") return <Switch aria-label={field.label} checked={value as boolean} disabled={disabled} onCheckedChange={onChange} />;
  if (field.control === "select") {
    const options = field.options ?? [];
    return (
      <Select
        aria-label={field.label}
        className="w-56"
        disabled={disabled}
        value={String(value)}
        onValueChange={(v) => onChange(options.find(([o]) => String(o) === v)?.[0] ?? (v as string))}
        items={Object.fromEntries(options.map(([o, label]) => [String(o), label]))}
      />
    );
  }
  if (field.control === "number") return <NumberControl field={field} value={value as number} disabled={disabled} onChange={onChange} />;
  return <Input aria-label={field.label} className="w-56" placeholder={field.placeholder} maxLength={field.maxLength} disabled={disabled} value={value as string} onChange={(e) => onChange(e.currentTarget.value)} />;
}

/** The popup for a scope that has nothing to configure. */
export function NoSettingsDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (o: boolean) => void }) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog size="sm" className="grid gap-6 p-8">
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">No settings found.</Dialog.Title>
          <Dialog.Description className="text-base text-kumo-subtle">There is nothing to change here.</Dialog.Description>
        </div>
        <div className="flex justify-end">
          <Button variant="primary" onClick={() => onOpenChange(false)}>
            OK
          </Button>
        </div>
      </Dialog>
    </Dialog.Root>
  );
}

/**
 * Every control of one scope, in sections. `values` is the flat object of the scope and `onChange`
 * receives one key at a time. A scope without fields opens the "No settings found." popup.
 */
export function ScopeSettings({ fields, values, onChange, query, columns = 2 }: { fields: Field[]; values: Record<string, SettingValue>; onChange: (key: string, value: SettingValue) => void; query: string; columns?: 1 | 2 }) {
  const [popup, setPopup] = useState(fields.length === 0);
  useEffect(() => setPopup(fields.length === 0), [fields.length]);
  const sections = sectionsOf(fields);
  const q = query.trim().toLowerCase();
  const anyMatch = !q || sections.some((s) => s.title.toLowerCase().includes(q) || s.fields.some((f) => `${f.label} ${f.help ?? ""}`.toLowerCase().includes(q)));

  if (fields.length === 0)
    return (
      <>
        <div className="rounded-lg border border-dashed border-kumo-line px-6 py-10 text-center text-base text-kumo-subtle">No settings found.</div>
        <NoSettingsDialog open={popup} onOpenChange={setPopup} />
      </>
    );
  if (!anyMatch) return <NoMatches query={query} />;

  const half = Math.ceil(sections.length / 2);
  const cols = columns === 2 ? [sections.slice(0, half), sections.slice(half)] : [sections];
  return (
    <SettingsSearchScope query={query}>
      <div className={columns === 2 ? "grid items-start gap-6 lg:grid-cols-2" : "grid gap-6"}>
        {cols.map((col, i) => (
          <div key={i} className="grid content-start gap-6">
            {col.map((s) => (
              <SettingsSection key={s.title} title={s.title} labels={s.fields.flatMap((f) => [f.label, f.help ?? ""])}>
                {s.fields.map((f) => {
                  const reason = unavailable(f);
                  return (
                    <SettingRow key={f.key} label={f.label} help={reason ?? f.help}>
                      <Control field={f} value={values[f.key]} disabled={!!reason || !isActive(f, values)} onChange={(v) => onChange(f.key, v)} />
                    </SettingRow>
                  );
                })}
              </SettingsSection>
            ))}
          </div>
        ))}
      </div>
    </SettingsSearchScope>
  );
}
