// Data shapes for every screen. The app starts with no records: real data arrives through
// `hydrate()` in store.ts, filled by your Backend implementation (see backend.ts).

export type DeviceType = "desktop" | "laptop" | "server" | "mini-pc" | "monitor" | "tv" | "console" | "tablet" | "phone" | "vm";
export type DeviceStatus = "online" | "connected" | "offline";

export interface Health {
  cpu: number;
  memory: [used: number, total: number];
  disk: [used: number, total: number, unit: string];
  gpu?: { load: number; note: string };
}

export interface Display {
  id: string;
  label: string;
  resolution?: string;
}

export interface DeviceSettings {
  resolution: string;
  frameRate: string;
  quality: string;
  audio: boolean;
  clipboard: boolean;
  shortcuts: boolean;
  files: boolean;
}

export interface Device {
  id: string;
  name: string;
  os: string;
  address: string;
  type: DeviceType;
  status: DeviceStatus;
  /** Human-readable, for example "Today, 09:12". */
  lastUsed: string;
  /** Host software and version, for example "LuminalShine 26.12.0". */
  host: string;
  pinned: boolean;
  path: "Direct" | "Relayed";
  needsApproval?: boolean;
  /** Name of the device that relays Wake-on-LAN for this one, if any. */
  wakeRelay?: string;
  health?: Health;
  details: [label: string, value: string, tone?: "warning"][];
  activity: [text: string, when: string][];
  displays?: Display[];
  settings: DeviceSettings;
}

export type Role = "Admin" | "User" | "Temporary user" | "Guest";

export interface Session {
  id: string;
  deviceId: string;
  userId?: string;
  user: string;
  initials: string;
  role: Role;
  client: string;
  ip: string;
  minutes: number;
  since: string;
  latency: number;
}

export interface User {
  id: string;
  name: string;
  initials: string;
  email: string;
  role: Role;
  methods: string;
  lastActive: string;
  you?: boolean;
}

/** The signed-in user. */
export interface Me {
  id: string;
  name: string;
  initials: string;
  email: string;
  role: Role;
  /** For example "Last changed Sep 14". */
  passwordDetail?: string;
}

export interface GuestLink {
  id: string;
  label: string;
  url: string;
  deviceId: string;
  access: "View only" | "Full control";
  expires: string;
  uses: string;
}

export interface AuditEvent {
  id: string;
  time: string;
  user: string;
  tag: "Guest link" | "Session" | "Power" | "Sign-in" | "Settings" | "User";
  text: string;
  target: string;
  ip: string;
}

export interface HistoryEntry {
  id: string;
  device: string;
  user: string;
  started: string;
  duration: string;
  client: string;
  result: "Connected" | "Ended" | "Ended by admin";
}

export interface Passkey {
  id: string;
  name: string;
  /** "key" is a security key; the rest are passkeys. */
  kind: "pc" | "phone" | "manager" | "key";
  added: string;
  lastUsed: string;
}

export interface Service {
  id: string;
  name: string;
  detail: string;
  status: "running" | "stopped" | "error";
  version: string;
  uptime: string;
  /** What restarting it interrupts, shown in the confirm. */
  restartWarning: string;
}

export type { Release, ReleaseCheck } from "../../../shared/releases";

export interface UpdateInfo {
  serviceId: string;
  name: string;
  current: string;
  available: string;
  releaseNotesUrl?: string;
}

export interface Backup {
  id: string;
  when: string;
  size: string;
  kind: string;
  /** True for the backup that matches the current setup. */
  current?: boolean;
}

/** Live numbers for an open stream, pushed by the stream client. */
export interface StreamStats {
  connection?: string;
  latencyMs?: number;
  bitrate?: string;
  fps?: number;
  droppedFrames?: string;
  resolution?: string;
  codec?: string;
  decoder?: string;
}

export type ConnectPhase = "waking" | "approval" | "connecting";

// ---------- defaults ----------
// Policy defaults for a new server. Fields that describe a specific installation start empty.

export const defaultServerSettings = {
  serverName: "",
  publicAddress: "",
  defQuality: "Balanced",
  defFrameRate: "60 fps",
  defAudio: true,
  defResolution: "Match window",
  defCodec: "Auto",
  defClipboard: "Both ways",
  defLockMouse: true,
  defCursor: false,
  maxSession: "No limit",
  idleDisconnect: "After 30 min",
  consent: "Never",
  fileTransfer: true,
  record: false,
  keepRecordings: "30 days",
  webAccess: "LAN only",
  webrtc: true,
  turn: "",
  upnp: false,
  twoStep: true,
  approveDevices: true,
  lockOnDisconnect: true,
  idleTimeout: "1 hour",
  lockout: "5 failed tries",
  staySignedIn: "7 days",
  passwordLength: "12 characters",
  newAccounts: "Invite only",
  defaultRole: "User",
  tempExpire: "After 7 days",
  guestExpire: "After 24 hours",
  smtp: "",
  emailOffline: true,
  emailNewPlace: true,
  webhook: "",
  channel: "Stable",
  checkUpdates: true,
  keepHistory: "90 days",
};

export type ServerSettings = typeof defaultServerSettings;

export const defaultSessionSettings = {
  quality: "Balanced",
  resolution: "Match window",
  scaling: "Fit to window",
  frameRate: "60 fps",
  monitor: "Primary display",
  cursor: false,
  hdr: false,
  audio: true,
  output: "Default",
  mic: false,
  clipboard: "Both ways",
  fileTransfer: true,
  mouseMode: "Absolute",
  lockMouse: true,
  shortcuts: true,
  layout: "Match remote",
  swapButtons: false,
  reverseScroll: false,
  gamepads: true,
  viewOnly: false,
  blankScreen: false,
  blockInput: false,
  codec: "Auto",
  stats: false,
};

export type SessionSettings = typeof defaultSessionSettings;

export const defaultDeviceSettings: DeviceSettings = { resolution: "Match window", frameRate: "60 fps", quality: "Balanced", audio: true, clipboard: true, shortcuts: false, files: true };

export const defaultBackupSettings = { auto: true, schedule: "Daily at 03:00", keep: "Last 14", location: "" };
export type BackupSettings = typeof defaultBackupSettings;

/** Which ways of signing in exist, as the signed-out sign-in page needs to know. */
export interface SignInMethods {
  passkey: boolean;
  password: boolean;
  sso: boolean;
}

/** What Account > Authentication shows besides the passkey list. Dates are ISO strings. */
export interface AuthSettings {
  password: { changedAt: string } | null;
  totp: { enabledAt: string } | null;
  sso: { issuer: string; clientId: string; linked: boolean } | null;
  /** The redirect URI to give the identity provider. */
  redirectUri: string;
}

export interface SsoConfig {
  issuer: string;
  clientId: string;
  /** Empty keeps the saved secret. */
  clientSecret: string;
}
