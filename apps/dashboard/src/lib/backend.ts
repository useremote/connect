// Dashboard boundary for the same-origin server and stream client.
import type { Access, ConnectPhase, Device, DeviceSettings, DeviceType, Me, PersonalSettings, ReleaseCheck, ServerSettings, SignInMethods } from "./types";
import type { DevicePolicy, OutgoingInvitation, UserPermissionEdit } from "./types";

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

/** A computer that asked to be paired in this browser (Pair on device), with the code it shows, to compare. */
export interface PairingRequestPreview extends PairingPreview {
  code: string;
}

/** A password sign-in may need the authenticator code next; single sign-on leaves the page. */
export type SignInResult = Me | "needs-code";

/**
 * An invitation. The Owner or an Admin copies the link and sends it; it works once, for ten minutes. Whoever opens it
 * chooses a username and a way to sign in, then waits for approval. Only the Owner invites an Admin, who has every
 * permission on every device, so those fields are left out then.
 */
export interface InviteRequest {
  /** Include all currently paired devices (now and later) only when explicitly requested. */
  allDevices: boolean;
  /** Explicit selections. */
  deviceIds: string[];
  /** Control ("user") or View only ("view"). */
  access: "user" | "view";
  /** What the person is given beyond viewing or controlling. Off unless set. */
  permissions?: { clipboard?: boolean; files?: boolean; elevated?: boolean; terminal?: boolean };
  /** A whole number from 1 to 8760. Set, the person loses access after that many hours from approval. */
  hours?: number;
  role?: "Admin" | "User";
  delivery: "copy";
}

export type PairingSetup = { code: string; expiresIn: number; pin?: string; fingerprint?: string; link?: string };

export interface Backend {
  // devices
  /** The computer waiting with this code and the address it connected from, without pairing it or using the code up. */
  previewDevice(pairingCode: string): Promise<PairingPreview>;
  /** Pairs the computer showing this code. Its name and icon come from Remote Host. */
  addDevice(pairingCode: string): Promise<void>;
  /** A code for Remote Host, with this dashboard's address in front (host[:port]/XXXXX-XXXXX). A new one replaces the last. May ask the owner to confirm it's them. */
  /** With `link` (a remote-host:// pairing link carrying the server's certificate pin) and its QR code when the server
   * presents its own certificate. */
  createPairingCode(): Promise<PairingSetup>;
  /** Withdraws the code from createPairingCode, if it is still unused. */
  cancelPairingCode(): Promise<void>;
  /** The computer behind a Pair on device request. Nothing is used up. */
  previewPairingRequest(request: string): Promise<PairingRequestPreview>;
  /** Pairs the computer behind a Pair on device request. May ask the owner to confirm it's them. */
  confirmPairingRequest(request: string): Promise<void>;
  /** Ends a Pair on device request without pairing. */
  denyPairingRequest(request: string): Promise<void>;
  editDevice(id: string, name: string, type: DeviceType, organization: Device["organization"]): Promise<void>;
  saveDeviceSettings(id: string, settings: DeviceSettings, name: string): Promise<void>;
  saveDevicePolicy(id: string, policy: DevicePolicy): Promise<void>;
  removeDevice(id: string): Promise<void>;
  refreshDashboard(): Promise<void>;

  // sessions
  /** Resolves when the stream is ready. Call `onPhase` as it moves through approval and connecting. */
  connect(deviceId: string, access: Access, onPhase: (phase: ConnectPhase) => void, signal: AbortSignal, replaceSession?: string): Promise<void>;
  endOwnSession(deviceId: string): Promise<void>;
  disconnect(sessionId: string): Promise<void>;
  setSessionAccess(sessionId: string, level: Access): Promise<void>;
  approveSession(sessionId: string): Promise<void>;
  /** Mounts the remote stream into `el` and returns a cleanup function. */
  mountStream(deviceId: string, el: HTMLElement, access: Access): (() => void) | void;
  sendKeys(deviceId: string, combo: string): Promise<void>;
  /** Owner only. Deletes one ended session from history. The deletion is recorded as a security event. */
  deleteHistorySession(id: string): Promise<void>;
  /** Owner only. Deletes every ended session from history. Events are kept, and the clearing is recorded. */
  clearHistory(): Promise<void>;
  /** Owner only. Deletes ordinary activity events. Security events are never deleted, and the clearing is recorded as one. */
  clearActivity(): Promise<void>;

  // access
  /** Resolves with `url` when `delivery` is "copy". */
  inviteUser(req: InviteRequest): Promise<{ url: string; pin: string }>;
  approveInvite(id: string, userId: string): Promise<void>;
  /** Owner only: makes this approved account the Owner, and the old Owner an Admin. Asks the Owner to confirm it's them. `confirm` is the new Owner's username, typed. */
  transferOwnership(userId: string, confirm: string): Promise<void>;
  /** Your own username. The old one is kept on the account and reserved for 30 days. Asks you to confirm it's you. */
  changeUsername(username: string): Promise<string>;
  /** Another account's username: the Owner for anyone, an Admin for a User. */
  renameUser(accountId: string, username: string): Promise<string>;
  /** Deletes your own account after typing its username and confirming with a passkey or authenticator code. The Owner can't until ownership moves. */
  deleteOwnAccount(confirm: string): Promise<void>;
  /** Deletes another account: the Owner any, an Admin a User. Needs the typed username and a passkey or authenticator code. */
  deleteUser(accountId: string, confirm: string): Promise<void>;
  /** Asks the server whether this session may still do something on the device. The server checks again on every request and message. */
  checkAllowed(deviceId: string, action: "terminal" | "files" | "clipboard" | "elevated" | "input"): Promise<boolean>;
  saveUserPermissions(id: string, edits: UserPermissionEdit): Promise<void>;
  savePreferences(settings: Partial<PersonalSettings>): Promise<void>;
  /** Cancels an unclaimed invitation. */
  removeUser(id: string): Promise<void>;
  /** Invitations nobody has used yet: every one for the Owner, an Admin's own for an Admin. */
  listInvitations(): Promise<OutgoingInvitation[]>;
  /** The link or the PIN of one invitation, to copy. May ask the person to confirm it's them. */
  copyInvitation(id: string, what: "link" | "pin"): Promise<string>;
  /** Deletes an invitation nobody has used yet. Its link and PIN stop working. */
  deleteInvitation(id: string): Promise<void>;
  renamePasskey(id: string, name: string): Promise<void>;
  deletePasskey(id: string): Promise<void>;
  /** Called once at startup. Resolve with the signed-in user if a session already exists, or null. */
  restoreSession(): Promise<Me | null>;
  /** Resolve with the signed-in user, "needs-code" for the authenticator step, or reject with a message to show. */
  signIn(method: "passkey" | "key" | "password", username: string, password?: string): Promise<SignInResult>;
  /** The six-digit authenticator code after a password. */
  verifyCode(code: string): Promise<Me>;
  signOut(): Promise<void>;
  /** For the signed-out page: whether an account exists yet, and which sign-in methods are set up. Ask after restoreSession(). */
  authStatus(): Promise<{ setupNeeded: boolean; setupCodeNeeded: boolean; methods: SignInMethods }>;
  /**
   * The first account, the Owner: with a passkey, or with a password when one is given, then sign in. `setupCode` is
   * the code from the Remote Server app when the server asks for one; without it the code from the app's link is used.
   */
  createAccount(name: string, username: string, password?: string, setupCode?: string): Promise<Me>;
  updateProfile(name: string): Promise<Me>;
  // The methods below update `passkeys` and `authSettings` through hydrate().
  /** Create another passkey, or a security key, for the signed-in owner. An empty name gets a dated one. */
  addPasskey(name: string, kind: "passkey" | "key"): Promise<void>;
  /** Leave `current` empty when no password is set yet. */
  changePassword(current: string, next: string): Promise<void>;
  /** Authenticator app setup, step 1: the QR code (a data: URL) and the key to type in. */
  startAuthenticator(): Promise<{ qr: string; secret: string }>;
  confirmAuthenticator(code: string): Promise<void>;
  disableAuthenticator(): Promise<void>;

  // server
  /** Releases on GitHub newer than this dashboard, newest first. The Owner and Admins only. The dashboard cannot install them; its owner updates the deployment. */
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
