import { useEffect, useRef, useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { Select } from "@cloudflare/kumo/components/select";
import { Table } from "@cloudflare/kumo/components/table";
import { CommandIcon, PlusIcon, TrashIcon, XIcon } from "@phosphor-icons/react";
import { Keys as KeyChips } from "@remote/ui/keys";
import { actions, useStore } from "../lib/store";
import {
  bindingError, bindingsOf, builtInShortcuts, comboById, combos, freeTrigger, maxBindings, serializeBindings, triggers, type Binding,
} from "../lib/shortcuts";
import type { ViewerStats } from "../lib/stream";
import { Row, SettingsSection } from "./common";

/** Whether this session lets the viewer send key combinations: Control with elevated keys. */
export function useCanSendKeys(deviceId: string) {
  return useStore(s => {
    const stats = s.streamStats[deviceId] as ViewerStats | undefined;
    return stats?.phase === "Connected" && stats.access !== "view" && stats.permissions?.input === true && stats.permissions?.elevated === true;
  });
}

/** A shortcut as chips, or plain text for a row that is not a key (such as "Click the picture"). */
function Keys({ children }: { children: string }) {
  return /\s/.test(children) ? <>{children}</> : <KeyChips keys={children} />;
}

const triggerLabel = (id: string) => triggers.find(t => t.id === id)?.label ?? id;

/** Every shortcut the session offers: the page's own, then this browser's remote shortcuts for the device. */
export function ShortcutReferenceDialog({ open, onOpenChange, deviceId }: { open: boolean; onOpenChange: (o: boolean) => void; deviceId: string }) {
  const settings = useStore(s => s.sessionSettings[deviceId] ?? s.sessionDefaults);
  const canSend = useCanSendKeys(deviceId);
  const bindings = bindingsOf(settings);
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog size="xl" className="flex max-h-[min(672px,calc(100svh-96px))] flex-col p-0">
        <div className="flex items-start justify-between gap-4 px-8 pt-7 pb-5">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">Keyboard shortcuts</Dialog.Title>
            <Dialog.Description className="text-base text-kumo-subtle">
              Press ? outside the picture to open this list. Change your remote shortcuts in Session settings.
            </Dialog.Description>
          </div>
          <Button variant="ghost" shape="square" aria-label="Close" icon={<XIcon />} onClick={() => onOpenChange(false)} />
        </div>
        <div className="grid min-h-0 flex-1 gap-6 overflow-y-auto border-t border-kumo-hairline px-8 py-5">
          <section className="grid gap-2.5" aria-labelledby="shortcuts-session">
            <h3 id="shortcuts-session" className="text-base font-semibold">In this session</h3>
            <div className="overflow-x-auto">
              <Table aria-label="Session shortcuts">
                <Table.Header>
                  <Table.Row>
                    <Table.Head>Keys</Table.Head>
                    <Table.Head>What it does</Table.Head>
                    <Table.Head>Where</Table.Head>
                  </Table.Row>
                </Table.Header>
                <Table.Body>
                  {builtInShortcuts.map(s => (
                    <Table.Row key={s.keys}>
                      <Table.Cell><Keys>{s.keys}</Keys></Table.Cell>
                      <Table.Cell>{s.does}</Table.Cell>
                      <Table.Cell>{s.where}</Table.Cell>
                    </Table.Row>
                  ))}
                </Table.Body>
              </Table>
            </div>
          </section>
          <section className="grid gap-2.5" aria-labelledby="shortcuts-remote">
            <div className="grid gap-1">
              <h3 id="shortcuts-remote" className="text-base font-semibold">Your remote shortcuts</h3>
              <p className="text-base text-kumo-subtle">
                Press the key while the picture has focus and the computer receives the combination. Anything else you type goes through unchanged.
              </p>
            </div>
            {bindings.length === 0 ? (
              <p className="text-base text-kumo-subtle">None set.</p>
            ) : (
              <div className="overflow-x-auto">
                <Table aria-label="Remote shortcuts">
                  <Table.Header>
                    <Table.Row>
                      <Table.Head>Key</Table.Head>
                      <Table.Head>Sends to the computer</Table.Head>
                      <Table.Head>Status</Table.Head>
                    </Table.Row>
                  </Table.Header>
                  <Table.Body>
                    {bindings.map(b => {
                      const combo = comboById(b.action);
                      return (
                        <Table.Row key={b.trigger}>
                          <Table.Cell><Keys>{triggerLabel(b.trigger)}</Keys></Table.Cell>
                          <Table.Cell>{combo?.label} <Keys>{b.action}</Keys></Table.Cell>
                          <Table.Cell>{canSend ? "Ready" : "Needs a Control session with elevated keys"}</Table.Cell>
                        </Table.Row>
                      );
                    })}
                  </Table.Body>
                </Table>
              </div>
            )}
          </section>
        </div>
        <div className="flex justify-end border-t border-kumo-hairline px-4 py-4 sm:px-8">
          <Button variant="primary" onClick={() => onOpenChange(false)}>Done</Button>
        </div>
      </Dialog>
    </Dialog.Root>
  );
}

/**
 * Edits the list of remote shortcuts. Changes are held in a draft; a list with a repeated key is never saved
 * and says why next to the rows. Saving also clears the old single shortcut so only the list is in force.
 */
export function ShortcutSettings({ deviceId, onReference }: { deviceId: string; onReference: () => void }) {
  const settings = useStore(s => s.sessionSettings[deviceId] ?? s.sessionDefaults);
  const canSend = useCanSendKeys(deviceId);
  const stored = serializeBindings(bindingsOf(settings));
  const [rows, setRows] = useState<Binding[]>(() => bindingsOf(settings));
  const lastSaved = useRef(stored);
  // Settings changed elsewhere (Cancel, reset, import): follow them.
  useEffect(() => {
    if (stored !== lastSaved.current) {
      lastSaved.current = stored;
      setRows(bindingsOf(settings));
    }
  }, [stored]);
  const error = bindingError(rows);

  const update = (next: Binding[]) => {
    setRows(next);
    if (bindingError(next)) return;
    lastSaved.current = serializeBindings(next);
    actions.setSessionSetting(deviceId, "shortcut_bindings", lastSaved.current);
    actions.setSessionSetting(deviceId, "shortcut_key", "off");
  };
  const triggerItems = Object.fromEntries(triggers.map(t => [t.id, t.label]));
  const actionItems = Object.fromEntries(combos.map(c => [c.id, {
    label: `${c.label} (${c.id})`,
    ...(c.id === "Ctrl+Alt+Del" && !canSend ? { disabled: true, disabledReason: "Needs a Control session with elevated keys." } : {}),
  }]));
  const warn = rows.map(b => comboById(b.action)?.warning).find(Boolean);

  return (
    <SettingsSection title="Remote shortcuts" labels={["Remote shortcuts", "Keyboard shortcut reference", "Send to host", "Add a shortcut"]}>
      <Row className="flex-wrap">
        <p className="min-w-0 flex-1 basis-48 text-sm text-kumo-subtle">
          Control with elevated keys only. A key you pick here is taken from the computer while the picture has focus, so choose one you do not need there.
          Browser and system shortcuts such as F5, F11 and F12 are not offered.
        </p>
      </Row>
      {rows.map((b, i) => (
        <Row key={i} className="flex-wrap">
          <Select aria-label={`Shortcut ${i + 1} key`} className="w-36" value={b.trigger} items={triggerItems}
            onValueChange={v => update(rows.map((r, j) => (j === i ? { ...r, trigger: String(v) } : r)))} />
          <span aria-hidden className="text-sm text-kumo-subtle">sends</span>
          <Select aria-label={`Shortcut ${i + 1} sends`} className="w-64" value={b.action} items={actionItems}
            onValueChange={v => update(rows.map((r, j) => (j === i ? { ...r, action: String(v) } : r)))} />
          <span className="flex-1" />
          <Button variant="ghost" shape="square" aria-label={`Remove shortcut ${i + 1}`} icon={<TrashIcon />}
            onClick={() => update(rows.filter((_, j) => j !== i))} />
        </Row>
      ))}
      {rows.length === 0 && <Row><span className="text-base text-kumo-subtle">No remote shortcuts.</span></Row>}
      {error && <Row><p role="alert" className="text-base text-kumo-danger">{error} This change is not saved.</p></Row>}
      {!error && warn && <Row><p className="text-sm text-kumo-subtle">{warn}</p></Row>}
      <Row className="flex-wrap">
        <Button icon={<PlusIcon />} disabled={rows.length >= maxBindings || !freeTrigger(rows)}
          onClick={() => update([...rows, { trigger: freeTrigger(rows) ?? "F8", action: "Alt+Tab" }])}>
          Add a shortcut
        </Button>
        {rows.length >= maxBindings && <span className="text-sm text-kumo-subtle">Up to {maxBindings} shortcuts.</span>}
        <span className="flex-1" />
        <Button variant="ghost" icon={<CommandIcon />} onClick={onReference}>Keyboard shortcut reference</Button>
      </Row>
    </SettingsSection>
  );
}
