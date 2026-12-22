import { useRef, useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { KeyboardIcon } from "@phosphor-icons/react";
import { sendInput } from "../lib/stream";
import { keyLines, tap, typeable } from "../lib/touch-keyboard";
import { toasts } from "../lib/store";

/** Never empty, so Backspace always has something to delete and the phone reports it. */
const PAD = "  ";

/** A button that brings up the phone's own keyboard and types what it produces on the computer. */
export function TouchKeyboard({ deviceId }: { deviceId: string }) {
  const field = useRef<HTMLTextAreaElement>(null);
  const last = useRef(PAD);
  const composing = useRef(false);
  const warned = useRef(false);
  const [open, setOpen] = useState(false);

  const reset = () => {
    const el = field.current;
    last.current = PAD;
    if (!el) return;
    el.value = PAD;
    el.setSelectionRange(PAD.length, PAD.length);
  };
  const read = () => {
    const value = field.current?.value ?? PAD;
    const added = value.slice(last.current.length);
    if (added && !typeable(added) && !warned.current) {
      warned.current = true;
      toasts.add({ title: "Some characters can't be typed from here", timeout: 5000 });
    }
    sendInput(deviceId, keyLines(last.current, value));
    last.current = value;
    // Resetting while a word is still being composed would break the phone's keyboard.
    if (!composing.current) reset();
  };

  return (
    <>
      <Button variant="ghost" shape="square" aria-label={open ? "Hide keyboard" : "Show keyboard"} aria-pressed={open}
        className={open ? "bg-kumo-tint" : undefined} icon={<KeyboardIcon />}
        // Keeps the field focused, so the second tap closes the keyboard instead of reopening it.
        onPointerDown={e => e.preventDefault()}
        onClick={() => {
          // Focus has to happen inside the tap, or a phone does not raise its keyboard.
          if (open) field.current?.blur();
          else {
            reset();
            field.current?.focus();
          }
        }} />
      <textarea ref={field} aria-label="Type on the computer" data-touch-keyboard rows={1} autoComplete="off" autoCapitalize="none" autoCorrect="off" spellCheck={false}
        // Off screen, not hidden: a hidden field takes no keyboard. 16px keeps iOS from zooming to it.
        className="pointer-events-none fixed top-0 left-0 size-px text-[16px] opacity-0" tabIndex={-1}
        onFocus={() => { setOpen(true); reset(); }}
        onBlur={() => { composing.current = false; setOpen(false); }}
        onInput={read}
        onCompositionStart={() => { composing.current = true; }}
        onCompositionEnd={() => { composing.current = false; read(); }}
        onKeyDown={e => {
          // Keys a hardware keyboard or the phone reports by name. Text arrives through the input event.
          const vk = ({ Escape: 27, Tab: 9, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, Delete: 46 } as Record<string, number>)[e.key];
          if (vk) { e.preventDefault(); sendInput(deviceId, tap(vk)); }
        }} />
    </>
  );
}
