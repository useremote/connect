// Remote-desktop shortcuts: a local key that sends a key combination to the computer being controlled.
// Pure helpers only, so the stream client, the settings editor, the reference and the tests agree.

/**
 * Local keys a shortcut may use. Each is pressed on its own, because a modifier key is already on its
 * way to the computer by the time the second key arrives. Left out on purpose:
 *   F1 help, F3 find, F5 reload, F6 address bar, F10 menu bar, F11 full screen, F12 developer tools,
 *   and every Ctrl, Alt or Win combination (browser and system shortcuts; Ctrl+Alt is also AltGr on many layouts).
 */
export const triggers = [
  { id: "F7", label: "F7" },
  { id: "F8", label: "F8" },
  { id: "F9", label: "F9" },
  { id: "F2", label: "F2" },
  { id: "F4", label: "F4" },
  { id: "ScrollLock", label: "Scroll Lock" },
  { id: "Pause", label: "Pause" },
] as const;

export type TriggerId = (typeof triggers)[number]["id"];

export interface Combo {
  id: string;
  label: string;
  /** Windows virtual-key codes, pressed in order and released in reverse. Absent for Ctrl+Alt+Del, which has its own message. */
  codes?: readonly number[];
  /** Shown beside the choice when it needs care. */
  warning?: string;
}

/** What the viewer protocol can send. Every entry here works; the host takes any key code from 8 to 254. */
export const combos: readonly Combo[] = [
  { id: "Alt+Tab", label: "Switch apps", codes: [18, 9] },
  { id: "Alt+Shift+Tab", label: "Switch apps backwards", codes: [18, 16, 9] },
  { id: "Alt+F4", label: "Close the active window", codes: [18, 115], warning: "Closes the window in front on the computer." },
  { id: "Win", label: "Start menu", codes: [91] },
  { id: "Win+D", label: "Show the desktop", codes: [91, 68] },
  { id: "Win+E", label: "File Explorer", codes: [91, 69] },
  { id: "Win+R", label: "Run", codes: [91, 82] },
  { id: "Win+Shift+S", label: "Screen snip", codes: [91, 16, 83] },
  { id: "PrtSc", label: "Screenshot", codes: [44] },
  { id: "Ctrl+Esc", label: "Start menu (Ctrl+Esc)", codes: [17, 27] },
  { id: "Ctrl+Shift+Esc", label: "Task manager", codes: [17, 16, 27] },
  { id: "Ctrl+Alt+Del", label: "Security screen", warning: "Needs Full Access with elevated keys." },
  { id: "Win+L", label: "Lock screen", codes: [91, 76], warning: "Locks the computer. Sign in on it again to continue." },
];

export const comboById = (id: string) => combos.find(c => c.id === id);

export interface Binding {
  trigger: string;
  action: string;
}

export const maxBindings = 4;

const validTrigger = (id: unknown): id is string => triggers.some(t => t.id === id);
const validAction = (id: unknown): id is string => combos.some(c => c.id === id);

/** Stored bindings: a JSON list. Anything unknown or repeated is dropped, never trusted. */
export function parseBindings(raw: string): Binding[] {
  let data: unknown;
  try { data = JSON.parse(raw); } catch { return []; }
  if (!Array.isArray(data)) return [];
  const out: Binding[] = [];
  for (const item of data) {
    const { trigger, action } = (item ?? {}) as Partial<Binding>;
    if (validTrigger(trigger) && validAction(action) && !out.some(b => b.trigger === trigger) && out.length < maxBindings) out.push({ trigger, action });
  }
  return out;
}

export const serializeBindings = (bindings: readonly Binding[]) => JSON.stringify(bindings.map(({ trigger, action }) => ({ trigger, action })));

interface Stored {
  shortcut_bindings: string;
  shortcut_key: string;
  shortcut_action: string;
}

/**
 * The bindings in force. Settings saved before the list existed hold a single `shortcut_key` and
 * `shortcut_action`; while `shortcut_bindings` is still empty they become the first binding.
 * Once the list has been saved, even as `[]`, the old pair is ignored.
 */
export function bindingsOf(settings: Stored): Binding[] {
  if (settings.shortcut_bindings !== "") return parseBindings(settings.shortcut_bindings);
  return validTrigger(settings.shortcut_key) && validAction(settings.shortcut_action) ? [{ trigger: settings.shortcut_key, action: settings.shortcut_action }] : [];
}

/** The repeated trigger keys, or none. A list with any repeat is refused. */
export function duplicateTriggers(bindings: readonly Binding[]): string[] {
  return [...new Set(bindings.map(b => b.trigger).filter((t, i, all) => all.indexOf(t) !== i))];
}

export function bindingError(bindings: readonly Binding[]): string | undefined {
  const [dup] = duplicateTriggers(bindings);
  if (dup) return `${triggers.find(t => t.id === dup)?.label ?? dup} is already used by another shortcut. Choose a different key.`;
  if (bindings.some(b => !validTrigger(b.trigger) || !validAction(b.action))) return "Choose a key and what it sends.";
  return undefined;
}

/** The first unused trigger, for a new row. */
export const freeTrigger = (bindings: readonly Binding[]) => triggers.find(t => !bindings.some(b => b.trigger === t.id))?.id;

/**
 * The binding a key press triggers, if any. Only an unmodified key counts, and only while nothing else is
 * held, so ordinary typing, browser shortcuts and games keep working.
 */
export function bindingFor(bindings: readonly Binding[], key: { code: string; ctrlKey: boolean; altKey: boolean; metaKey: boolean; shiftKey: boolean }, held: number): Binding | undefined {
  if (key.ctrlKey || key.altKey || key.metaKey || key.shiftKey || held > 0) return undefined;
  return bindings.find(b => b.trigger === key.code);
}

/** The key codes of a combo in the order they go down, or "attention" for Ctrl+Alt+Del. */
export function comboKeys(id: string): readonly number[] | "attention" | undefined {
  if (id === "Ctrl+Alt+Del") return "attention";
  return comboById(id)?.codes;
}

/** The lines the viewer sends for a combo: presses in order, then releases in reverse. */
export function comboLines(id: string): string[] | undefined {
  const keys = comboKeys(id);
  if (keys === "attention") return ["attention"];
  if (!keys) return undefined;
  return [...keys.map(code => "down " + code), ...[...keys].reverse().map(code => "up " + code)];
}

export interface BuiltIn {
  keys: string;
  does: string;
  where: string;
}

/** The shortcuts the session page has of its own. */
export const builtInShortcuts: readonly BuiltIn[] = [
  { keys: "?", does: "Open this reference", where: "Outside the picture" },
  { keys: "Ctrl+K", does: "Open the command palette", where: "Anywhere" },
  { keys: "Ctrl+Shift+Alt+X", does: "Exit full screen. The computer does not receive the X", where: "Full screen" },
  { keys: "Hold Esc for 1 second", does: "Show the toolbar and free the mouse", where: "Full screen" },
  { keys: "Esc", does: "Goes to the computer. A single press does not leave full screen when the browser allows holding the key", where: "Full screen" },
  { keys: "Click the picture", does: "Hide the toolbar and, with Gaming mode, capture the mouse", where: "Full screen" },
];
