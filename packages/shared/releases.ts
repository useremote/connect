// Release checks shared by the dashboard (server and page) and the host app's window.
// No imports and no DOM, so the Node server, the browser and the Tauri window can all use it.
//
// A release counts only when it is installable: a published, stable GitHub release whose tag is a
// plain version (v1.2.3), carrying a release manifest (remote-release.json) and its Ed25519 signature
// (remote-release.json.sig), where the manifest names the same product, channel and version and lists
// the files with their SHA-256. Who verifies the signature: the dashboard server (update-trust.ts).
// The host independently verifies the signed manifest and the downloaded bytes before installation.

/** The only release channel. There is no setting to choose another. */
export const RELEASE_CHANNEL = "stable";
export const MANIFEST_NAME = "remote-release.json";
export const SIGNATURE_NAME = "remote-release.json.sig";
/** Signed bytes are this prefix followed by the manifest file's exact bytes, so a signature can't be reused for anything else. */
export const SIGNATURE_CONTEXT = "remote-release-manifest-v1\n";
/**
 * Ed25519 public keys (base64 of the raw 32 bytes) whose signatures this build trusts. Empty until the
 * maintainers create a release signing key: with no key, no release can be verified and nothing installs.
 * The desktop embeds REMOTE_RELEASE_PUBLIC_KEY at build time.
 */
export const RELEASE_SIGNING_KEYS: readonly string[] = [];
/**
 * The version of the link between the host app and the dashboard (/api/host). Raise it when either side
 * changes it incompatibly. Each release manifest records its protocol, and the dashboard sends its own when
 * a host connects, so a host app installs only releases its dashboard can serve.
 */
export const BRIDGE_PROTOCOL = 1;
/** The host app's installer for a version, as `npm run host -- --installer` names it. */
export const hostInstallerName = (version: string) => `Remote_${version}_x64-setup.exe`;

export interface ReleaseFile {
  name: string;
  size: number;
  /** Lowercase hex. */
  sha256: string;
}

export interface Release {
  version: string;
  name: string;
  /** The release body from GitHub, in Markdown. */
  notes: string;
  url: string;
  publishedAt: string;
  /** True when the manifest's signature matched a trusted key. False when it couldn't be checked. */
  verified?: boolean;
  /** The host app's installer from the manifest, when there is one. */
  installer?: ReleaseFile;
}

export interface ReleaseCheck {
  current: string;
  /** Always "stable" today. */
  channel?: string;
  /** When GitHub was last asked, in milliseconds since 1970. Missing when no check has finished. */
  checkedAt?: number;
  /** Installable releases newer than `current`, newest first. Empty when up to date. */
  releases: Release[];
  /** Why the check failed, such as a private repository. The update button then shows this. */
  error?: string;
  /** Why the listed releases can't be installed here, such as no trusted signing key. Install stays off while set. */
  blocked?: string;
}

/** What to tell people when GitHub refuses the check. It answers 404 for a private repository it can't read. */
export function checkFailure(repo: string, status: number, hasToken: boolean, tokenSetting: string) {
  if (status === 404 && !hasToken) return `The GitHub repository ${repo} is private, so Remote can't read its releases. Set ${tokenSetting} to a token that can read it.`;
  if (status === 404) return `GitHub couldn't find ${repo}, or the token in ${tokenSetting} can't read it.`;
  if (status === 401) return `GitHub didn't accept the token in ${tokenSetting}.`;
  if (status === 403 || status === 429) return "GitHub is limiting requests right now. Remote tries again in a few minutes.";
  return `GitHub answered ${status} for ${repo}.`;
}

/** The fields of GitHub's release object that the check reads. */
export interface GitHubRelease {
  tag_name: string;
  name: string | null;
  body: string | null;
  html_url: string;
  published_at: string | null;
  draft: boolean;
  prerelease: boolean;
  assets?: GitHubAsset[];
}

export interface GitHubAsset {
  name: string;
  size: number;
  /** The API address of the asset, which serves its bytes with Accept: application/octet-stream. */
  url: string;
  /** "sha256:<hex>", which GitHub computes for uploads since 2025. Missing on older assets. */
  digest?: string | null;
}

export type Version = [major: number, minor: number, patch: number, pre: string];

/** Finds 1.2.3 (or 1.2.3-beta.1) anywhere in a tag, so v1.2.3 and remote-1.2.3 both work. */
export function parseVersion(tag: string): Version | null {
  const m = /(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?/.exec(tag);
  return m ? [Number(m[1]), Number(m[2]), Number(m[3]), m[4] ?? ""] : null;
}

export function compareVersions(a: Version, b: Version) {
  for (let i = 0; i < 3; i++) if (a[i] !== b[i]) return (a[i] as number) - (b[i] as number);
  // A pre-release sorts before the release it leads up to.
  if (a[3] === b[3]) return 0;
  if (!a[3]) return 1;
  if (!b[3]) return -1;
  return a[3] < b[3] ? -1 : 1;
}

/** Published, stable releases newer than `current`, newest first, installable or not. Kept for older callers. */
export function newerReleases(current: string, list: GitHubRelease[]): Release[] {
  const now = parseVersion(current);
  if (!now) return [];
  return list
    .filter((r) => !r.draft && !r.prerelease)
    .map((r) => ({ r, v: parseVersion(r.tag_name) }))
    .filter((x): x is { r: GitHubRelease; v: Version } => !!x.v && compareVersions(x.v, now) > 0)
    .sort((a, b) => compareVersions(b.v, a.v))
    .map(({ r, v }) => ({
      version: `${v[0]}.${v[1]}.${v[2]}${v[3] ? `-${v[3]}` : ""}`,
      name: r.name?.trim() || r.tag_name,
      notes: r.body ?? "",
      url: r.html_url,
      publishedAt: r.published_at ?? "",
    }));
}

// ---------- installable releases ----------

/** A tag that is exactly a version: 1.2.3 or v1.2.3, with an optional pre-release. Nothing else around it. */
export function parseTag(tag: string): Version | null {
  return /^v?\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(tag) ? parseVersion(tag) : null;
}

export const formatVersion = (v: Version) => `${v[0]}.${v[1]}.${v[2]}${v[3] ? `-${v[3]}` : ""}`;

/** The signed release manifest, written by .github/release-manifest.mjs. */
export interface ReleaseManifest {
  schema: 1;
  product: "remote";
  channel: string;
  version: string;
  /** The source commit the release was built from. */
  commit: string;
  engineCommit: string;
  /** BRIDGE_PROTOCOL of the release. Manifests from before this field speak protocol 1. */
  protocol?: number;
  files: ReleaseFile[];
}

/** The bridge protocol a manifest's release speaks. */
export const manifestProtocol = (m: Pick<ReleaseManifest, "protocol">) => m.protocol ?? 1;

/**
 * Whether a host app may install a release. `dashboard` is the protocol its dashboard sent; while that is
 * unknown, only releases that keep the host app's own protocol qualify.
 */
export function protocolCompatible(m: Pick<ReleaseManifest, "protocol">, dashboard: number | undefined, running = BRIDGE_PROTOCOL) {
  return manifestProtocol(m) === (dashboard ?? running);
}

const hex = (n: number) => new RegExp(`^[0-9a-f]{${n}}$`);
const fileName = /^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$/;

/** Reads a manifest and checks every field. Returns why it's unusable instead of throwing. */
export function parseManifest(text: string): ReleaseManifest | string {
  let raw: unknown;
  try {
    raw = JSON.parse(text);
  } catch {
    return "The release manifest isn't valid JSON.";
  }
  const m = raw as Partial<ReleaseManifest> | null;
  if (!m || typeof m !== "object" || m.schema !== 1) return "The release manifest has an unknown format.";
  if (m.product !== "remote") return "The release manifest is for another product.";
  if (typeof m.channel !== "string" || typeof m.version !== "string" || !parseTag(m.version) || m.version.startsWith("v")) return "The release manifest has no valid channel and version.";
  if (typeof m.commit !== "string" || !hex(40).test(m.commit) || typeof m.engineCommit !== "string" || !hex(40).test(m.engineCommit)) return "The release manifest has no valid commits.";
  if (m.protocol !== undefined && (!Number.isSafeInteger(m.protocol) || m.protocol < 1)) return "The release manifest has no valid protocol.";
  if (!Array.isArray(m.files) || !m.files.length || m.files.length > 32) return "The release manifest lists no files.";
  const names = new Set<string>();
  for (const f of m.files as Partial<ReleaseFile>[]) {
    if (!f || typeof f.name !== "string" || !fileName.test(f.name) || names.has(f.name)) return "The release manifest lists a file with an invalid name.";
    if (typeof f.sha256 !== "string" || !hex(64).test(f.sha256) || !Number.isSafeInteger(f.size) || (f.size as number) <= 0) return `The release manifest has no valid size and checksum for ${f.name}.`;
    names.add(f.name);
  }
  return m as ReleaseManifest;
}

/** Checks a verified manifest against the GitHub release it came with. Returns why they disagree, or "". */
export function manifestMismatch(manifest: ReleaseManifest, release: GitHubRelease): string {
  const tag = parseTag(release.tag_name);
  if (!tag || formatVersion(tag) !== manifest.version) return `The manifest is for ${manifest.version}, but the release is tagged ${release.tag_name}.`;
  if (manifest.channel !== RELEASE_CHANNEL) return `The manifest is for the ${manifest.channel} channel.`;
  if (!manifest.files.some(f => f.name === hostInstallerName(manifest.version)) ||
      !manifest.files.some(f => f.name === "ENGINE_COMMIT.txt")) return "Incomplete engine or installer assets.";
  for (const f of manifest.files) {
    const asset = release.assets?.find((a) => a.name === f.name);
    if (!asset) return `The release is missing ${f.name}.`;
    if (asset.size !== f.size) return `${f.name} on GitHub isn't the size the manifest gives.`;
    // GitHub's own digest, when it has one, must agree too. The installer is checked again after download.
    if (asset.digest?.toLowerCase() !== `sha256:${f.sha256}`) return `${f.name} on GitHub doesn't match the manifest's checksum.`;
  }
  return "";
}

/** A release that has the files an install needs. The manifest itself is still unread. */
export interface Candidate {
  release: GitHubRelease;
  version: string;
  manifest: GitHubAsset;
  signature: GitHubAsset;
}

/** Published, stable releases newer than `current` with a plain version tag and a manifest and signature, newest first. */
export function installableCandidates(current: string, list: GitHubRelease[]): Candidate[] {
  const now = parseVersion(current);
  if (!now) return [];
  const out: { v: Version; c: Candidate }[] = [];
  for (const r of list) {
    if (r.draft || r.prerelease) continue;
    const v = parseTag(r.tag_name);
    // Stable means no pre-release part, whatever GitHub's flag says.
    if (!v || v[3] || compareVersions(v, now) <= 0) continue;
    const manifest = r.assets?.find((a) => a.name === MANIFEST_NAME);
    const signature = r.assets?.find((a) => a.name === SIGNATURE_NAME);
    if (!manifest || !signature) continue;
    out.push({ v, c: { release: r, version: formatVersion(v), manifest, signature } });
  }
  return out.sort((a, b) => compareVersions(b.v, a.v)).map((x) => x.c);
}

export function toRelease(c: Candidate, verified: boolean, manifest?: ReleaseManifest): Release {
  const installer = manifest?.files.find((f) => f.name === hostInstallerName(c.version));
  return {
    version: c.version,
    name: c.release.name?.trim() || c.release.tag_name,
    notes: c.release.body ?? "",
    url: c.release.html_url,
    publishedAt: c.release.published_at ?? "",
    verified,
    ...(installer && { installer }),
  };
}

/** Only the checked repository's asset API. A manifest or signature is never fetched from anywhere else. */
export function isReleaseAsset(url: string, repo: string) {
  try {
    const u = new URL(url);
    return u.protocol === "https:" && u.host === "api.github.com" && !u.username && !u.password && !u.hash && !u.search && /^\d+$/.test(u.pathname.slice(`/repos/${repo}/releases/assets/`.length)) && u.pathname.toLowerCase().startsWith(`/repos/${repo.toLowerCase()}/releases/assets/`);
  } catch {
    return false;
  }
}

// ---------- release notes ----------
// GitHub release bodies are Markdown. Only the parts release notes use are kept: headings,
// paragraphs, bullet lists and inline code. Everything is plain text, never HTML.

export type Inline = { text: string; code?: boolean };
export type NoteBlock = { kind: "heading"; text: Inline[] } | { kind: "paragraph"; text: Inline[] } | { kind: "list"; items: Inline[][] };

function inline(source: string): Inline[] {
  const plain = (s: string) =>
    s
      .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
      .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
      .replace(/(\*\*|__)(.+?)\1/g, "$2")
      .replace(/(^|\W)[*_](\S(?:.*?\S)?)[*_](?=\W|$)/g, "$1$2")
      .replace(/<[^>]+>/g, "");
  return source
    .split(/(`[^`]+`)/)
    .filter(Boolean)
    .map((part) => (part.length > 2 && part.startsWith("`") && part.endsWith("`") ? { text: part.slice(1, -1), code: true } : { text: plain(part) }))
    .filter((p) => p.text);
}

export function parseNotes(markdown: string): NoteBlock[] {
  const blocks: NoteBlock[] = [];
  let paragraph: string[] = [];
  let list: string[] | null = null;
  const flush = () => {
    if (paragraph.length) blocks.push({ kind: "paragraph", text: inline(paragraph.join(" ")) });
    if (list?.length) blocks.push({ kind: "list", items: list.map(inline) });
    paragraph = [];
    list = null;
  };
  for (const raw of markdown.replace(/\r\n?/g, "\n").split("\n")) {
    const line = raw.trim();
    const heading = /^#{1,6}\s+(.*)$/.exec(line);
    const item = /^[-*+]\s+(.*)$/.exec(line) ?? /^\d+[.)]\s+(.*)$/.exec(line);
    if (!line || /^(-{3,}|\*{3,}|_{3,})$/.test(line) || line.startsWith("<!--")) flush();
    else if (heading) {
      flush();
      blocks.push({ kind: "heading", text: inline(heading[1]!) });
    } else if (item) {
      if (paragraph.length) flush();
      (list ??= []).push(item[1]!);
    } else if (list && /^\s{2,}/.test(raw)) list[list.length - 1] += ` ${line}`;
    else {
      if (list) flush();
      paragraph.push(line);
    }
  }
  flush();
  return blocks.filter((b) => (b.kind === "list" ? b.items.length : b.text.length));
}
