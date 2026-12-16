// Dashboard boundary for the same-origin server and stream client.
import type { Access, ConnectPhase, Device, DeviceSettings, DeviceType, Me, ReleaseCheck, ServerSettings, SignInMethods, SsoConfig } from "./types";
import type { DevicePolicy, GrantPermissions, TemporaryPermissionRequest } from "./types";

/** A computer waiting to be paired, as the dashboard server saw it connect. Only the owner sees this. */
export interface PairingPreview {
  name: string;
  type: DeviceType;
  /** The address its pairing request came from. */
  ip: string;
  /** Whether that is exactly this browser's own address. */
  sameAddress: boolean;
  /** Whether it shares this browser's network without being the same address: the same IPv6 /64. */
  sameNetwork: boolean;
  expiresAt: string;
}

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
  delivery: "copy";
}

export interface Backend {
  // devices
  /** The computer waiting with this code and the address it connected from, without pairing it or using the code up. */
  previewDevice(pairingCode: string): Promise<PairingPreview>;
  /** Pairs the computer showing this code. Its name and icon come from the Remote app. */
  addDevice(pairingCode: string): Promise<void>;
  editDevice(id: string, name: string, type: DeviceType, organization: Device["organization"]): Promise<void>;
  saveDeviceSettings(id: string, settings: DeviceSettings, name: string): Promise<void>;
  saveDevicePolicy(id: string, policy: DevicePolicy): Promise<void>;
  removeDevice(id: string): Promise<void>;
  refreshDashboard(): Promise<void>;

  // sessions
  /** Resolves when the stream is ready. Call `onPhase` as it moves through approval and connecting. */
  connect(deviceId: string, access: Access, onPhase: (phase: ConnectPhase) => void, signal: AbortSignal): Promise<void>;
  endOwnSession(deviceId: string): Promise<void>;
  disconnect(sessionId: string): Promise<void>;
  approveSession(sessionId: string): Promise<void>;
  /** Mounts the remote stream into `el` and returns a cleanup function. */
  mountStream(deviceId: string, el: HTMLElement, access: Access): (() => void) | void;
  sendKeys(deviceId: string, combo: string): Promise<void>;
  /** Owner only. Deletes one ended session from history. The deletion is recorded as a security event. */
  deleteHistorySession(id: string): Promise<void>;
  /** Owner only. Deletes every ended session from history. Events are kept, and the clearing is recorded. */
  clearHistory(): Promise<void>;

  // access
  /** Resolves with `url` when `delivery` is "copy". */
  inviteUser(req: InviteRequest): Promise<{ url: string }>;
  approveInvite(id: string, email: string): Promise<void>;
  saveGrantPermissions(id: string, permissions: GrantPermissions): Promise<void>;
  grantTemporaryPermission(request: TemporaryPermissionRequest): Promise<void>;
  revokeTemporaryPermission(id: string): Promise<void>;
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
  /** Releases on GitHub newer than this dashboard, newest first. The dashboard cannot install them; its owner updates the deployment. */
  checkForUpdates(): Promise<ReleaseCheck>;
  saveServer(settings: ServerSettings): Promise<void>;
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
export function connectBackend(impl: Backend) {
  backend = impl;
}
