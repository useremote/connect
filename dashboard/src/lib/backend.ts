// The one seam between the dashboard and the real services (MeshCentral, LuminalShine,
// Moonlight Web Stream). Implement `Backend`, then call `connectBackend(impl)` before render
// in main.tsx. Load data with `hydrate()` from store.ts, at startup and whenever it changes.
//
// Until a backend is connected, every action rejects with NotConnectedError and the UI says so.
// Nothing pretends to succeed.

import type { BackupSettings, ConnectPhase, DeviceSettings, DeviceType, GuestLink, Me, Role, ServerSettings } from "./types";

export interface GuestLinkRequest {
  deviceId: string;
  label: string;
  viewOnly: boolean;
  /** "1 hour", "24 hours", "7 days" */
  expires: string;
  /** "Once", "5 times", "No limit" */
  uses: string;
  /** Someone at the device must allow each connection. */
  askApproval: boolean;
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
  createGuestLink(req: GuestLinkRequest): Promise<GuestLink>;
  revokeLink(id: string): Promise<void>;
  inviteUser(email: string, role: string, expiry: string): Promise<void>;
  removeUser(id: string): Promise<void>;
  changeRole(id: string, role: Role): Promise<void>;
  renamePasskey(id: string, name: string): Promise<void>;
  deletePasskey(id: string): Promise<void>;
  /** Called once at startup. Resolve with the signed-in user if a session already exists, or null. */
  restoreSession(): Promise<Me | null>;
  /** Resolve with the signed-in user, or reject with a message to show. */
  signIn(method: "passkey" | "password" | "sso", email: string, password?: string): Promise<Me>;
  signOut(): Promise<void>;

  // server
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

const notConnected = new Proxy({} as Backend, {
  get: (_t, key) =>
    key === "mountStream"
      ? () => undefined
      : key === "restoreSession"
        ? () => Promise.resolve(null)
        : () => Promise.reject(new NotConnectedError()),
});

export let backend: Backend = notConnected;
export let backendConnected = false;

export function connectBackend(impl: Backend) {
  backend = impl;
  backendConnected = true;
}
