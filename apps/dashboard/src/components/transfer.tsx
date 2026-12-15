// Clipboard text and file transfer in a session: one toolbar menu and what it opens. See lib/transfer.ts.
import { useRef, useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { InputArea } from "@cloudflare/kumo/components/input";
import { Meter } from "@cloudflare/kumo/components/meter";
import { Text } from "@cloudflare/kumo/components/text";
import { Tooltip } from "@cloudflare/kumo/components/tooltip";
import { ArrowsLeftRightIcon, ClipboardTextIcon, CopyIcon, FileArrowUpIcon } from "@phosphor-icons/react";
import { CLIP_MAX_BYTES, utf8Length } from "@remote/shared/transfer";
import type { StreamPermissions } from "../lib/types";
import { toasts } from "../lib/store";
import { answerOffer, cancelTransfer, forgetCopied, formatBytes, readText, sendFile, sendText, useTransfer } from "../lib/transfer";

/** The toolbar menu. Hidden when the session has neither permission. */
export function TransferMenu({ deviceId, permissions, connected }: { deviceId: string; permissions?: StreamPermissions; connected: boolean }) {
  const view = useTransfer(deviceId);
  const [textOpen, setTextOpen] = useState(false);
  const picker = useRef<HTMLInputElement>(null);
  if (!permissions?.clipboard && !permissions?.files) return null;
  const a = view.abilities;
  const off = !a.clipboardIn && !a.clipboardOut && !a.filesIn && !a.filesOut;
  return (
    <>
      <DropdownMenu>
        <Tooltip content="Clipboard and files" side="bottom" render={
          <DropdownMenu.Trigger render={<Button variant="ghost" shape="square" aria-label="Clipboard and files" disabled={!connected} icon={<ArrowsLeftRightIcon />} />} />
        } />
        <DropdownMenu.Content align="end" className="w-72">
          {permissions.clipboard && <>
            <DropdownMenu.Item icon={<ClipboardTextIcon />} disabled={!a.clipboardIn || !!view.clip} onClick={() => setTextOpen(true)}>
              Send text to the computer
            </DropdownMenu.Item>
            <DropdownMenu.Item icon={<CopyIcon />} disabled={!a.clipboardOut || !!view.clip} onClick={() => readText(deviceId)}>
              {view.clip === "reading" ? "Reading the clipboard" : "Get the computer's clipboard"}
            </DropdownMenu.Item>
          </>}
          {permissions.files && (
            <DropdownMenu.Item icon={<FileArrowUpIcon />} disabled={!a.filesIn || !!view.job} onClick={() => picker.current?.click()}>
              Send a file
            </DropdownMenu.Item>
          )}
          {off && <p className="px-2 py-1.5 text-sm text-kumo-subtle">The person at the computer has not turned on clipboard or file sharing.</p>}
        </DropdownMenu.Content>
      </DropdownMenu>
      <input ref={picker} type="file" className="hidden" tabIndex={-1} aria-hidden onChange={e => {
        const file = e.currentTarget.files?.[0];
        e.currentTarget.value = "";
        const problem = file && sendFile(deviceId, file);
        if (problem) toasts.add({ title: problem, timeout: 8000 });
      }} />
      <SendTextDialog deviceId={deviceId} open={textOpen} onOpenChange={setTextOpen} />
    </>
  );
}

function SendTextDialog({ deviceId, open, onOpenChange }: { deviceId: string; open: boolean; onOpenChange: (o: boolean) => void }) {
  const [text, setText] = useState("");
  const [error, setError] = useState<string>();
  const tooLong = utf8Length(text) > CLIP_MAX_BYTES;
  const close = (o: boolean) => {
    if (!o) { setText(""); setError(undefined); }
    onOpenChange(o);
  };
  const paste = async () => {
    try {
      setText(await navigator.clipboard.readText());
      setError(undefined);
    } catch {
      setError("This browser did not allow reading the clipboard. Paste into the box instead.");
    }
  };
  return (
    <Dialog.Root open={open} onOpenChange={close}>
      <Dialog size="base" className="grid gap-6 p-8">
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">Send text to the computer</Dialog.Title>
          <Dialog.Description className="text-base text-kumo-subtle">
            The text replaces what is on the computer's clipboard. Only text is sent, up to 64 KB.
          </Dialog.Description>
        </div>
        <div className="grid gap-2">
          <InputArea label="Text" value={text} onValueChange={v => { setText(v); setError(undefined); }} autoResize minRows={4} maxRows={12}
            error={tooLong ? "This text is longer than 64 KB." : error} spellCheck={false} />
          {"readText" in (navigator.clipboard ?? {}) && <div><Button variant="ghost" size="sm" icon={<ClipboardTextIcon />} onClick={paste}>Paste from this device</Button></div>}
        </div>
        <div className="flex justify-end gap-2">
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" disabled={!text || tooLong} onClick={() => {
            const problem = sendText(deviceId, text);
            if (problem) setError(problem);
            else close(false);
          }}>Send</Button>
        </div>
      </Dialog>
    </Dialog.Root>
  );
}

/** Progress, the computer's clipboard text and offers from the computer. Rendered over the screen. */
export function TransferOverlay({ deviceId, deviceName }: { deviceId: string; deviceName: string }) {
  const view = useTransfer(deviceId);
  const job = view.job;
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(view.copied ?? "");
      toasts.add({ title: "Copied to this device's clipboard", timeout: 5000 });
      forgetCopied(deviceId);
    } catch {
      toasts.add({ title: "Select the text and copy it with Ctrl+C", timeout: 8000 });
    }
  };
  return (
    <>
      {job && job.phase !== "asking" && (
        <div className="absolute bottom-4 left-4 z-10 grid w-80 max-w-[calc(100%-2rem)] gap-3 rounded-xl bg-kumo-base px-4 py-3 shadow-lg ring ring-kumo-line" role="status">
          <div className="flex items-start gap-3">
            <div className="grid min-w-0 flex-1 gap-0.5">
              <Text bold truncate>{job.name}</Text>
              <span className="text-sm text-kumo-subtle">
                {job.phase === "waiting" ? "Waiting for the computer to accept" : job.phase === "finishing" ? (job.up ? "Saving on the computer" : "Saving")
                  : `${formatBytes(job.bytes)} of ${formatBytes(job.size)}`}
              </span>
            </div>
            <Button size="sm" onClick={() => cancelTransfer(deviceId)}>Cancel</Button>
          </div>
          <Meter label={job.up ? "Sending to the computer" : "Receiving from the computer"} value={job.size ? Math.round(job.bytes / job.size * 100) : 100} />
        </div>
      )}
      <Dialog.Root open={job?.phase === "asking"} onOpenChange={o => { if (!o) answerOffer(deviceId, false); }}>
        <Dialog size="base" className="grid gap-6 p-8">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">Download a file from {deviceName}?</Dialog.Title>
            <Dialog.Description className="text-base text-kumo-subtle">
              {job?.name}, {formatBytes(job?.size ?? 0)}. The person at the computer chose to send it. It downloads to this device and nothing opens it.
            </Dialog.Description>
          </div>
          <div className="flex justify-end gap-2">
            <Button onClick={() => answerOffer(deviceId, false)}>Decline</Button>
            <Button variant="primary" onClick={() => answerOffer(deviceId, true)}>Download</Button>
          </div>
        </Dialog>
      </Dialog.Root>
      <Dialog.Root open={view.copied !== undefined} onOpenChange={o => { if (!o) forgetCopied(deviceId); }}>
        <Dialog size="base" className="grid gap-6 p-8">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">Clipboard of {deviceName}</Dialog.Title>
            <Dialog.Description className="text-base text-kumo-subtle">
              {view.copied ? "Copy it to this device, or close to discard it." : "The computer's clipboard has no text."}
            </Dialog.Description>
          </div>
          {!!view.copied && <InputArea label="Text" value={view.copied} readOnly autoResize minRows={4} maxRows={12} spellCheck={false} />}
          <div className="flex justify-end gap-2">
            <Button onClick={() => forgetCopied(deviceId)}>Close</Button>
            {!!view.copied && <Button variant="primary" icon={<CopyIcon />} onClick={copy}>Copy</Button>}
          </div>
        </Dialog>
      </Dialog.Root>
    </>
  );
}
