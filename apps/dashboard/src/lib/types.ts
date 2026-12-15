// Data shapes for every screen. The app starts with no records: real data arrives through
// `hydrate()` in store.ts, filled by your Backend implementation (see backend.ts).

export type DeviceType = "desktop" | "laptop" | "server" | "mini-pc" | "monitor" | "tv" | "console" | "tablet" | "phone" | "vm";
export type DeviceStatus = "online" | "connected" | "offline";

export interface Health {
  enabled: boolean;
  /** Seconds since the host computer started. */
  uptime?: number;
  /** Seconds since the engine was started, only while it runs. */
  engineUptime?: number;
  /** Seconds since the Remote host app started. */
  appUptime?: number;
  cpu?: number;
  memory?: number;
  /** What the engine encodes (owner only). `gpus` lists the GPUs that encode, from engines that report them. */
  codecs?: { gpus?: EncoderGpu[] };
}

export interface EncoderGpu {
  name: string;
  /** Rank among GPUs of the same name, 1 when it is the only one. */
  number: number;
  codecs: string[];
}

export interface Display {
  id: string;
  label: string;
  resolution?: string;
}

export interface Device {
  organization?: { group: string; notes: string; notify: boolean };
  access: Access;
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
  policy?: DevicePolicy;
  health?: Health;
  details: [label: string, value: string, tone?: "warning"][];
  activity: [text: string, when: string][];
  displays?: Display[];
  settings: DeviceSettings;
}

export type Role = "Admin" | "User" | "Temporary User";

/** Remote desktop access, independent of dashboard ownership. */
export type Access = "full" | "user" | "view";

export type GrantPermissions = Partial<Pick<StreamPermissions, "clipboard" | "files" | "elevated">>;

export interface DevicePolicy {
  requireApproval: boolean;
  privacy: Required<GrantPermissions> & Pick<StreamPermissions, "audio">;
}

export interface TemporaryPermissionRequest {
  deviceId: string;
  email: string;
  access?: Access;
  permissions?: GrantPermissions;
  minutes: number;
}

export interface TemporaryPermission extends Omit<TemporaryPermissionRequest, "minutes"> {
  id: string;
  device?: string;
  expires: string;
  active: boolean;
}

export interface StreamPermissions {
  input: boolean;
  elevated: boolean;
  displays: boolean;
  clipboard: boolean;
  files: boolean;
  audio: boolean;
}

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
  access: Access;
  pending?: boolean;
}

export interface Grant {
  id: string;
  deviceId: string;
  device?: string;
  access: Access;
  expires?: string;
  hours?: number;
  inviteUntil?: string;
  pendingApproval?: boolean;
  status: string;
  permissions?: GrantPermissions;
}

export interface User {
  id: string;
  name: string;
  initials: string;
  /** Hidden from members when the row is the owner. */
  email?: string;
  role: Role;
  /** Absent for the owner and for accounts made before invitations carried access. */
  access?: Access;
  /** Human-readable end of a Temporary User's access, for example "In 3 days". */
  expires?: string;
  methods?: string;
  /** ISO time of the last sign-in, when known. */
  lastActive?: string;
  you?: boolean;
  status?: string;
  grants?: Grant[];
  pendingApproval?: boolean;
  device?: string;
  inviteUntil?: string;
  hours?: number;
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

export interface AuditEvent {
  id: string;
  time: string;
  user: string;
  tag: "Invite" | "Session" | "Device" | "Pairing" | "Sign-in" | "Settings" | "User" | "History" | "Power";
  text: string;
  target: string;
  ip: string;
  /** Security covers sign-ins, pairing, access changes and history deletions. */
  kind: "activity" | "security";
}

export interface HistoryEntry {
  id: string;
  device: string;
  user: string;
  started: string;
  duration: string;
  client: string;
  ended: string;
  result: string;
  /** The mode the session ran with. Empty for sessions recorded before it was kept. */
  access: Access | "";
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

export type { Release, ReleaseCheck } from "@remote/shared/releases";

export interface UpdateInfo {
  serviceId: string;
  name: string;
  current: string;
  available: string;
  releaseNotesUrl?: string;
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

export type ConnectPhase = "approval" | "connecting";

// ---------- settings ----------
// Every setting uses the key and the default of the Moonlight Web engine (linckosz/moonlight-web,
// main), as a flat object per scope. docs/settings.md lists each key, its scope and what is
// supported. The labels, options and limits that draw the controls live in settings.ts.

export type SettingValue = string | number | boolean;
export type SettingScope = "global" | "device" | "session";

/**
 * Global scope: the server's `server.json`, owner only. Saved with `backend.saveServer`.
 * The last block holds the defaults a new browser or device starts from; they also seed
 * `defaultSessionSettings` and `defaultDeviceSettings` when saved.
 */
export const defaultGlobalSettings = {
  // Server
  instance_name: "",
  session_idle_timeout_minutes: 30,
  max_allowed_frame_rate: 0,
  max_allowed_bitrate: 0,
  max_allowed_stream_resolution: "0x0",
  native_host_enabled: true,
  http_port: 80,
  https_port: 443,
  autostart_enabled: false,
  cert_auth_enabled: false,
  pair_request_internet: false,
  // Network
  internet_access_enabled: false,
  upnp_enabled: true,
  ice_udp_mux: true,
  stun_server: "",
  transport_mode: "auto",
  packet_marking: true,
  auto_ip_detection: true,
  lan_http_short_approval: true,
  lan_http_short_hours: 8,
  // Sessions
  multi_session_enabled: false,
  multi_session_level: "full",
  viewer_mic_allowed: true,
  virtual_display_exclusive: false,
  remote_desktop_return: true,
  keyboard_host_layout: false,
  // Diagnostics
  debug_mode: false,
  verbose_logs: false,
  // Defaults for new browsers and devices
  stream_preset: "balanced",
  stream_resolution: "auto-balanced",
  stream_aspect: "auto",
  stream_height: 1080,
  stream_custom_width: 1920,
  stream_custom_height: 1080,
  stream_fps: 0,
  stream_bitrate_auto: true,
  stream_bitrate: 20000,
  stream_adaptive: true,
  video_enhancement: "on",
  video_codec: "auto",
  hdr_enabled: false,
  chroma_444_enabled: false,
  mute_host_audio: false,
  gaming_mode: false,
  show_performance_stats: false,
  // Remote's own key: not part of the engine.
  check_updates: true,
};

export type GlobalSettings = typeof defaultGlobalSettings;
/** What `backend.saveServer` receives. */
export type ServerSettings = GlobalSettings;
export const defaultServerSettings = defaultGlobalSettings;

/**
 * Device scope: how the host machine is captured and what happens on it. Kept per device and saved
 * with `backend.saveDeviceSettings`.
 */
export const defaultDeviceSettings = {
  native_video_pipeline: "auto",
  encoder_gpu: "auto",
  native_tuning: "",
  displayId: -1,
  intra_refresh: false,
  governor_floor_percent: 20,
  video_codec: "auto",
  hdr_enabled: false,
  chroma_444_enabled: false,
  mute_host_audio: false,
  audio_source: "all",
  quit_app_on_stop: false,
  others_off: false,
};

export type DeviceSettings = typeof defaultDeviceSettings;

/** Session scope: this browser's choices for one device, kept in localStorage. */
export const defaultSessionSettings = {
  // The list of remote shortcuts, as JSON. Empty until saved; then the old pair below only seeds it (see shortcuts.ts).
  shortcut_bindings: "",
  shortcut_key: "off",
  shortcut_action: "Alt+Tab",
  stream_preset: "balanced",
  stream_resolution: "auto-balanced",
  video_enhancement_algo: "auto",
  stream_bitrate_preset: "balanced",
  stream_aspect: "auto",
  stream_height: 1080,
  stream_custom_width: 1920,
  stream_custom_height: 1080,
  stream_fps: 0,
  stream_bitrate: 20000,
  stream_bitrate_auto: true,
  // Remote's own keys, not the engine's: adaptation, scaling and local playback.
  stream_adaptive: true,
  stream_scale: "fit",
  playback_volume: 100,
  playback_muted: false,
  video_enhancement: "on",
  tearing_enabled: true,
  show_performance_stats: false,
  fullscreen_on_start: false,
  hide_fs_handle: false,
  gaming_mode: false,
  mouse_sensitivity: 1,
  invert_wheel: false,
  cmd_ctrl_swap: false,
  fullscreen_all_keys: false,
  /** "emulation": fingers drive the mouse (touch_screen picks absolute or trackpad). "native": each finger is a touch contact. */
  touch_input: "emulation",
  touch_screen: false,
  touch_sensitivity: 2.2,
  touch_pad_mode: "auto",
  touch_pad_scale: 0.85,
  touch_pad_opacity: 0.7,
  touch_pad_vibrate: true,
  touch_pad_outside: "mouse",
  power_save: false,
  mic_enabled: false,
  mic_quality: "voice",
};

export type SessionSettings = typeof defaultSessionSettings;

/** Keep only the known keys of a stored object, with the right type, filling gaps from `defaults`. */
export function normalizeSettings<T extends Record<string, SettingValue>>(defaults: T, raw: unknown): T {
  const out: Record<string, SettingValue> = { ...defaults };
  if (raw && typeof raw === "object")
    for (const [k, v] of Object.entries(raw as Record<string, unknown>)) if (Object.hasOwn(defaults, k) && typeof v === typeof defaults[k]) out[k] = v as SettingValue;
  return out as T;
}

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
