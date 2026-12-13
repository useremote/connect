// App state. One external store keeps the bundle free of a state library.
// It starts empty. Real data comes in through `hydrate()`, and every change goes through `backend`.
import { useSyncExternalStore } from "react";
import { createKumoToastManager } from "@cloudflare/kumo/components/toast";
import { backend, NotConnectedError, type GuestLinkRequest } from "./backend";
import {
  defaultBackupSettings,
  defaultServerSettings,
  defaultSessionSettings,
  type AuditEvent,
  type AuthSettings,
  type SignInMethods,
  type SsoConfig,
  type Backup,
  type BackupSettings,
  type Device,
  type DeviceSettings,
  type DeviceType,
  type GuestLink,
  type HistoryEntry,
  type Me,
  type Passkey,
  type ReleaseCheck,
  type Role,
  type ServerSettings,
  type Service,
  type Session,
  type SessionSettings,
  type StreamStats,
  type UpdateInfo,
  type User,
} from "./types";

export type DialogKind =
  | "restart"
  | "power"
  | "wake"
  | "remove"
  | "share"
  | "in-use"
  | "edit-device"
  | "add-device"
  | "invite"
  | "revoke-link"
  | "disconnect";

export interface State {
  /** False until the startup session check finishes, so the sign-in page never flashes for a signed-in user. */
  authReady: boolean;
  me: Me | null;
  /** No account exists yet: the sign-in page opens in create-account mode. */
  setupNeeded: boolean;
  /** Which sign-in methods are set up, for the signed-out page. */
  signInMethods: SignInMethods;
  /** Password, authenticator app and single sign-on, for Account > Authentication. */
  authSettings: AuthSettings | null;
  devices: Device[];
  sessions: Session[];
  users: User[];
  guestLinks: GuestLink[];
  events: AuditEvent[];
  history: HistoryEntry[];
  passkeys: Passkey[];
  services: Service[];
  update: UpdateInfo | null;
  /** Remote releases on GitHub newer than this dashboard. The update button shows while there are any. */
  releases: ReleaseCheck | null;
  /** Detected streaming setup on the host, as label and value pairs. */
  hostInfo: [label: string, value: string][];
  backups: Backup[];
  backupSettings: BackupSettings;
  server: ServerSettings;
  sessionDefaults: SessionSettings;
  sessionSettings: Record<string, SessionSettings>;
  streamStats: Record<string, StreamStats>;
  /** The open dialog. `payload` stays after closing so the closing animation keeps its content. */
  dialog: { kind: DialogKind | null; payload: Record<string, string> };
  paletteOpen: boolean;
  endedBanner: string | null;
}

/** The parts of state that come from the backend. */
export type ServerData = Omit<State, "authReady" | "setupNeeded" | "signInMethods" | "dialog" | "paletteOpen" | "endedBanner" | "sessionSettings">;

// Pins and per-device stream preferences are this browser's choices, so they live in localStorage.
const PINS = "remote.pins";
const STREAM_PREFS = "remote.sessionSettings";
const readPreference = <T,>(key: string, legacyKey: string, fallback: T): T => {
  try {
    const value = localStorage.getItem(key) ?? localStorage.getItem(legacyKey);
    return value === null ? fallback : (JSON.parse(value) as T);
  } catch {
    return fallback;
  }
};
const pins = new Set<string>(readPreference<string[]>(PINS, "relay.pins", []));

let state: State = {
  authReady: false,
  me: null,
  setupNeeded: false,
  signInMethods: { passkey: false, password: false, sso: false },
  authSettings: null,
  devices: [],
  sessions: [],
  users: [],
  guestLinks: [],
  events: [],
  history: [],
  passkeys: [],
  services: [],
  update: null,
  releases: null,
  hostInfo: [],
  backups: [],
  backupSettings: defaultBackupSettings,
  server: defaultServerSettings,
  sessionDefaults: defaultSessionSettings,
  sessionSettings: readPreference<Record<string, SessionSettings>>(STREAM_PREFS, "relay.sessionSettings", {}),
  streamStats: {},
  dialog: { kind: null, payload: {} },
  paletteOpen: false,
  endedBanner: null,
};

const listeners = new Set<() => void>();

export function getState() {
  return state;
}

export function setState(patch: Partial<State> | ((s: State) => Partial<State>)) {
  const next = typeof patch === "function" ? patch(state) : patch;
  state = { ...state, ...next };
  if ("sessionSettings" in next) localStorage.setItem(STREAM_PREFS, JSON.stringify(state.sessionSettings));
  listeners.forEach((l) => l());
}

/** Load real data. Pass any subset; omitted keys keep their current value. Pins from this browser are applied to devices. */
export function hydrate(data: Partial<ServerData>) {
  if (data.devices) data = { ...data, devices: data.devices.map((d) => ({ ...d, pinned: d.pinned || pins.has(d.id) })) };
  setState(data);
}

function subscribe(cb: () => void) {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** Subscribe to a slice. Selectors must return values already in state (no new objects). */
export function useStore<T>(selector: (s: State) => T): T {
  return useSyncExternalStore(subscribe, () => selector(state));
}

export const toasts = createKumoToastManager();

// ---------- helpers ----------

export const deviceById = (id: string | undefined) => state.devices.find((d) => d.id === id);
export const sessionForDevice = (id: string) => state.sessions.find((s) => s.deviceId === id);
export const isMine = (s: Session) => !!state.me && (s.userId ? s.userId === state.me.id : s.user === state.me.name);

export function openDialog(kind: DialogKind, payload: Record<string, string> = {}) {
  setState({ dialog: { kind, payload }, paletteOpen: false });
}

export function closeDialog() {
  setState((s) => ({ dialog: { ...s.dialog, kind: null } }));
}

/** Show an error toast for a failed backend call. */
export function failed(title: string, err: unknown) {
  toasts.add({
    title,
    description: err instanceof NotConnectedError ? "No backend is connected yet." : err instanceof Error ? err.message : String(err),
    timeout: 5000,
  });
}

/** Run a backend call, toast on success or failure, and resolve to whether it worked. */
export async function run(call: () => Promise<unknown>, onError: string, onSuccess?: string): Promise<boolean> {
  try {
    await call();
    if (onSuccess) toasts.add({ title: onSuccess, timeout: 3000 });
    return true;
  } catch (e) {
    failed(onError, e);
    return false;
  }
}

/**
 * The bottom-centre Undo toast for reversible changes. The change shows right away; the backend
 * call runs when the toast times out, unless Undo was pressed. If the call fails, the change reverts.
 */
export function undoable(title: string, apply: () => void, revert: () => void, commit: () => Promise<unknown>, onError: string) {
  apply();
  let undone = false;
  const timer = setTimeout(async () => {
    if (undone) return;
    if (!(await run(commit, onError))) revert();
  }, 5000);
  toasts.add({
    title,
    timeout: 5000,
    actions: [
      {
        children: "Undo",
        variant: "secondary",
        size: "sm",
        onClick: () => {
          undone = true;
          clearTimeout(timer);
          revert();
          toasts.close();
        },
      },
    ],
  });
}

function updateDevice(id: string, patch: Partial<Device>) {
  setState((s) => ({ devices: s.devices.map((d) => (d.id === id ? { ...d, ...patch } : d)) }));
}

// ---------- actions ----------
// Status changes (online, offline, connected) are never guessed here. They come from the backend via hydrate().

export const actions = {
  /** Startup: ask the backend for an existing session. No backend means nobody is signed in. */
  async restoreSession() {
    let me: Me | null = null;
    try {
      me = await backend.restoreSession();
      if (!me) await actions.refreshAuthStatus();
    } catch (e) {
      failed("Couldn't check your sign-in", e);
    }
    setState({ me, authReady: true });
  },

  /** For the signed-out page: is there an account yet, and which methods are set up. */
  async refreshAuthStatus() {
    try {
      const { setupNeeded, methods } = await backend.authStatus();
      setState({ setupNeeded, signInMethods: methods });
    } catch {
      // Without a backend the page still shows every method; each one explains itself on use.
    }
  },

  /** Resolves to "ok", "code" when the authenticator code is needed next, or false. */
  async signIn(method: "passkey" | "password" | "sso", email: string, password?: string): Promise<"ok" | "code" | false> {
    try {
      const result = await backend.signIn(method, email, password);
      if (result === "needs-code") return "code";
      if (result === "redirecting") return "ok";
      setState({ me: result });
      return "ok";
    } catch (e) {
      failed("Couldn't sign in", e);
      return false;
    }
  },

  async verifyCode(code: string) {
    try {
      setState({ me: await backend.verifyCode(code) });
      return true;
    } catch (e) {
      failed("Couldn't sign in", e);
      return false;
    }
  },

  async createAccount(name: string, email: string, password?: string) {
    try {
      const me = await backend.createAccount(name, email, password);
      setState({ me, setupNeeded: false });
      return true;
    } catch (e) {
      failed("Couldn't create your account", e);
      return false;
    }
  },

  async updateProfile(name: string, email: string) {
    try {
      const me = await backend.updateProfile(name, email);
      setState({ me });
      toasts.add({ title: "Profile saved", timeout: 3000 });
      return true;
    } catch (e) {
      failed("Couldn't save your profile", e);
      return false;
    }
  },

  addPasskey: (name: string, kind: "passkey" | "key") =>
    kind === "key"
      ? run(() => backend.addPasskey(name, kind), "Couldn't add the security key", "Security key added")
      : run(() => backend.addPasskey(name, kind), "Couldn't add the passkey", "Passkey added"),

  changePassword: (current: string, next: string) =>
    run(() => backend.changePassword(current, next), "Couldn't save the password", current ? "Password updated" : "Password set"),

  async startAuthenticator() {
    try {
      return await backend.startAuthenticator();
    } catch (e) {
      failed("Couldn't set up the authenticator app", e);
      return null;
    }
  },

  confirmAuthenticator: (code: string) => run(() => backend.confirmAuthenticator(code), "Couldn't turn on the authenticator app", "Authenticator app is on"),
  disableAuthenticator: () => run(() => backend.disableAuthenticator(), "Couldn't turn off the authenticator app", "Authenticator app is off"),
  saveSso: (config: SsoConfig) => run(() => backend.saveSso(config), "Couldn't save single sign-on", "Single sign-on saved"),
  disableSso: () => run(() => backend.disableSso(), "Couldn't turn off single sign-on", "Single sign-on is off"),

  async signOut() {
    if (await run(() => backend.signOut(), "Couldn't sign out")) {
      setState({ me: null, paletteOpen: false, dialog: { kind: null, payload: {} }, authSettings: null });
      void actions.refreshAuthStatus();
    }
  },

  togglePin(id: string) {
    const d = deviceById(id);
    if (!d) return;
    if (d.pinned) pins.delete(id);
    else pins.add(id);
    localStorage.setItem(PINS, JSON.stringify([...pins]));
    updateDevice(id, { pinned: !d.pinned });
  },

  addDevice: (name: string, code: string) => run(() => backend.addDevice(name, code), "Couldn't pair the device", "Device paired"),

  async editDevice(id: string, name: string, type: DeviceType) {
    const d = deviceById(id);
    if (!d) return false;
    const ok = await run(() => backend.editDevice(id, name.trim() || d.name, type), "Couldn't update the device", "Device updated");
    if (ok) updateDevice(id, { name: name.trim() || d.name, type });
    return ok;
  },

  async saveDeviceSettings(id: string, settings: DeviceSettings, name: string) {
    const d = deviceById(id);
    if (!d) return false;
    const ok = await run(() => backend.saveDeviceSettings(id, settings, name.trim() || d.name), "Couldn't save the settings", "Settings saved");
    if (ok) updateDevice(id, { settings, name: name.trim() || d.name });
    return ok;
  },

  removeDevice(id: string) {
    const before = state.devices;
    const sessionsBefore = state.sessions;
    const d = deviceById(id);
    if (!d) return;
    undoable(
      `${d.name} removed`,
      () => setState((s) => ({ devices: s.devices.filter((x) => x.id !== id), sessions: s.sessions.filter((x) => x.deviceId !== id) })),
      () => setState({ devices: before, sessions: sessionsBefore }),
      () => backend.removeDevice(id),
      `Couldn't remove ${d.name}`,
    );
  },

  restart: (id: string) => run(() => backend.restart(id), "Couldn't restart the device", `Restarting ${deviceById(id)?.name ?? "the device"}`),
  wake: (id: string) => run(() => backend.wake(id), "Couldn't send the wake signal", `Wake signal sent to ${deviceById(id)?.name ?? "the device"}`),
  power: (id: string, what: "Sleep" | "Shut down") =>
    run(() => backend.power(id, what), what === "Sleep" ? "Couldn't put the device to sleep" : "Couldn't shut down the device", what === "Sleep" ? "Going to sleep" : "Shutting down"),
  openTool: (id: string, tool: "terminal" | "files") => run(() => backend.openTool(id, tool), tool === "terminal" ? "Couldn't open a terminal" : "Couldn't open file transfer"),

  async disconnect(sessionId: string) {
    const ses = state.sessions.find((s) => s.id === sessionId);
    if (!ses) return;
    const d = deviceById(ses.deviceId);
    if (await run(() => backend.disconnect(sessionId), "Couldn't disconnect the session")) {
      setState((s) => ({ sessions: s.sessions.filter((x) => x.id !== sessionId), endedBanner: `${ses.user}'s session on ${d?.name ?? "the device"} ended.` }));
    }
  },

  endOwnSession: (deviceId: string) => run(() => backend.endOwnSession(deviceId), "Couldn't end the session"),
  takeOver: (deviceId: string) => run(() => backend.takeOver(deviceId), "Couldn't take over the session"),
  sendKeys: (deviceId: string, combo: string) => run(() => backend.sendKeys(deviceId, combo), `Couldn't send ${combo}`),
  sendClipboard: (deviceId: string) => run(() => backend.sendClipboard(deviceId), "Couldn't send the clipboard"),

  async createGuestLink(req: GuestLinkRequest): Promise<GuestLink | null> {
    try {
      const link = await backend.createGuestLink(req);
      setState((s) => ({ guestLinks: [link, ...s.guestLinks] }));
      return link;
    } catch (e) {
      failed("Couldn't create the link", e);
      return null;
    }
  },

  async revokeLink(id: string) {
    if (await run(() => backend.revokeLink(id), "Couldn't revoke the link", "Link revoked")) setState((s) => ({ guestLinks: s.guestLinks.filter((g) => g.id !== id) }));
  },

  inviteUser: (email: string, role: string, expiry: string) => run(() => backend.inviteUser(email, role, expiry), "Couldn't send the invite", `Invite sent to ${email}`),

  removeUser(id: string) {
    const before = state.users;
    const u = state.users.find((x) => x.id === id);
    if (!u) return;
    undoable(
      `${u.name} removed`,
      () => setState((s) => ({ users: s.users.filter((x) => x.id !== id) })),
      () => setState({ users: before }),
      () => backend.removeUser(id),
      `Couldn't remove ${u.name}`,
    );
  },

  changeRole(id: string, role: Role) {
    const before = state.users;
    const u = state.users.find((x) => x.id === id);
    if (!u) return;
    undoable(
      `${u.name} is now ${role === "Admin" ? "an admin" : role.toLowerCase()}`,
      () => setState((s) => ({ users: s.users.map((x) => (x.id === id ? { ...x, role } : x)) })),
      () => setState({ users: before }),
      () => backend.changeRole(id, role),
      `Couldn't change ${u.name}'s role`,
    );
  },

  async renamePasskey(id: string, name: string) {
    if (!name.trim()) return;
    if (await run(() => backend.renamePasskey(id, name.trim()), "Couldn't rename the passkey"))
      setState((s) => ({ passkeys: s.passkeys.map((p) => (p.id === id ? { ...p, name: name.trim() } : p)) }));
  },

  async deletePasskey(id: string) {
    if (await run(() => backend.deletePasskey(id), "Couldn't delete the passkey", "Passkey deleted")) setState((s) => ({ passkeys: s.passkeys.filter((p) => p.id !== id) }));
  },

  async saveServer(next: ServerSettings) {
    if (!(await run(() => backend.saveServer(next), "Couldn't save the settings", "Settings saved"))) return false;
    // Session defaults on the Settings page are the same values Reset to defaults restores.
    setState((s) => ({
      server: next,
      sessionDefaults: {
        ...s.sessionDefaults,
        quality: next.defQuality,
        frameRate: next.defFrameRate,
        audio: next.defAudio,
        resolution: next.defResolution,
        clipboard: next.defClipboard,
        lockMouse: next.defLockMouse,
        cursor: next.defCursor,
        codec: next.defCodec,
      },
    }));
    return true;
  },

  restartService: (id: string, name: string) => run(() => backend.restartService(id), `Couldn't restart ${name}`, `Restarting ${name}`),
  /** A failed check still shows the update button, which then says what went wrong. */
  async checkForUpdates() {
    if (!state.me || !state.server.checkUpdates) return;
    try {
      setState({ releases: await backend.checkForUpdates() });
    } catch (e) {
      setState({ releases: { current: "", releases: [], error: e instanceof NotConnectedError ? "No backend is connected yet." : e instanceof Error ? e.message : String(e) } });
    }
  },
  installUpdate: (version: string) => run(() => backend.installUpdate(version), "Couldn't update Remote", `Updating to ${version}`),
  updateService: (id: string, name: string) => run(() => backend.updateService(id), `Couldn't update ${name}`, `Updating ${name}`),

  async saveBackupSettings(next: BackupSettings) {
    if (await run(() => backend.saveBackupSettings(next), "Couldn't save the backup settings", "Backup settings saved")) setState({ backupSettings: next });
  },
  backUpNow: () => run(() => backend.backUpNow(), "Couldn't start a backup", "Backup started"),
  restoreBackup: (id: string) => run(() => backend.restoreBackup(id), "Couldn't restore the backup", "Restoring the backup"),
  downloadBackup: (id: string) => run(() => backend.downloadBackup(id), "Couldn't download the backup"),

  setSessionSetting(deviceId: string, key: keyof SessionSettings, value: SessionSettings[keyof SessionSettings]) {
    setState((s) => ({ sessionSettings: { ...s.sessionSettings, [deviceId]: { ...(s.sessionSettings[deviceId] ?? s.sessionDefaults), [key]: value } } }));
  },

  resetSessionSettings(deviceId: string) {
    const before = state.sessionSettings[deviceId];
    setState((s) => ({ sessionSettings: { ...s.sessionSettings, [deviceId]: { ...s.sessionDefaults } } }));
    toasts.add({
      title: "Session settings reset",
      timeout: 5000,
      actions: [
        {
          children: "Undo",
          variant: "secondary",
          size: "sm",
          onClick: () => {
            setState((s) => ({ sessionSettings: { ...s.sessionSettings, [deviceId]: before } }));
            toasts.close();
          },
        },
      ],
    });
  },
};

export function sessionSettingsFor(deviceId: string) {
  return state.sessionSettings[deviceId] ?? state.sessionDefaults;
}

export function differsFromDefaults(settings: SessionSettings, defaults: SessionSettings) {
  return (Object.keys(defaults) as (keyof SessionSettings)[]).filter((k) => settings[k] !== defaults[k]).length;
}
