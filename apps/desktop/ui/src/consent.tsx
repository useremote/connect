import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@cloudflare/kumo/components/button";
import { Checkbox } from "@cloudflare/kumo/components/checkbox";
import { Dialog } from "@cloudflare/kumo/components/dialog";

/** A connection waiting for the person here (src/consent.rs). Rust decides; this only shows it and sends the answer. */
type Prompt = { id: string; viewer: string; access: "view" | "control"; clipboard: boolean; elevated: boolean; expiresAt: number };

/** "Ask me before each connection": shown whenever someone asks to connect. Closing it refuses. */
export function ConsentPrompt() {
  const [prompt, setPrompt] = useState<Prompt | null>(null);
  const [clipboard, setClipboard] = useState(false);
  const [elevated, setElevated] = useState(false);
  const [error, setError] = useState("");
  const [now, setNow] = useState(() => Date.now());

  useEffect(() => {
    let live = true;
    const refresh = () => invoke<Prompt | null>("consent_status").then(next => {
      if (!live) return;
      setPrompt(current => {
        if (next?.id !== current?.id) { setClipboard(false); setElevated(false); setError(""); }
        return next;
      });
      setNow(Date.now());
    }, () => {});
    void refresh();
    const timer = setInterval(() => void refresh(), 500);
    return () => { live = false; clearInterval(timer); };
  }, []);

  async function answer(allow: boolean) {
    if (!prompt) return;
    try {
      await invoke("consent_answer", { id: prompt.id, allow, clipboard: allow && clipboard, elevated: allow && elevated });
      setPrompt(null);
    } catch (e) {
      setError(String(e));
    }
  }

  const left = prompt ? Math.max(0, Math.ceil(prompt.expiresAt - now / 1000)) : 0;
  return (
    <Dialog.Root role="alertdialog" open={!!prompt} onOpenChange={next => { if (!next) void answer(false); }}>
      <Dialog key={prompt?.id} className="grid gap-4 p-6">
        <Dialog.Title className="text-lg font-semibold">Allow {prompt?.viewer} to connect?</Dialog.Title>
        <Dialog.Description className="text-sm text-kumo-subtle">
          {prompt?.access === "control"
            ? "They will see your screen and can use your keyboard and mouse."
            : "They will see your screen."}
          {" "}Refused automatically in {left} seconds.
        </Dialog.Description>
        {(prompt?.clipboard || prompt?.elevated) && (
          <div className="grid gap-2">
            {prompt.clipboard && <Checkbox label="Allow clipboard" checked={clipboard} onCheckedChange={value => setClipboard(value === true)} />}
            {prompt.elevated && <Checkbox label="Allow input in administrator windows" checked={elevated} onCheckedChange={value => setElevated(value === true)} />}
          </div>
        )}
        {error && <p role="alert" className="m-0 text-sm text-kumo-danger">{error}</p>}
        <div className="flex justify-end gap-2">
          <Button onClick={() => void answer(false)}>Refuse</Button>
          <Button variant="primary" onClick={() => void answer(true)}>Allow</Button>
        </div>
      </Dialog>
    </Dialog.Root>
  );
}
