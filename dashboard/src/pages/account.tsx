import { useState } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { Input } from "@cloudflare/kumo/components/input";
import { DesktopIcon, DeviceMobileIcon, DotsThreeIcon, KeyIcon, PasswordIcon, PencilSimpleIcon, PlusIcon, ShieldCheckIcon, TrashIcon, UsbIcon, VaultIcon } from "@phosphor-icons/react";
import { actions, toasts, useStore } from "../lib/store";
import { Card, ConfirmDialog, Meta, PageHeader, Row, SectionHeading } from "../components/common";
import { AppShell } from "../components/shell";

const soon = (title: string) => () => toasts.add({ title, description: "This step isn't wired to the sign-in backend yet.", timeout: 3000 });

function Method({ icon, name, detail, status, action }: { icon: React.ReactNode; name: string; detail: string; status?: React.ReactNode; action: React.ReactNode }) {
  return (
    <Row className="flex-wrap py-3">
      <span aria-hidden className="flex size-8 shrink-0 items-center justify-center rounded-md bg-kumo-tint text-kumo-default">
        {icon}
      </span>
      <div className="grid min-w-48 flex-1 gap-0.5">
        <span className="flex items-center gap-2 text-base font-medium text-kumo-default">
          {name}
          {status}
        </span>
        <span className="text-sm text-kumo-subtle">{detail}</span>
      </div>
      {action}
    </Row>
  );
}

export function AccountPage() {
  const passkeys = useStore((s) => s.passkeys);
  const me = useStore((s) => s.me);
  const [target, setTarget] = useState<{ id: string; name: string } | null>(null);
  const [renameOpen, setRenameOpen] = useState(false);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [draft, setDraft] = useState("");
  const kindIcon = { pc: <DesktopIcon />, phone: <DeviceMobileIcon />, manager: <VaultIcon /> } as const;

  return (
    <AppShell crumbs={[{ label: "Account" }, { label: "Authentication" }]}>
      <PageHeader title="Authentication" description="How you sign in to Remote." />
      <section className="grid grid-cols-[minmax(0,1fr)] gap-3">
        <SectionHeading title="Sign-in methods" />
        <Card>
          <Method icon={<PasswordIcon />} name="Password" detail={me?.passwordDetail ?? "Sign in with your email and password."} action={<Button onClick={soon("Change password")}>Change password</Button>} />
          <Method
            icon={<KeyIcon />}
            name="Passkeys"
            detail="Sign in with your fingerprint, face or screen lock."
            status={
              passkeys.length > 0 && (
                <Badge variant="success" appearance="dot">
                  {passkeys.length} added
                </Badge>
              )
            }
            action={
              <Button icon={<PlusIcon />} onClick={soon("Add a passkey")}>
                Add passkey
              </Button>
            }
          />
          {passkeys.map((p) => (
            <Row key={p.id} className="pl-16">
              <span aria-hidden className="text-kumo-subtle">
                {kindIcon[p.kind as keyof typeof kindIcon] ?? <KeyIcon />}
              </span>
              <div className="grid min-w-0 flex-1 gap-0.5">
                <span className="truncate text-base text-kumo-default">{p.name}</span>
                <Meta className="text-sm">
                  {`Added ${p.added}`}
                  {`Last used ${p.lastUsed}`}
                </Meta>
              </div>
              <DropdownMenu>
                <DropdownMenu.Trigger render={<Button variant="ghost" size="sm" shape="square" aria-label={`More for ${p.name}`} icon={<DotsThreeIcon weight="bold" />} />} />
                <DropdownMenu.Content align="end">
                  <DropdownMenu.Item
                    icon={<PencilSimpleIcon />}
                    onClick={() => {
                      setTarget(p);
                      setDraft(p.name);
                      setRenameOpen(true);
                    }}
                  >
                    Rename
                  </DropdownMenu.Item>
                  <DropdownMenu.Separator />
                  <DropdownMenu.Item
                    icon={<TrashIcon />}
                    variant="danger"
                    onClick={() => {
                      setTarget(p);
                      setDeleteOpen(true);
                    }}
                  >
                    Delete
                  </DropdownMenu.Item>
                </DropdownMenu.Content>
              </DropdownMenu>
            </Row>
          ))}
          <Method icon={<ShieldCheckIcon />} name="Authenticator app" detail="Codes from an app like 1Password or Google Authenticator." action={<Button onClick={soon("Set up an authenticator app")}>Set up</Button>} />
          <Method icon={<UsbIcon />} name="Security key" detail="A hardware key such as a YubiKey." action={<Button onClick={soon("Add a security key")}>Add key</Button>} />
        </Card>
      </section>
      <section className="grid grid-cols-[minmax(0,1fr)] gap-3">
        <SectionHeading title="Server sign-in" description="Admins only. Applies to everyone on this server." />
        <Card>
          <Method
            icon={<KeyIcon />}
            name="Single sign-on (OIDC)"
            detail="Let people sign in with your identity provider."
            action={<Button onClick={soon("Configure single sign-on")}>Configure</Button>}
          />
        </Card>
      </section>

      <Dialog.Root open={renameOpen} onOpenChange={setRenameOpen}>
        <Dialog size="base" className="p-8">
          <form
            className="grid gap-6"
            onSubmit={(e) => {
              e.preventDefault();
              if (target) actions.renamePasskey(target.id, draft);
              setRenameOpen(false);
            }}
          >
            <div className="grid gap-1.5">
              <Dialog.Title className="text-lg font-semibold">Rename passkey</Dialog.Title>
              <Dialog.Description className="text-base text-kumo-subtle">Pick a name you'll recognise later.</Dialog.Description>
            </div>
            <Input label="Name" value={draft} onChange={(e) => setDraft(e.currentTarget.value)} autoFocus />
            <div className="flex justify-end gap-2">
              <Button type="button" onClick={() => setRenameOpen(false)}>
                Cancel
              </Button>
              <Button type="submit" variant="primary" disabled={!draft.trim()}>
                Save
              </Button>
            </div>
          </form>
        </Dialog>
      </Dialog.Root>
      <ConfirmDialog
        open={deleteOpen}
        onOpenChange={setDeleteOpen}
        title={`Delete ${target?.name ?? "passkey"}?`}
        description="You won't be able to sign in with it any more. Your other sign-in methods still work."
        confirm="Delete"
        onConfirm={() => target && actions.deletePasskey(target.id)}
      />
    </AppShell>
  );
}
