import { useEffect, useRef, useState, type ReactNode } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Checkbox } from "@cloudflare/kumo/components/checkbox";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { Input } from "@cloudflare/kumo/components/input";
import type { ViewDisplay } from "@remote/shared/displays";

export type Placement = { id: string; x: number; y: number };

/**
 * The viewer's arrangement of the host's displays. It moves tiles in this viewer's own layout and nothing else:
 * `onApply` receives the new places and never reaches the host, so the computer's real display positions, sizes and
 * modes stay as they are. Anyone who can see the displays can arrange them, including View only sessions.
 */
export function DisplayLayout({ open, onOpenChange, displays, placed, hostPlaced, onApply, trigger }: {
  open: boolean; onOpenChange: (open: boolean) => void;
  displays: ViewDisplay[]; placed: Placement[];
  /** Where the host has each display, the layout "Reset" returns to. */
  hostPlaced: Placement[];
  onApply: (placed: Placement[]) => void;
  trigger?: ReactNode;
}) {
  const [rows, setRows] = useState<Placement[]>(placed);
  const [selection, select] = useState<string[]>([]);
  const drag = useRef<{ x: number; y: number; rows: Placement[]; ids: string[]; scale: number } | null>(null);
  useEffect(() => {
    if (!open) return;
    setRows(placed);
    select(displays.slice(0, 1).map(d => d.id));
    // Only when the dialog opens: edits in progress are never replaced by a layout that arrives meanwhile.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);
  const at = (id: string) => rows.find(r => r.id === id) ?? { id, x: 0, y: 0 };
  const boxes = displays.map(d => ({ d, ...at(d.id) }));
  const left = Math.min(0, ...boxes.map(b => b.x)), top = Math.min(0, ...boxes.map(b => b.y));
  const width = Math.max(1, ...boxes.map(b => b.x + b.d.width - left));
  const height = Math.max(1, ...boxes.map(b => b.y + b.d.height - top));
  const size = Math.max(width, height * 2);
  const current = selection.length === 1 ? at(selection[0]) : undefined;
  const changed = JSON.stringify(rows) !== JSON.stringify(placed);
  const move = (dx: number, dy: number, base = rows, ids = selection) =>
    setRows(base.map(r => ids.includes(r.id) ? { ...r, x: r.x + dx, y: r.y + dy } : r));
  const toggle = (id: string) => select(selection.includes(id) ? selection.filter(i => i !== id) : [id, ...selection]);
  return <>
    {trigger}
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog size="lg" className="max-h-[90svh] overflow-y-auto p-5">
        <Dialog.Title className="text-lg font-semibold">Arrange monitors</Dialog.Title>
        <Dialog.Description className="text-sm text-kumo-subtle">
          Drag a display or use the arrow keys. This only changes how the displays sit in your view. The computer's own display layout and settings stay as they are.
        </Dialog.Description>
        <form className="mt-4 grid gap-4 text-sm" onSubmit={e => {
          e.preventDefault();
          if (!changed) return;
          onApply(rows);
          onOpenChange(false);
        }}>
          <div className="relative aspect-[2/1] rounded-lg bg-kumo-recessed" data-testid="arrange-canvas">
            {boxes.map(({ d, x, y }) => <button key={d.id} type="button" aria-label={"Move " + d.label} aria-pressed={selection.includes(d.id)}
              className="absolute touch-none overflow-hidden rounded-md border border-kumo-line bg-kumo-base text-sm hover:bg-kumo-tint aria-pressed:bg-kumo-brand aria-pressed:text-white"
              style={{ left: (5 + 90 * (x - left + (size - width) / 2) / size) + "%",
                top: (5 + 180 * (y - top + (size / 2 - height) / 2) / size) + "%",
                width: 90 * d.width / size + "%", height: 180 * d.height / size + "%" }}
              onPointerDown={e => {
                if (e.button !== 0 || e.shiftKey || e.ctrlKey || e.metaKey) return;
                const ids = selection.includes(d.id) ? selection : [d.id];
                select(ids);
                e.currentTarget.setPointerCapture(e.pointerId);
                drag.current = { x: e.clientX, y: e.clientY, rows, ids, scale: size / (e.currentTarget.parentElement!.clientWidth * .9) };
              }}
              onPointerMove={e => {
                const g = drag.current;
                if (g && e.currentTarget.hasPointerCapture(e.pointerId)) move(Math.round((e.clientX - g.x) * g.scale), Math.round((e.clientY - g.y) * g.scale), g.rows, g.ids);
              }}
              onLostPointerCapture={() => { drag.current = null; }}
              onClick={e => { if (!e.detail || e.shiftKey || e.ctrlKey || e.metaKey) toggle(d.id); }}
              onKeyDown={e => {
                const delta = ({ ArrowUp: [0, -1], ArrowDown: [0, 1], ArrowLeft: [-1, 0], ArrowRight: [1, 0] } as Record<string, number[]>)[e.key];
                if (!delta) return;
                e.preventDefault();
                const ids = selection.includes(d.id) ? selection : [d.id];
                select(ids);
                const step = e.shiftKey ? 10 : 1;
                move(delta[0] * step, delta[1] * step, rows, ids);
              }}>{d.label.replace(/^(Virtual display|Display) /, "")}</button>)}
          </div>
          <div className="flex flex-wrap gap-x-4 gap-y-2">{displays.map(d => <Checkbox key={d.id} label={d.label}
            checked={selection.includes(d.id)} onCheckedChange={() => toggle(d.id)} />)}</div>
          {current && <div className="grid grid-cols-2 gap-3">
            {(["x", "y"] as const).map(key => <Input key={key} type="number" required label={key === "x" ? "Left" : "Top"}
              min={-32767} max={32767} value={Number.isFinite(current[key]) ? current[key] : ""}
              onChange={e => {
                const n = e.currentTarget.valueAsNumber || 0;
                move(key === "x" ? n - current.x : 0, key === "y" ? n - current.y : 0);
              }} />)}
          </div>}
          <div className="flex items-center justify-between gap-2">
            <Button type="button" variant="ghost" disabled={JSON.stringify(rows) === JSON.stringify(hostPlaced)} onClick={() => setRows(hostPlaced)}>Reset to the computer's layout</Button>
            <div className="flex gap-2">
              <Button type="button" variant="secondary" onClick={() => onOpenChange(false)}>Cancel</Button>
              <Button type="submit" variant="primary" disabled={!changed}>Apply</Button>
            </div>
          </div>
        </form>
      </Dialog>
    </Dialog.Root>
  </>;
}
