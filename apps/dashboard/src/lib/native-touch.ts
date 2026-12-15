// Fingers as the remote computer's own touch screen (Touch input: Native touch). Each finger becomes one
// engine line per event, `touch <down|move|up|cancel> <id> <x> <y> [pressure]` (remote-engine input.h), with
// x and y in the absolute mouse path's 0..10000 units. No DOM here, so the server tests can hold it.

/**
 * Whether fingers go as native touch: the setting asks for it and the computer said, when the stream started, that its
 * Remote and engine take it. An older computer drops touch lines, so its fingers stay on mouse emulation.
 */
export const nativeTouchOn = (setting: string, hostSupports: boolean | undefined) => setting === "native" && hostSupports === true;

/** Contacts the engine takes at once, numbered 0..MAX_CONTACTS-1. */
export const MAX_CONTACTS = 10;

/** Whether a point lands on the picture itself, not the bars around it, for the canvas's object-fit (see pointerTarget). */
export function onPicture(clientX: number, clientY: number, rect: { left: number; top: number; width: number; height: number }, width: number, height: number, cover: boolean) {
  const scale = (cover ? Math.max : Math.min)(rect.width / width, rect.height / height);
  const inside = (p: number, size: number, pixels: number) => {
    const f = .5 + (p - size / 2) / (pixels * scale);
    return Number.isFinite(f) && f >= 0 && f <= 1;
  };
  return inside(clientX - rect.left, rect.width, width) && inside(clientY - rect.top, rect.height, height);
}

/** The browser's pressure as the engine's 0..1024, or 0 for unknown. 0.5 is what a screen that measures none reports. */
export function touchPressure(pressure: number) {
  if (!Number.isFinite(pressure) || pressure <= 0 || pressure === .5) return 0;
  return Math.max(1, Math.min(1024, Math.round(pressure * 1024)));
}

type Slot = { id: number; x: number; y: number };

/**
 * The fingers this page gives the remote computer, each by the smallest free number. An eleventh finger, or one
 * put down over the bars around the picture, is ignored until it lifts. A finger cancelled here (input lost,
 * the canvas left) stays ignored until it lifts too: a cancelled contact never comes back mid-touch.
 */
export class NativeTouches {
  private slots = new Map<number, Slot>();
  private ignored = new Set<number>();
  private send: (line: string) => void;
  constructor(send: (line: string) => void) {
    this.send = send;
  }

  /** Whether the pointer is this object's: sent as a contact, or ignored until it lifts. */
  owns(pointerId: number) {
    return this.slots.has(pointerId) || this.ignored.has(pointerId);
  }

  get anyDown() {
    return this.slots.size > 0;
  }

  /** A finger put down at (x, y), 0..10000; `inside` says whether it landed on the picture. */
  down(pointerId: number, x: number, y: number, pressure: number, inside: boolean) {
    if (this.owns(pointerId)) return;
    const id = this.freeId();
    if (id < 0 || !inside) {
      this.ignored.add(pointerId);
      return;
    }
    const slot = { id, x, y };
    this.slots.set(pointerId, slot);
    this.line("down", slot, pressure);
  }

  move(pointerId: number, x: number, y: number, pressure: number) {
    const slot = this.slots.get(pointerId);
    if (!slot || (slot.x === x && slot.y === y)) return;
    slot.x = x;
    slot.y = y;
    this.line("move", slot, pressure);
  }

  up(pointerId: number, x: number, y: number) {
    const slot = this.slots.get(pointerId);
    this.ignored.delete(pointerId);
    if (!slot) return;
    this.slots.delete(pointerId);
    slot.x = x;
    slot.y = y;
    this.line("up", slot, 0);
  }

  /** The browser took the finger back (pointercancel): cancelled where it last was. */
  cancel(pointerId: number) {
    const slot = this.slots.get(pointerId);
    this.ignored.delete(pointerId);
    if (!slot) return;
    this.slots.delete(pointerId);
    this.line("cancel", slot, 0);
  }

  /** Every contact cancelled, sent only when `send` is true; the fingers still down stay ignored until they lift. */
  cancelAll(send = true) {
    for (const [pointerId, slot] of this.slots) {
      if (send) this.line("cancel", slot, 0);
      this.ignored.add(pointerId);
    }
    this.slots.clear();
  }

  private freeId() {
    const used = new Set([...this.slots.values()].map(s => s.id));
    for (let id = 0; id < MAX_CONTACTS; id++) if (!used.has(id)) return id;
    return -1;
  }

  private line(phase: string, slot: Slot, pressure: number) {
    const p = touchPressure(pressure);
    this.send(`touch ${phase} ${slot.id} ${slot.x} ${slot.y}` + (p ? " " + p : ""));
  }
}
