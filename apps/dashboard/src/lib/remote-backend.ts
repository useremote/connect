import { startAuthentication, startRegistration } from "@simplewebauthn/browser";
import { notConnected, type Backend } from "./backend";
import { failed, hydrate, setState, type ServerData } from "./store";
import { closeStream, connectStream, mountStream, sendKeys } from "./stream";
import type { AuthSettings, Me, Passkey, ReleaseCheck, SignInMethods } from "./types";

type RegistrationOptions = Parameters<typeof startRegistration>[0]["optionsJSON"];
type AuthenticationOptions = Parameters<typeof startAuthentication>[0]["optionsJSON"];
interface ServerCredential {
  id: string;
  name: string;
  kind: Passkey["kind"];
  createdAt: string;
  lastUsedAt: string | null;
}
type ServerSettings = AuthSettings & { passkeys: ServerCredential[] };

export class ReverificationRequired extends Error {}

type StepUpHandler = (reason: string) => Promise<boolean>;
let stepUpHandler: StepUpHandler | null = null;

/** The mounted "Confirm it's you" dialog registers here. Returns the function that unregisters it. */
export function setStepUpHandler(handler: StepUpHandler) {
  stepUpHandler = handler;
  return () => {
    if (stepUpHandler === handler) stepUpHandler = null;
  };
}

const LASTING = "This gives someone lasting access, so confirm your identity first.";

/** Runs an action that may need a recent sign-in. If the server asks for one, the owner confirms and it runs once more. */
export async function withStepUp<T>(action: () => Promise<T>, reason = LASTING): Promise<T> {
  try {
    return await action();
  } catch (e) {
    if (!(e instanceof ReverificationRequired) || !stepUpHandler) throw e;
    if (!(await stepUpHandler(reason))) throw new Error("You didn't confirm it's you, so nothing changed.");
    return action();
  }
}

export async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(path, {
    method,
    credentials: "same-origin",
    headers: body === undefined ? {} : { "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (res.status === 204) return undefined as T;
  const data = await res.json().catch(() => null);
  if (res.status === 403 && data?.reverify === true) throw new ReverificationRequired("Confirm it's you.");
  if (!res.ok) throw new Error(data?.error ?? `The server answered ${res.status}.`);
  return data as T;
}

/** The browser's own wording for a closed or timed-out prompt is unhelpful, so say it plainly. */
async function prompt<T>(start: () => Promise<T>): Promise<T> {
  try {
    return await start();
  } catch (e) {
    const name = (e as { name?: string; cause?: { name?: string } })?.cause?.name ?? (e as { name?: string })?.name;
    if (name === "NotAllowedError" || name === "AbortError") throw new Error("The prompt was closed or timed out.");
    if (name === "InvalidStateError") throw new Error("This passkey or key is already added to Remote.");
    throw e instanceof Error ? e : new Error(String(e));
  }
}

const pad = (n: number) => String(n).padStart(2, "0");
/** "Passkey 12-12-2026 14:05", in this browser's time zone. */
function datedName(kind: "passkey" | "key", d = new Date()) {
  return `${kind === "key" ? "Security key" : "Passkey"} ${pad(d.getMonth() + 1)}-${pad(d.getDate())}-${d.getFullYear()} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

const dateFormat = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric", year: "numeric" });
const timeFormat = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });
function when(iso: string | null) {
  if (!iso) return "";
  const d = new Date(iso);
  return new Date().toDateString() === d.toDateString() ? `today, ${timeFormat.format(d)}` : dateFormat.format(d);
}

function show({ passkeys, ...authSettings }: ServerSettings) {
  hydrate({
    passkeys: passkeys.map((p) => ({ id: p.id, name: p.name, kind: p.kind, added: when(p.createdAt), lastUsed: when(p.lastUsedAt) })),
    authSettings,
  });
}

/** After any sign-in, load what Account > Authentication shows. */
async function signedIn(me: Me) {
  if (me.role === "Admin") show(await call<ServerSettings>("GET", "/api/auth/settings"));
  await dashboard();
  return me;
}

let status: { setupNeeded: boolean; methods: SignInMethods } = { setupNeeded: false, methods: { passkey: false, password: false, sso: false } };

async function register(path: string, body: unknown, kind: "passkey" | "key", name = "") {
  const optionsJSON = await call<RegistrationOptions>("POST", `${path}/options`, body);
  const response = await prompt(() => startRegistration({ optionsJSON }));
  return { response, passkeyName: name || datedName(kind) };
}

export async function authenticatePasskey<T>(purpose: "login" | "reverify") {
  const path = `/api/auth/${purpose}`;
  const optionsJSON = await call<AuthenticationOptions>("POST", `${path}/options`, {});
  const response = await prompt(() => startAuthentication({ optionsJSON }));
  return call<T>("POST", `${path}/verify`, response);
}

type AuthPart = Pick<
  Backend,
  | "restoreSession"
  | "authStatus"
  | "signIn"
  | "verifyCode"
  | "signOut"
  | "createAccount"
  | "updateProfile"
  | "addPasskey"
  | "renamePasskey"
  | "deletePasskey"
  | "changePassword"
  | "startAuthenticator"
  | "confirmAuthenticator"
  | "disableAuthenticator"
  | "saveSso"
  | "disableSso"
  | "checkForUpdates"
>;

const auth: AuthPart = {
  async restoreSession() {
    const session = await call<{ me: Me | null; setupNeeded: boolean; methods: SignInMethods }>("GET", "/api/auth/session");
    status = { setupNeeded: session.setupNeeded, methods: session.methods };
    return session.me && signedIn(session.me);
  },

  async authStatus() {
    const session = await call<{ setupNeeded: boolean; methods: SignInMethods }>("GET", "/api/auth/session");
    status = { setupNeeded: session.setupNeeded, methods: session.methods };
    return status;
  },

  async signIn(method, email, password) {
    if (method === "sso") {
      if (!status.methods.sso) throw new Error("Single sign-on isn't set up yet. Sign in another way, then configure it in Account settings.");
      const next = new URLSearchParams(window.location.search).get("next") ?? "";
      window.location.assign(`/api/auth/sso/start?next=${encodeURIComponent(next)}`);
      return "redirecting";
    }
    if (method === "password") {
      const result = await call<{ me?: Me; needsCode?: boolean }>("POST", "/api/auth/login/password", { email, password });
      return result.needsCode ? "needs-code" : signedIn(result.me!);
    }
    return signedIn((await authenticatePasskey<{ me: Me }>("login")).me);
  },

  async verifyCode(code) {
    return signedIn((await call<{ me: Me }>("POST", "/api/auth/login/code", { code })).me);
  },

  async signOut() {
    await call<void>("POST", "/api/auth/logout", {});
    stopRefresh();
    hydrate({ passkeys: [], devices: [], users: [], sessions: [], history: [], events: [], streamStats: {}, releases: null });
  },

  async createAccount(name, email, password) {
    if (password !== undefined) return signedIn((await call<{ me: Me }>("POST", "/api/auth/setup/password", { name, email, password })).me);
    const body = await register("/api/auth/setup", { name, email }, "passkey");
    return signedIn((await call<{ me: Me }>("POST", "/api/auth/setup/verify", body)).me);
  },

  async updateProfile(name, email) {
    return (await call<{ me: Me }>("PATCH", "/api/profile", { name, email })).me;
  },

  async addPasskey(name, kind) {
    const body = await register("/api/passkeys", { kind, name }, kind, name);
    show(await call<ServerSettings>("POST", "/api/passkeys/verify", body));
  },

  async renamePasskey(id, name) {
    await call<void>("PATCH", `/api/passkeys/${encodeURIComponent(id)}`, { name });
  },

  async deletePasskey(id) {
    await call<void>("DELETE", `/api/passkeys/${encodeURIComponent(id)}`);
  },

  async changePassword(current, next) {
    show(await call<ServerSettings>("PUT", "/api/password", { current, next }));
  },

  async startAuthenticator() {
    return call<{ qr: string; secret: string }>("POST", "/api/totp/setup", {});
  },

  async confirmAuthenticator(code) {
    show(await call<ServerSettings>("POST", "/api/totp/verify", { code }));
  },

  async disableAuthenticator() {
    show(await call<ServerSettings>("DELETE", "/api/totp"));
  },

  async saveSso(config) {
    show(await call<ServerSettings>("PUT", "/api/sso", config));
  },

  async disableSso() {
    show(await call<ServerSettings>("DELETE", "/api/sso"));
  },

  checkForUpdates() {
    return call<ReleaseCheck>("GET", "/api/update");
  },
};

let refresh: ReturnType<typeof setInterval> | undefined;
let generation = 0;
let polling = false;
export async function dashboard() {
  const request = ++generation;
  const data = await call<Partial<ServerData>>("GET", "/api/dashboard");
  if (request !== generation) return;
  hydrate(data);
  refresh ??= setInterval(async () => {
    if (document.visibilityState !== "visible" || polling) return;
    const id = generation;
    polling = true;
    try {
      const response = await fetch("/api/dashboard", { cache: "no-store", signal: AbortSignal.timeout(8000) });
      if (id !== generation) return;
      if (response.status === 401) {
        stopRefresh();
        setState({ me: null, authSettings: null, dialog: { kind: null, payload: {} }, devices: [], users: [], overrides: [],
          history: [], events: [], sessions: [], releases: null, passkeys: [], streamStats: {}, hostInfo: [], services: [] });
        return;
      }
      if (!response.ok) return;
      const fresh = await response.json() as Partial<ServerData>;
      if (id === generation) hydrate(fresh);
    } catch { /* Keep the last snapshot during a transient outage. */ }
    finally { polling = false; }
  }, 5000);
}

function stopRefresh() {
  ++generation;
  clearInterval(refresh);
  refresh = undefined;
}

async function change(method: string, path: string, body?: unknown) {
  await call(method, path, body);
  await dashboard();
}

async function changePermissions(method: string, path: string, body?: unknown) {
  // Narrowing goes through at once. Widening may ask the owner to confirm it's them first.
  await withStepUp(() => call(method, path, body));
  // A successful write must not be retried because the subsequent snapshot could not load.
  await dashboard().catch(error => failed("Couldn't refresh the dashboard after updating permissions", error));
}

const devices = {
  refreshDashboard: dashboard,
  approveInvite: (id, email) => withStepUp(() => change("POST", "/api/invitations/" + id + "/approve", { email })),
  previewDevice: pairingCode => call("POST", "/api/devices/preview", { pairingCode }),
  addDevice: pairingCode => withStepUp(() => change("POST", "/api/devices", { pairingCode }),
    "Pairing lets this computer connect to your dashboard, so confirm your identity first."),
  createPairingCode: () => withStepUp(() => call("POST", "/api/devices/codes"),
    "Whoever enters this code pairs a computer with your dashboard, so confirm your identity first."),
  cancelPairingCode: () => call("DELETE", "/api/devices/codes"),
  previewPairingRequest: request => call("POST", "/api/devices/requests/preview", { request }),
  confirmPairingRequest: request => withStepUp(() => change("POST", "/api/devices/requests/confirm", { request }),
    "Pairing lets this computer connect to your dashboard, so confirm your identity first."),
  denyPairingRequest: request => call("POST", "/api/devices/requests/deny", { request }),
  removeDevice: id => change("DELETE", "/api/devices/" + id),
  editDevice: (id, name, type, organization) => change("PATCH", "/api/devices/" + id, { name, type, organization }),
  saveDeviceSettings: (id, settings, name) => change("PATCH", "/api/devices/" + id, { settings, name }),
  saveDevicePolicy: (id, policy) => changePermissions("PUT", "/api/devices/" + encodeURIComponent(id) + "/policy", policy),
  saveGrantPermissions: (id, permissions) => changePermissions("PUT", "/api/grants/" + encodeURIComponent(id) + "/permissions", permissions),
  grantTemporaryPermission: request => changePermissions("POST", "/api/overrides", request),
  revokeTemporaryPermission: id => changePermissions("DELETE", "/api/overrides/" + encodeURIComponent(id)),
  saveServer: settings => change("PUT", "/api/settings", settings),
  async inviteUser(req) {
    const result = await withStepUp(() => call<{ url: string }>("POST", "/api/invitations", req));
    await dashboard();
    return result;
  },
  removeUser: id => change("DELETE", "/api/invitations/" + id),
  connect: (id, access, phase, signal) => connectStream(id, access, signal, phase),
  mountStream,
  async endOwnSession(id) { closeStream(id); },
  async sendKeys(id, combo) { sendKeys(id, combo); },
  disconnect: id => change("DELETE", "/api/sessions/" + id),
  deleteHistorySession: id => change("DELETE", "/api/history/sessions/" + encodeURIComponent(id)),
  clearHistory: () => change("DELETE", "/api/history/sessions", { confirm: "clear" }),
  approveSession: id => change("POST", "/api/sessions/" + id + "/approve"),
} satisfies Partial<Backend>;

export const remoteBackend = new Proxy({ ...auth, ...devices } as Backend, {
  get: (target, key: keyof Backend) => (key in target ? target[key] : notConnected[key]),
});
