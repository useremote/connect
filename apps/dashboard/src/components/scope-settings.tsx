import { useEffect, useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { Input } from "@cloudflare/kumo/components/input";
import { Select } from "@cloudflare/kumo/components/select";
import { Slider } from "@cloudflare/kumo/components/slider";
import { Switch } from "@cloudflare/kumo/components/switch";
import { Tooltip } from "@cloudflare/kumo/components/tooltip";
import { ArrowCounterClockwiseIcon } from "@phosphor-icons/react";
import { differingKeys, isActive, sectionsOf, unavailableKeys, type Field } from "../lib/settings";
import type { EncoderGpu, SettingValue } from "../lib/types";
import { ConfirmDialog, NoMatches, SettingRow, SettingsSearchScope, SettingsSection } from "./common";

/** Why the browser cannot use a control, or undefined when it can. */
function unavailable(field: Field): string | undefined {
  if (unavailableKeys.has(field.key)) return "Unavailable with the headless native host.";
  if (field.needs === "touch" && !(navigator.maxTouchPoints > 0)) return "This screen has no touch input.";
  if (field.needs === "tearing" && !(/chrome\/\d+/i.test(navigator.userAgent) && !/mobi|android|tablet/i.test(navigator.userAgent))) return "Only Chromium on a computer can do this.";
  if (field.needs === "microphone" && !navigator.mediaDevices?.getUserMedia) return "This browser cannot open a microphone.";
  return undefined;
}

function NumberControl({ field, value, disabled, onChange }: { field: Field; value: number; disabled: boolean; onChange: (v: number) => void }) {
  const scale = field.scale ?? 1;
  const shown = String(+(value / scale).toFixed(2));
  const [text, setText] = useState(shown);
  useEffect(() => setText(shown), [shown]);
  const parsed = Number(text);
  const whole = (field.step ?? 1) >= 1;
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

function Control({ field, value, disabled, onChange, gpus }: { field: Field; value: SettingValue; disabled: boolean; onChange: (v: SettingValue) => void; gpus?: EncoderGpu[] }) {
  if (field.key === "encoder_gpu") {
    // The computer's own GPU list, as its engine reports it. Same-named cards get their rank. A saved choice the
    // computer no longer lists stays visible, so the owner can see why Auto is used.
    const label = (g: { name: string; number: number }) => gpus && gpus.filter(o => o.name === g.name).length > 1 ? `${g.name} (${g.number})` : g.name;
    const items: Record<string, string> = { auto: "Auto" };
    for (const g of gpus ?? []) items[`${g.number}:${g.name}`] = `${label(g)}, ${g.codecs.map(c => c.toUpperCase()).join(", ")}`;
    const current = String(value);
    if (!(current in items)) items[current] = `${current.replace(/^\d+:/, "")} (not found, Auto is used)`;
    return <Select aria-label={field.label} className="w-56" disabled={disabled} value={current} items={items} onValueChange={v => onChange(String(v))} />;
  }
  if (field.key === "playback_volume")
    return (
      <Slider size="sm" className="w-56" min={field.min} max={field.max} step={field.step} disabled={disabled} value={value as number}
        format={{ style: "unit", unit: "percent", maximumFractionDigits: 0 }} getAriaLabel={() => field.label}
        onValueChange={v => onChange(Array.isArray(v) ? v[0] : (v as number))} />
    );
  if (field.key === "audio_source") {
    const source = String(value);
    const app = source.startsWith("app:");
    return (
      <div className="grid w-56 gap-2">
        <Select aria-label="Stream sound from" value={app ? "app" : source} disabled={disabled}
          items={{ all: "Everything", focused: "The app in focus", app: "One app" }}
          onValueChange={v => onChange(v === "app" ? "app:" : String(v))} />
        {app && <Input label="Executable name" placeholder="music.exe" value={source.slice(4)} maxLength={100} disabled={disabled}
          error={/^[a-z0-9_.-]{1,96}\.exe$/i.test(source.slice(4)) ? undefined : "Enter a file name ending in .exe, such as music.exe."}
          onChange={e => onChange("app:" + e.currentTarget.value)} />}
      </div>
    );
  }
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

/** Shown only while the field differs from its default; stays out of the layout flow's way when hidden. */
function FieldReset({ label, differs, disabled, onReset }: { label: string; differs: boolean; disabled: boolean; onReset: () => void }) {
  return (
    <Tooltip
      content="Reset to default"
      render={
        <Button
          variant="ghost"
          size="sm"
          shape="square"
          aria-label={`Reset ${label} to default`}
          icon={<ArrowCounterClockwiseIcon />}
          className={differs ? undefined : "invisible"}
          tabIndex={differs ? undefined : -1}
          disabled={disabled || !differs}
          onClick={onReset}
        />
      }
    />
  );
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
export function ScopeSettings({ fields, values, onChange, query, columns = 2, defaults, onResetMany, gpus }: { gpus?: EncoderGpu[]; fields: Field[]; values: Record<string, SettingValue>; onChange: (key: string, value: SettingValue) => void; query: string; columns?: 1 | 2; defaults?: Record<string, SettingValue>; onResetMany?: (entries: Record<string, SettingValue>) => void }) {
  const [resetting, setResetting] = useState<{ title: string; entries: Record<string, SettingValue> }>();
  const [popup, setPopup] = useState(fields.length === 0);
  useEffect(() => setPopup(fields.length === 0), [fields.length]);
  const sections = sectionsOf(fields.filter(field => !unavailableKeys.has(field.key)));
  const unavailableFields = fields.filter(field => unavailableKeys.has(field.key));
  const q = query.trim().toLowerCase();
  const anyMatch = !q || unavailableFields.some(f => f.label.toLowerCase().includes(q)) || sections.some((s) => s.title.toLowerCase().includes(q) || s.fields.some((f) => `${f.label} ${f.help ?? ""}`.toLowerCase().includes(q)));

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
              <SettingsSection key={s.title} title={s.title} labels={s.fields.flatMap((f) => [f.label, f.help ?? ""])}
                action={defaults && onResetMany ? (() => {
                  const keys = differingKeys(s.fields.filter(f => !unavailable(f)), values, defaults);
                  return (
                    <Button variant="ghost" size="sm" disabled={keys.length === 0} aria-label={`Reset ${s.title} section to defaults`}
                      onClick={() => setResetting({ title: s.title, entries: Object.fromEntries(keys.map(k => [k, defaults[k]])) })}>
                      Reset section
                    </Button>
                  );
                })() : undefined}>
                {s.fields.map((f) => {
                  const reason = unavailable(f);
                  return (
                    <SettingRow key={f.key} label={f.label} help={reason ?? f.help}>
                      {defaults && <FieldReset label={f.label} differs={Object.hasOwn(defaults, f.key) && values[f.key] !== defaults[f.key]} disabled={!!reason}
                        onReset={() => (onResetMany ?? ((e: Record<string, SettingValue>) => onChange(f.key, e[f.key])))({ [f.key]: defaults[f.key] })} />}
                      <Control field={f} value={values[f.key]} gpus={gpus} disabled={!!reason || !isActive(f, values)} onChange={(v) => onChange(f.key, v)} />
                    </SettingRow>
                  );
                })}
              </SettingsSection>
            ))}
          </div>
        ))}
      </div>
      <ConfirmDialog
        open={!!resetting}
        onOpenChange={o => !o && setResetting(undefined)}
        title={`Reset ${resetting?.title ?? ""} settings?`}
        description={`${Object.keys(resetting?.entries ?? {}).length} setting${Object.keys(resetting?.entries ?? {}).length === 1 ? "" : "s"} in this section go back to their defaults.`}
        confirm="Reset"
        tone="primary"
        onConfirm={() => resetting && onResetMany?.(resetting.entries)}
      />
      {unavailableFields.length > 0 && (
        <details open={!!q} className="text-base text-kumo-subtle">
          <summary className="cursor-pointer py-2 text-kumo-default">Unavailable on this host</summary>
          <p className="mb-2">These Moonlight Web settings need services outside the native stream.</p>
          <ul className="grid gap-1 sm:grid-cols-2">
            {unavailableFields.filter(f => !q || f.label.toLowerCase().includes(q)).map(f => <li key={f.key}>{f.label}</li>)}
          </ul>
        </details>
      )}
    </SettingsSearchScope>
  );
}
