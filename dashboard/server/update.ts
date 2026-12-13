// Update check: compares this dashboard's version with the releases on GitHub.
//   GET  /api/update          the releases newer than this version, newest first (empty when up to date)
//   POST /api/update/install  installs the newest release (not available yet, and says so)
// The page asks every 30 minutes; GitHub is asked at most that often, and failures are retried
// after 5 minutes. A failed check reports no releases and says why, such as a private repository.
import { config } from "./config.ts";
import { HttpError, send, type Routes } from "./http.ts";
import { checkFailure, newerReleases, type GitHubRelease, type ReleaseCheck } from "../../shared/releases.ts";

const FRESH_MS = 30 * 60 * 1000;
const RETRY_MS = 5 * 60 * 1000;

let cached: { at: number; ttl: number; check: ReleaseCheck } | null = null;

async function fetchReleases(): Promise<GitHubRelease[]> {
  const headers: Record<string, string> = {
    Accept: "application/vnd.github+json",
    "User-Agent": "Remote-dashboard",
    "X-GitHub-Api-Version": "2022-11-28",
  };
  if (config.updateToken) headers.Authorization = `Bearer ${config.updateToken}`;
  const res = await fetch(`https://api.github.com/repos/${config.updateRepo}/releases?per_page=30`, { headers, signal: AbortSignal.timeout(10_000) });
  // GitHub answers 404 for a private repository without a token that can read it.
  if (!res.ok) throw new Error(checkFailure(config.updateRepo, res.status, !!config.updateToken, "REMOTE_UPDATE_TOKEN on the dashboard server"));
  return (await res.json()) as GitHubRelease[];
}

export async function checkForUpdates(): Promise<ReleaseCheck> {
  if (cached && Date.now() - cached.at < cached.ttl) return cached.check;
  try {
    const check = { current: config.version, releases: newerReleases(config.version, await fetchReleases()) };
    cached = { at: Date.now(), ttl: FRESH_MS, check };
  } catch (e) {
    const error = e instanceof Error && e.name !== "TimeoutError" && !(e instanceof TypeError) ? e.message : "Couldn't reach GitHub to check for updates.";
    console.warn(`Update check failed: ${error}`);
    cached = { at: Date.now(), ttl: RETRY_MS, check: { current: config.version, releases: [], error } };
  }
  return cached.check;
}

export const updateRoutes: Routes = {
  "GET /api/update": async (_req, res) => send(res, 200, await checkForUpdates()),

  "POST /api/update/install": async () => {
    throw new HttpError(501, "Installing updates from the dashboard isn't set up yet. Download the release from GitHub instead.");
  },
};
