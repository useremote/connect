// Update check: compares this dashboard's version with the installable releases on GitHub. Owner only (app.ts).
//   GET  /api/update          the installable releases newer than this version, newest first (empty when up to date)
//   POST /api/update/check    the same, asking GitHub again now (at most once every 15 seconds)
// The dashboard runs from its own deployment and cannot replace itself, so there is no install route.
// `blocked` on a check says so.
// Cache successful checks for 30 minutes and failures for 5 minutes. The next request after expiry
// checks GitHub again. A failed check reports no releases and explains why.
//
// A release is listed only when it carries a signed manifest (packages/shared/releases.ts). With a
// trusted key, only releases whose signature, version, channel and file sizes and checksums all agree
// are listed. Untrusted releases are excluded.
import { config } from "./config.ts";
import { send, type Routes } from "./http.ts";
import {
  RELEASE_CHANNEL,
  RELEASE_SIGNING_KEYS,
  checkFailure,
  installableCandidates,
  isReleaseAsset,
  manifestMismatch,
  parseManifest,
  toRelease,
  type Candidate,
  type GitHubAsset,
  type GitHubRelease,
  type Release,
  type ReleaseCheck,
} from "@remote/shared/releases";
import { sha256, trustedKeys, verifyManifest } from "./update-trust.ts";

const FRESH_MS = 30 * 60 * 1000;
const RETRY_MS = 5 * 60 * 1000;
const MANUAL_MS = 15 * 1000;
/** How many of the newest candidates have their manifests read on each check. */
const READ_LIMIT = 5;

export const NO_KEY =
  "No release signing key is configured. Remote cannot verify new releases.";
export const DASHBOARD_INSTALL =
  "The dashboard runs from your own deployment, so it can't replace itself. Update the deployment to the new release tag and restart the dashboard server.";

let cached: { at: number; ttl: number; check: ReleaseCheck } | null = null;
let pending: Promise<ReleaseCheck> | null = null;

function headers(accept: string): Record<string, string> {
  const h: Record<string, string> = { Accept: accept, "User-Agent": "Remote-dashboard", "X-GitHub-Api-Version": "2022-11-28" };
  if (config.updateToken) h.Authorization = `Bearer ${config.updateToken}`;
  return h;
}

async function fetchReleases(): Promise<GitHubRelease[]> {
  const res = await fetch(`https://api.github.com/repos/${config.updateRepo}/releases?per_page=30`, { headers: headers("application/vnd.github+json"), signal: AbortSignal.timeout(10_000) });
  // GitHub answers 404 for a private repository without a token that can read it.
  if (!res.ok) throw new Error(checkFailure(config.updateRepo, res.status, !!config.updateToken, "REMOTE_UPDATE_TOKEN on the dashboard server"));
  return (await res.json()) as GitHubRelease[];
}

/** Downloads a small release asset through GitHub's API, refusing anything larger than `max` bytes. */
async function readAsset(asset: GitHubAsset, max: number): Promise<Buffer> {
  if (!isReleaseAsset(asset.url, config.updateRepo)) throw new Error(`${asset.name} isn't served by ${config.updateRepo}.`);
  if (asset.size > max) throw new Error(`${asset.name} is larger than expected.`);
  const res = await fetch(asset.url, { headers: headers("application/octet-stream"), signal: AbortSignal.timeout(10_000) });
  if (!res.ok || !res.body) throw new Error(`GitHub answered ${res.status} for ${asset.name}.`);
  const chunks: Buffer[] = [];
  let size = 0;
  for await (const chunk of res.body) {
    size += chunk.length;
    if (size > max) throw new Error(`${asset.name} is larger than expected.`);
    chunks.push(Buffer.from(chunk));
  }
  return Buffer.concat(chunks);
}

/** The candidate as a verified release, or why it isn't one. */
export async function verifyCandidate(c: Candidate, keys: ReturnType<typeof trustedKeys>, read = readAsset): Promise<Release | string> {
  if (c.release.html_url !== "https://github.com/" + config.updateRepo + "/releases/tag/" + c.release.tag_name) return "Unexpected release origin.";
  const [manifestBytes, signature] = await Promise.all([read(c.manifest, 64 * 1024), read(c.signature, 1024)]);
  if (!verifyManifest(manifestBytes, signature.toString("utf8"), keys)) return `The signature of ${c.version} doesn't match a trusted key.`;
  const manifest = parseManifest(manifestBytes.toString("utf8"));
  if (typeof manifest === "string") return manifest;
  if (!c.release.assets?.every(asset => isReleaseAsset(asset.url, config.updateRepo))) return "Unexpected asset origin.";
  if (manifest.files.length !== 2 || manifest.files.some(f => f.size > 256 * 1024 * 1024)) return "Unexpected release files or size.";
  const mismatch = manifestMismatch(manifest, c.release);
  if (mismatch) return mismatch;
  const marker = c.release.assets.find(a => a.name === "ENGINE_COMMIT.txt")!;
  const bytes = await read(marker, 128);
  if (sha256(bytes) !== manifest.files.find(f => f.name === marker.name)?.sha256 ||
      bytes.toString("utf8").trim() !== manifest.engineCommit) return "Engine pin mismatch.";
  return { ...toRelease(c, true, manifest), url: "https://github.com/" + config.updateRepo + "/releases/tag/" + c.release.tag_name };
}

/** Builds a check from GitHub's release list. Exported for tests, which pass their own list and reader. */
export async function buildCheck(current: string, list: GitHubRelease[], keyList: readonly string[] = process.env.REMOTE_RELEASE_PUBLIC_KEY ? [process.env.REMOTE_RELEASE_PUBLIC_KEY] : RELEASE_SIGNING_KEYS, read = readAsset): Promise<ReleaseCheck> {
  const candidates = installableCandidates(current, list).slice(0, READ_LIMIT);
  const base = { current, channel: RELEASE_CHANNEL, checkedAt: Date.now() };
  const keys = trustedKeys(keyList);
  if (!keys.length) return { ...base, releases: [], blocked: NO_KEY };
  const releases: Release[] = [];
  for (const c of candidates) {
    const result = await verifyCandidate(c, keys, read).catch((e: unknown) => (e instanceof Error ? e.message : String(e)));
    if (typeof result === "string") console.warn(`Skipped release ${c.version}: ${result}`);
    else releases.push(result);
  }
  return { ...base, releases, blocked: DASHBOARD_INSTALL };
}

async function runCheck(): Promise<ReleaseCheck> {
  try {
    const check = await buildCheck(config.version, await fetchReleases());
    cached = { at: Date.now(), ttl: FRESH_MS, check };
  } catch (e) {
    const error = e instanceof Error && e.name !== "TimeoutError" && !(e instanceof TypeError) ? e.message : "Couldn't reach GitHub to check for updates.";
    console.warn(`Update check failed: ${error}`);
    cached = { at: Date.now(), ttl: RETRY_MS, check: { current: config.version, channel: RELEASE_CHANNEL, checkedAt: Date.now(), releases: [], error } };
  }
  return cached.check;
}

/** The cached check, or a new one when it has expired or `force` asks and the last one is old enough. Concurrent callers share one request. */
export async function checkForUpdates(force = false): Promise<ReleaseCheck> {
  if (cached && Date.now() - cached.at < (force ? MANUAL_MS : cached.ttl)) return cached.check;
  pending ??= runCheck().finally(() => (pending = null));
  return pending;
}

export const updateRoutes: Routes = {
  "GET /api/update": async (_req, res) => send(res, 200, await checkForUpdates()),

  "POST /api/update/check": async (_req, res) => send(res, 200, await checkForUpdates(true)),
};
