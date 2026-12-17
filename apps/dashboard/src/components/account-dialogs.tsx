import { useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { Input } from "@cloudflare/kumo/components/input";
import { Text } from "@cloudflare/kumo/components/text";

/** What a username can be. The server checks again, and also that nobody else has it or reserved it. */
export const USERNAME_HELP = "Use 3 to 32 letters, digits, dots, hyphens or underscores, starting with a letter or digit.";
export const validUsername = (value: string) => /^[a-z0-9][a-z0-9._-]{2,31}$/.test(value.trim().toLowerCase());

/** Gives an account a new username. `onSave` resolves true when it worked. The old name stays on the account and is held back for 30 days. */
export function UsernameDialog({ open, onOpenChange, current, who, onSave }: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  current: string;
  /** "your" for your own account, or a name for someone else's. */
  who?: string;
  onSave: (username: string) => Promise<boolean>;
}) {
  const [value, setValue] = useState("");
  const [busy, setBusy] = useState(false);
  const next = value.trim().toLowerCase();
  const problem = next && next !== current && !validUsername(next) ? USERNAME_HELP : next === current ? "That is already the username." : "";
  function show(open: boolean) {
    if (busy) return;
    if (open) setValue(current);
    onOpenChange(open);
  }
  async function save() {
    if (!next || problem) return;
    setBusy(true);
    const saved = await onSave(next);
    setBusy(false);
    if (saved) onOpenChange(false);
  }
  return (
    <Dialog.Root open={open} onOpenChange={show}>
      <Dialog size="base" className="p-8">
        <form className="grid gap-6" onSubmit={e => { e.preventDefault(); void save(); }}>
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">Change {who ? `${who}'s` : "your"} username</Dialog.Title>
            <Dialog.Description className="text-base text-kumo-subtle">
              {who ? "They" : "You"} sign in with the new username from now on. The old one is kept on the account and nobody else can take it for 30 days. Everything {who ? "they have" : "you have"} stays as it is.
            </Dialog.Description>
          </div>
          <Input label="New username" autoComplete="off" autoCapitalize="none" spellCheck={false} value={value} maxLength={32}
            error={problem && value ? problem : undefined} onChange={e => setValue(e.currentTarget.value)} autoFocus />
          <div className="flex justify-end gap-2">
            <Button type="button" disabled={busy} onClick={() => show(false)}>Cancel</Button>
            <Button type="submit" variant="primary" loading={busy} disabled={busy || !next || !!problem}>Change username</Button>
          </div>
        </form>
      </Dialog>
    </Dialog.Root>
  );
}

/** Deletes an account after its username is typed. The confirmation with a passkey or authenticator code comes from the server. */
export function DeleteAccountDialog({ open, onOpenChange, username, name, own, onDelete }: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  username: string;
  name: string;
  own?: boolean;
  onDelete: (typed: string) => Promise<boolean>;
}) {
  const [typed, setTyped] = useState("");
  const [busy, setBusy] = useState(false);
  const matches = typed.trim().toLowerCase() === username.toLowerCase();
  function show(open: boolean) {
    if (busy) return;
    if (open) setTyped("");
    onOpenChange(open);
  }
  async function remove() {
    if (!matches) return;
    setBusy(true);
    const done = await onDelete(typed.trim());
    setBusy(false);
    if (done) onOpenChange(false);
  }
  return (
    <Dialog.Root open={open} onOpenChange={show}>
      <Dialog size="base" className="grid gap-5 p-6">
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">{own ? "Delete your account?" : `Delete ${name}'s account?`}</Dialog.Title>
          <Dialog.Description className="text-base text-kumo-subtle">
            {own ? "You are signed out everywhere right away and lose" : "They are signed out everywhere right away and lose"} access to every device. {own ? "Your" : "Their"} passkeys, password and authenticator app are deleted.
            History keeps what happened and records the deletion. This can't be undone. You confirm with a passkey, or a password and authenticator code.
          </Dialog.Description>
        </div>
        <Input label={`Type ${username} to confirm`} autoComplete="off" autoCapitalize="none" spellCheck={false} value={typed} disabled={busy}
          onChange={e => setTyped(e.currentTarget.value)} />
        {!matches && typed.length > 0 && <Text variant="secondary">Type the username exactly as shown.</Text>}
        <div className="flex justify-end gap-2">
          <Button disabled={busy} onClick={() => show(false)}>Cancel</Button>
          <Button variant="destructive" loading={busy} disabled={busy || !matches} onClick={() => void remove()}>
            Delete account
          </Button>
        </div>
      </Dialog>
    </Dialog.Root>
  );
}
