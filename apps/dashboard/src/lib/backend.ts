// The one seam between the dashboard and the real services (MeshCentral, LuminalShine,
// Moonlight Web Stream). Implement `Backend`, then call `connectBackend(impl)` before render
// in main.tsx. Load data with `hydrate()` from store.ts, at startup and whenever it changes.
//
// Until a backend is connected, every action rejects with NotConnectedError and the UI says so.
// Nothing pretends to succeed.

import type { Access, BackupSettings, ConnectPhase, DeviceSettings, DeviceType, Me, ReleaseCheck, ServerSettings, SignInMethods, SsoConfig } from "./types";

/** A password sign-in may need the authenticator code next; single sign-on leaves the page. */
export type SignInResult = Me | "needs-code" | "redirecting";

/** An invitation. Only the owner may send one. The invited account is always a User. */
export interface InviteRequest {
  email: string;
  /** The device the invited person may use. */
  deviceId: string;
  access: Access;
  /** A whole number from 1 to 8760. Set, the person is a Temporary User and loses access after that many hours. */
  hours?: number;
  /** "email" sends the invitation. "copy" returns the link for the owner to pass on. */
  delivery: "email" | "copy";
}

export interface Backend {
  // devices
  addDevice(name: string, pairingCode: string): Promise<void>;
  editDevice(id: string, name: string, type: DeviceType): Promise<void>;
  saveDeviceSettings(id: string, settings: DeviceSettings, name: string): Promise<void>;
  removeDevice(id: string): Promise<void>;
  restart(id: string): Promise<void>;
  wake(id: string): Promise<void>;
  power(id: string, action: "Sleep" | "Shut down"): Promise<void>;
  /** Opens a terminal or file transfer for a device, usually in MeshCentral. */
  openTool(id: string, tool: "terminal" | "files"): Promise<void>;

  // sessions
  /** Resolves when the stream is ready. Call `onPhase` as it moves through waking, approval and connecting. */
  connect(deviceId: string, onPhase: (phase: ConnectPhase) => void, signal: AbortSignal): Promise<void>;
  endOwnSession(deviceId: string): Promise<void>;
  disconnect(sessionId: string): Promise<void>;
  takeOver(deviceId: string): Promise<void>;
  /** Mounts the remote stream into `el` and returns a cleanup function. */
  mountStream(deviceId: string, el: HTMLElement): (() => void) | void;
  sendKeys(deviceId: string, combo: string): Promise<void>;
  sendClipboard(deviceId: string): Promise<void>;

  // access
  /** Resolves with `url` when `delivery` is "copy". */
  inviteUser(req: InviteRequest): Promise<{ url?: string }>;
  /** Revokes the person's access. */
  removeUser(id: string): Promise<void>;
  renamePasskey(id: string, name: string): Promise<void>;
  deletePasskey(id: string): Promise<void>;
  /** Called once at startup. Resolve with the signed-in user if a session already exists, or null. */
  restoreSession(): Promise<Me | null>;
  /** Resolve with the signed-in user, "needs-code" for the authenticator step, or reject with a message to show. */
  signIn(method: "passkey" | "password" | "sso", email: string, password?: string): Promise<SignInResult>;
  /** The six-digit authenticator code after a password. */
  verifyCode(code: string): Promise<Me>;
  signOut(): Promise<void>;
  /** For the signed-out page: whether an account exists yet, and which sign-in methods are set up. Ask after restoreSession(). */
  authStatus(): Promise<{ setupNeeded: boolean; methods: SignInMethods }>;
  /** Create the account with a passkey, or with a password when one is given, then sign in. */
  createAccount(name: string, email: string, password?: string): Promise<Me>;
  updateProfile(name: string, email: string): Promise<Me>;
  // The methods below update `passkeys` and `authSettings` through hydrate().
  /** Create another passkey, or a security key, for the signed-in owner. An empty name gets a dated one. */
  addPasskey(name: string, kind: "passkey" | "key"): Promise<void>;
  /** Leave `current` empty when no password is set yet. */
  changePassword(current: string, next: string): Promise<void>;
  /** Authenticator app setup, step 1: the QR code (a data: URL) and the key to type in. */
  startAuthenticator(): Promise<{ qr: string; secret: string }>;
  confirmAuthenticator(code: string): Promise<void>;
  disableAuthenticator(): Promise<void>;
  saveSso(config: SsoConfig): Promise<void>;
  disableSso(): Promise<void>;

  // server
  /** Releases on GitHub newer than this dashboard, newest first. */
  checkForUpdates(): Promise<ReleaseCheck>;
  /** Install a release. The dashboard resets while it does. */
  installUpdate(version: string): Promise<void>;
  saveServer(settings: ServerSettings): Promise<void>;
  restartService(id: string): Promise<void>;
  updateService(id: string): Promise<void>;
  saveBackupSettings(settings: BackupSettings): Promise<void>;
  backUpNow(): Promise<void>;
  restoreBackup(id: string): Promise<void>;
  downloadBackup(id: string): Promise<void>;
}

export class NotConnectedError extends Error {
  constructor() {
    super("No backend is connected yet.");
  }
}

export const notConnected = new Proxy({} as Backend, {
  get: (_t, key) =>
    key === "mountStream"
      ? () => undefined
      : key === "restoreSession"
        ? () => Promise.resolve(null)
        : () => Promise.reject(new NotConnectedError()),
});

export let backend: Backend = notConnected;
/** True once devices and streaming are connected, not just sign-in. */
export let backendConnected = false;

/** Pass `authOnly` while only sign-in is real, so device and stream screens keep saying nothing is connected. */
export function connectBackend(impl: Backend, { authOnly = false } = {}) {
  backend = impl;
  backendConnected = !authOnly;
}
