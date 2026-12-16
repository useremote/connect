import { useEffect, useState, type ReactNode } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { Input } from "@cloudflare/kumo/components/input";
import { DesktopIcon, DeviceMobileIcon, DotsThreeIcon, IdentificationCardIcon, KeyIcon, PasswordIcon, PencilSimpleIcon, PlusIcon, ShieldCheckIcon, TrashIcon, UsbIcon, UserIcon, VaultIcon } from "@phosphor-icons/react";
import { actions, failed, setState, toasts, useStore } from "../lib/store";
import { call } from "../lib/remote-backend";
import type { Passkey } from "../lib/types";
import { Card, ConfirmDialog, Meta, PageHeader, Row, SectionHeading, req } from "../components/common";
import { AppShell } from "../components/shell";

const dateFormat = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric", year: "numeric" });

function Method({ icon, name, detail, status, action }: { icon: ReactNode; name: string; detail: string; status?: ReactNode; action: ReactNode }) {
  return (
    <Row className="flex-wrap py-3">
      <span aria-hidden className="flex size-8 shrink-0 items-center justify-center rounded-md bg-kumo-tint text-kumo-default [&>svg]:size-4">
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

const on = (label = "On") => (
  <Badge variant="success" appearance="dot">
    {label}
  </Badge>
);

function MethodDialog({ open, onOpenChange, children }: { open: boolean; onOpenChange: (open: boolean) => void; children: ReactNode }) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog size="base" className="p-8">
        {children}
      </Dialog>
    </Dialog.Root>
  );
}

/** The layout every method dialog shares, as in Figma: title, description, fields, then Cancel and the main action. */
function DialogForm({
  title,
  description,
  submit,
  busy,
  onSubmit,
  onCancel,
  extra,
  children,
}: {
  title: string;
  description?: ReactNode;
  submit: string;
  busy: boolean;
  onSubmit: () => void;
  onCancel: () => void;
  /** A secondary action on the left, such as Turn off. */
  extra?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <form
      className="grid gap-6"
      onSubmit={(e) => {
        e.preventDefault();
        if (!busy) onSubmit();
      }}
    >
      <div className="grid gap-1.5">
        <Dialog.Title className="text-lg font-semibold">{title}</Dialog.Title>
        {description && <Dialog.Description className="text-base text-kumo-subtle">{description}</Dialog.Description>}
      </div>
      {children && <div className="grid gap-4">{children}</div>}
      <div className="flex flex-wrap items-center gap-2">
        {extra}
        <span className="flex-1" />
        <Button type="button" onClick={onCancel}>
          Cancel
        </Button>
        <Button type="submit" variant="primary" loading={busy}>
          {submit}
        </Button>
      </div>
    </form>
  );
}

// ---------- the dialogs from Figma ----------
// Each form mounts when its dialog opens, so it always starts empty.

function PasswordForm({ hasPassword, onDone }: { hasPassword: boolean; onDone: () => void }) {
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [again, setAgain] = useState("");
  const [busy, setBusy] = useState(false);
  return (
    <DialogForm
      title={hasPassword ? "Change password" : "Set a password"}
      description={hasPassword ? "Use at least 12 characters. Passkeys stay as they are." : "Use at least 12 characters. You'll sign in with your email and this password."}
      submit={hasPassword ? "Update password" : "Set password"}
      busy={busy}
      onCancel={onDone}
      onSubmit={async () => {
        if (next !== again) return toasts.add({ title: "The new passwords don't match", timeout: 5000 });
        setBusy(true);
        const ok = await actions.changePassword(hasPassword ? current : "", next);
        setBusy(false);
        if (ok) onDone();
      }}
    >
      {hasPassword && <Input label={req("Current password")} type="password" autoComplete="current-password" value={current} onChange={(e) => setCurrent(e.currentTarget.value)} required autoFocus />}
      <Input
        label={req("New password")}
        type="password"
        autoComplete="new-password"
        placeholder="At least 12 characters"
        value={next}
        onChange={(e) => setNext(e.currentTarget.value)}
        minLength={12}
        required
        autoFocus={!hasPassword}
      />
      <Input
        label={req("Confirm new password")}
        type="password"
        autoComplete="new-password"
        placeholder="Repeat the new password"
        value={again}
        onChange={(e) => setAgain(e.currentTarget.value)}
        minLength={12}
        required
      />
    </DialogForm>
  );
}

function CredentialForm({ kind, onDone }: { kind: "passkey" | "key"; onDone: () => void }) {
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const key = kind === "key";
  return (
    <DialogForm
      title={key ? "Add a security key" : "Add a passkey"}
      description={key ? "Insert the key, select Continue, then touch the key when it flashes." : "Your browser asks you to confirm with this device's screen lock, or with your phone."}
      submit="Continue"
      busy={busy}
      onCancel={onDone}
      onSubmit={async () => {
        setBusy(true);
        const ok = await actions.addPasskey(name.trim(), kind);
        setBusy(false);
        if (ok) onDone();
      }}
    >
      <Input
        label={key ? "Key name" : "Passkey name"}
        placeholder={key ? "YubiKey 5C" : "Work laptop"}
        description={key ? undefined : "Helps you tell your passkeys apart later."}
        value={name}
        onChange={(e) => setName(e.currentTarget.value)}
        maxLength={64}
        autoFocus
      />
    </DialogForm>
  );
}

function AuthenticatorForm({ onDone }: { onDone: () => void }) {
  const [setup, setSetup] = useState<{ qr: string; secret: string } | null>(null);
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let live = true;
    actions.startAuthenticator().then((s) => {
      if (!live) return;
      if (s) setSetup(s);
      else onDone();
    });
    return () => {
      live = false;
    };
  }, []);
  return (
    <DialogForm
      title="Set up an authenticator app"
      description="Scan the code with your app, then enter the six-digit code it shows."
      submit="Verify"
      busy={busy}
      onCancel={onDone}
      onSubmit={async () => {
        setBusy(true);
        const ok = await actions.confirmAuthenticator(code);
        setBusy(false);
        if (ok) onDone();
      }}
    >
      <div className="flex flex-wrap items-center gap-5">
        <div className="flex size-32 shrink-0 items-center justify-center overflow-hidden rounded-lg bg-white p-1.5">
          {setup ? <img src={setup.qr} alt="QR code for your authenticator app" className="size-full" /> : <span className="text-sm text-black/60">Loading</span>}
        </div>
        <div className="grid min-w-0 flex-1 gap-1">
          <span className="text-base font-medium text-kumo-default">Can't scan it?</span>
          <span className="text-sm text-kumo-subtle">Enter this key in your app:</span>
          <code className="text-sm break-words text-kumo-default">{setup?.secret ?? ""}</code>
        </div>
      </div>
      <Input
        label={req("Six-digit code")}
        placeholder="000 000"
        inputMode="numeric"
        autoComplete="one-time-code"
        pattern="[0-9 ]{6,7}"
        maxLength={7}
        value={code}
        onChange={(e) => setCode(e.currentTarget.value)}
        required
        autoFocus
      />
    </DialogForm>
  );
}

function SsoForm({ onDone }: { onDone: () => void }) {
  const settings = useStore((s) => s.authSettings);
  const saved = settings?.sso;
  const [issuer, setIssuer] = useState(saved?.issuer ?? "");
  const [clientId, setClientId] = useState(saved?.clientId ?? "");
  const [clientSecret, setClientSecret] = useState("");
  const [busy, setBusy] = useState(false);
  return (
    <DialogForm
      title="Configure single sign-on"
      description="Sign in with your identity provider. The first time, your email there must match your Remote email."
      submit="Save"
      busy={busy}
      onCancel={onDone}
      onSubmit={async () => {
        setBusy(true);
        const ok = await actions.saveSso({ issuer: issuer.trim(), clientId: clientId.trim(), clientSecret: clientSecret.trim() });
        setBusy(false);
        if (ok) onDone();
      }}
      extra={
        saved && (
          <Button
            type="button"
            variant="ghost"
            onClick={async () => {
              if (await actions.disableSso()) onDone();
            }}
          >
            Turn off
          </Button>
        )
      }
    >
      <Input label={req("Issuer URL")} type="url" placeholder="https://auth.example.com/application/o/remote/" value={issuer} onChange={(e) => setIssuer(e.currentTarget.value)} required autoFocus />
      <Input label={req("Client ID")} placeholder="remote" value={clientId} onChange={(e) => setClientId(e.currentTarget.value)} required autoComplete="off" />
      <Input
        label={saved ? "Client secret" : req("Client secret")}
        type="password"
        placeholder={saved ? "Saved. Paste a new one to replace it" : "Paste the client secret"}
        value={clientSecret}
        onChange={(e) => setClientSecret(e.currentTarget.value)}
        required={!saved || undefined}
        autoComplete="off"
        description={`Redirect URI: ${settings?.redirectUri ?? `${window.location.origin}/auth/oidc/callback`}`}
      />
    </DialogForm>
  );
}

// ---------- profile ----------

/** Mounts each time the dialog opens, so it always starts from the saved profile. */
function ProfileForm({ onDone }: { onDone: () => void }) {
  const me = useStore((s) => s.me);
  // Password sign-in uses the email, so it's required once a password is set.
  const emailRequired = useStore((s) => !!s.authSettings?.password);
  const [name, setName] = useState(me?.name ?? "");
  const [email, setEmail] = useState(me?.email ?? "");
  const [busy, setBusy] = useState(false);
  return (
    <DialogForm
      title="Edit profile"
      submit="Save"
      busy={busy}
      onCancel={onDone}
      onSubmit={async () => {
        setBusy(true);
        const saved = await actions.updateProfile(name.trim(), email.trim());
        setBusy(false);
        if (saved) onDone();
      }}
    >
      <Input label={req("Name")} autoComplete="name" value={name} onChange={(e) => setName(e.currentTarget.value)} maxLength={80} required autoFocus />
      <Input label={emailRequired ? req("Email") : "Email"} required={emailRequired || undefined} type="email" autoComplete="email" value={email} onChange={(e) => setEmail(e.currentTarget.value)} maxLength={254} />
    </DialogForm>
  );
}

function ProfileSection({ onEdit }: { onEdit: () => void }) {
  const me = useStore((s) => s.me);
  return (
    <section className="grid grid-cols-[minmax(0,1fr)] gap-3">
      <SectionHeading title="Profile" />
      <Card>
        <Method
          icon={<UserIcon />}
          name={me?.name ?? ""}
          detail={me?.email || "No email"}
          action={<Button icon={<PencilSimpleIcon />} onClick={onEdit}>Edit</Button>}
        />
      </Card>
    </section>
  );
}

// ---------- members ----------

type MemberAccount = { name: string; email: string; password: { changedAt: string } | null };

function MemberProfileForm({ account, onSaved, onDone }: { account: MemberAccount; onSaved: (a: MemberAccount) => void; onDone: () => void }) {
  const [name, setName] = useState(account.name);
  const [busy, setBusy] = useState(false);
  return (
    <DialogForm
      title="Edit profile"
      submit="Save"
      busy={busy}
      onCancel={onDone}
      onSubmit={async () => {
        setBusy(true);
        try {
          onSaved(await call<MemberAccount>("PATCH", "/api/member/profile", { name: name.trim() }));
          toasts.add({ title: "Profile saved", timeout: 5000 });
          onDone();
        } catch (e) {
          failed("Couldn't save your profile", e);
        } finally {
          setBusy(false);
        }
      }}
    >
      <Input label={req("Name")} autoComplete="name" value={name} onChange={(e) => setName(e.currentTarget.value)} maxLength={80} required autoFocus />
    </DialogForm>
  );
}

function MemberPasswordForm({ hasPassword, onSaved, onDone }: { hasPassword: boolean; onSaved: (a: MemberAccount) => void; onDone: () => void }) {
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [again, setAgain] = useState("");
  const [busy, setBusy] = useState(false);
  return (
    <DialogForm
      title={hasPassword ? "Change password" : "Set a password"}
      description="At least 12 characters."
      submit={hasPassword ? "Update password" : "Set password"}
      busy={busy}
      onCancel={onDone}
      onSubmit={async () => {
        if (next !== again) return toasts.add({ title: "The new passwords don't match", timeout: 5000 });
        setBusy(true);
        try {
          onSaved(await call<MemberAccount>("PUT", "/api/member/password", { current, next }));
          toasts.add({ title: hasPassword ? "Password updated" : "Password set", timeout: 5000 });
          onDone();
        } catch (e) {
          failed("Couldn't save the password", e);
        } finally {
          setBusy(false);
        }
      }}
    >
      {hasPassword && <Input label={req("Current password")} type="password" autoComplete="current-password" value={current} onChange={(e) => setCurrent(e.currentTarget.value)} required autoFocus />}
      <Input label={req("New password")} type="password" autoComplete="new-password" minLength={12} value={next} onChange={(e) => setNext(e.currentTarget.value)} required autoFocus={!hasPassword} />
      <Input label={req("Confirm new password")} type="password" autoComplete="new-password" minLength={12} value={again} onChange={(e) => setAgain(e.currentTarget.value)} required />
    </DialogForm>
  );
}

/** An invited member's account: their name and password. Access itself is the owner's to change. */
function MemberAccountPage() {
  const me = useStore((s) => s.me);
  const [account, setAccount] = useState<MemberAccount | null>(null);
  const [open, setOpen] = useState<"profile" | "password" | null>(null);
  const [shown, setShown] = useState<"profile" | "password" | null>(null);
  useEffect(() => {
    call<MemberAccount>("GET", "/api/member/account").then(setAccount, (e) => failed("Couldn't load your account", e));
  }, []);
  const saved = (a: MemberAccount) => {
    setAccount(a);
    if (me) setState({ me: { ...me, name: a.name, initials: initialsOf(a.name) } });
  };
  const show = (o: "profile" | "password") => { setShown(o); setOpen(o); };
  const props = (o: "profile" | "password") => ({ open: open === o, onOpenChange: (next: boolean) => (next ? show(o) : setOpen(null)) });
  return (
    <AppShell crumbs={[{ label: "Account settings" }]}>
      <PageHeader title="Account settings" />
      <ProfileSection onEdit={() => account && show("profile")} />
      <section className="grid grid-cols-[minmax(0,1fr)] gap-3">
        <SectionHeading title="Sign-in methods" />
        <Card>
          <Method
            icon={<PasswordIcon />}
            name="Password"
            detail={account?.password ? `Last changed ${dateFormat.format(new Date(account.password.changedAt))}` : "Not set"}
            status={account?.password && on()}
            action={<Button disabled={!account} onClick={() => show("password")}>{account?.password ? "Change password" : "Set password"}</Button>}
          />
        </Card>
      </section>
      <MethodDialog {...props("profile")}>{shown === "profile" && account && <MemberProfileForm account={account} onSaved={saved} onDone={() => setOpen(null)} />}</MethodDialog>
      <MethodDialog {...props("password")}>{shown === "password" && account && <MemberPasswordForm hasPassword={!!account.password} onSaved={saved} onDone={() => setOpen(null)} />}</MethodDialog>
    </AppShell>
  );
}

const initialsOf = (name: string) => name.split(/\s+/).filter(Boolean).slice(0, 2).map((w) => w[0]!.toUpperCase()).join("") || "?";

// ---------- page ----------

type Open = "profile" | "password" | "passkey" | "key" | "totp" | "sso" | null;

export function AccountPage() {
  const isOwner = useStore((s) => s.me?.role === "Admin");
  return isOwner ? <OwnerAccountPage /> : <MemberAccountPage />;
}

function OwnerAccountPage() {
  const all = useStore((s) => s.passkeys);
  const settings = useStore((s) => s.authSettings);
  const [open, setOpen] = useState<Open>(null);
  const [shown, setShown] = useState<Open>(null); // keeps the closing dialog's content while it animates out
  const [target, setTarget] = useState<{ id: string; name: string } | null>(null);
  const [renameOpen, setRenameOpen] = useState(false);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [totpOffOpen, setTotpOffOpen] = useState(false);
  const [draft, setDraft] = useState("");
  const passkeys = all.filter((p) => p.kind !== "key");
  const keys = all.filter((p) => p.kind === "key");
  const show = (o: Open) => {
    setShown(o);
    setOpen(o);
  };
  const close = () => setOpen(null);
  const dialogProps = (o: Exclude<Open, null>) => ({ open: open === o, onOpenChange: (next: boolean) => (next ? show(o) : close()) });

  const kindIcon = { pc: <DesktopIcon />, phone: <DeviceMobileIcon />, manager: <VaultIcon />, key: <UsbIcon /> } as const;
  const credentialRows = (list: Passkey[]) =>
    list.map((p) => (
      <Row key={p.id} className="pl-16">
        <span aria-hidden className="flex text-kumo-subtle [&>svg]:size-4">
          {kindIcon[p.kind] ?? <KeyIcon />}
        </span>
        <div className="grid min-w-0 flex-1 gap-0.5">
          <span className="truncate text-base text-kumo-default">{p.name}</span>
          <Meta className="text-sm">
            {`Added ${p.added}`}
            {p.lastUsed ? `Last used ${p.lastUsed}` : "Not used yet"}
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
    ));

  const sso = settings?.sso;
  const ssoHost = sso ? new URL(sso.issuer).host : "";

  return (
    <AppShell crumbs={[{ label: "Account settings" }]}>
      <PageHeader title="Account settings" />
      <ProfileSection onEdit={() => show("profile")} />
      <section className="grid grid-cols-[minmax(0,1fr)] gap-3">
        <SectionHeading title="Sign-in methods" />
        <Card>
          <Method
            icon={<PasswordIcon />}
            name="Password"
            detail={settings?.password ? `Last changed ${dateFormat.format(new Date(settings.password.changedAt))}` : "Not set up. Sign in with your email and a password."}
            status={settings?.password && on()}
            action={<Button onClick={() => show("password")}>{settings?.password ? "Change password" : "Set password"}</Button>}
          />
          <Method
            icon={<KeyIcon />}
            name="Passkeys"
            detail="Sign in with your fingerprint, face or screen lock."
            status={passkeys.length > 0 && on(`${passkeys.length} added`)}
            action={
              <Button icon={<PlusIcon />} onClick={() => show("passkey")}>
                Add passkey
              </Button>
            }
          />
          {credentialRows(passkeys)}
          <Method
            icon={<ShieldCheckIcon />}
            name="Authenticator app"
            detail={settings?.password ? "Asks for a code from an app like 1Password or Google Authenticator after your password." : "Set a password first. Then this asks for a code after it."}
            status={settings?.totp && on()}
            action={settings?.totp ? <Button onClick={() => setTotpOffOpen(true)}>Turn off</Button> : <Button onClick={() => show("totp")}>Set up</Button>}
          />
          <Method
            icon={<UsbIcon />}
            name="Security key"
            detail="A hardware key such as a YubiKey."
            status={keys.length > 0 && on(`${keys.length} added`)}
            action={<Button onClick={() => show("key")}>Add key</Button>}
          />
          {credentialRows(keys)}
        </Card>
      </section>
      <section className="grid grid-cols-[minmax(0,1fr)] gap-3">
        <SectionHeading title="Server sign-in" description="Admins only. Applies to everyone on this server." />
        <Card>
          <Method
            icon={<IdentificationCardIcon />}
            name="Single sign-on (OIDC)"
            detail={sso ? (sso.linked ? `Signs in through ${ssoHost}.` : `Set up with ${ssoHost}. Sign in with it once to link your account.`) : "Let people sign in with your identity provider."}
            status={sso && on()}
            action={<Button onClick={() => show("sso")}>Configure</Button>}
          />
        </Card>
      </section>

      <MethodDialog {...dialogProps("profile")}>{shown === "profile" && <ProfileForm onDone={close} />}</MethodDialog>
      <MethodDialog {...dialogProps("password")}>{shown === "password" && <PasswordForm hasPassword={!!settings?.password} onDone={close} />}</MethodDialog>
      <MethodDialog {...dialogProps("passkey")}>{shown === "passkey" && <CredentialForm kind="passkey" onDone={close} />}</MethodDialog>
      <MethodDialog {...dialogProps("key")}>{shown === "key" && <CredentialForm kind="key" onDone={close} />}</MethodDialog>
      <MethodDialog {...dialogProps("totp")}>{shown === "totp" && <AuthenticatorForm onDone={close} />}</MethodDialog>
      <MethodDialog {...dialogProps("sso")}>{shown === "sso" && <SsoForm onDone={close} />}</MethodDialog>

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
              <Dialog.Title className="text-lg font-semibold">Rename</Dialog.Title>
              <Dialog.Description className="text-base text-kumo-subtle">Pick a name you'll recognise later.</Dialog.Description>
            </div>
            <Input label={req("Name")} value={draft} onChange={(e) => setDraft(e.currentTarget.value)} maxLength={64} required autoFocus />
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
      <ConfirmDialog
        open={totpOffOpen}
        onOpenChange={setTotpOffOpen}
        title="Turn off the authenticator app?"
        description="Signing in with your password won't ask for a code any more."
        confirm="Turn off"
        onConfirm={() => actions.disableAuthenticator()}
      />
    </AppShell>
  );
}
