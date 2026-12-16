// Release checks shared by the dashboard (server and page) and the host app's window.
// No imports and no DOM, so the Node server, the browser and the Tauri window can all use it.
//
// A release counts only when it is installable: a published GitHub release whose tag is exactly its version
// (v1.2.3, v1.2.3-beta.4 or v1.2.3-experimental.4), carrying a release manifest (remote-release.json) and its
// Ed25519 signature (remote-release.json.sig), where the manifest names the same product, channel and version and
// lists the files with their SHA-256. The dashboard also requires remote-release.json.mldsa65.sig when its
// ML-DSA-65 public key is configured (update-trust.ts).
//
// Two key sets sign releases (keySetFor): the stable set signs stable releases only, from main, and the pre-release set
// signs beta and experimental ones, from dev and experimental. A manifest is accepted only when the key set of its own
// channel signed it, so a pre-release key can never produce a stable release. A copy with no pre-release keys never
// accepts beta or experimental releases. See docs/security.md#release-signing.
// The host independently verifies the signed manifest and the downloaded bytes before installation.
//
// Release channels. One app and one dashboard follow whichever channel their owner picks:
//   stable        main          v1.2.3                     accepts stable
//   beta          dev           v1.2.3-beta.N (prerelease)  accepts beta and stable
//   experimental  experimental  v1.2.3-experimental.N       accepts all three
// The newest version among the accepted channels wins. A build made from any other branch is "development" and is
// never offered updates. apps/desktop/src/channel.rs keeps the same rules for the host app.

export const CHANNELS = ["stable", "beta", "experimental"] as const;
export type Channel = (typeof CHANNELS)[number];
/** What a build was made as. Development builds (local, or another branch) take no published updates. */
export type BuildChannel = Channel | "development";

export const isChannel = (value: unknown): value is Channel => typeof value === "string" && (CHANNELS as readonly string[]).includes(value);

/** Names and one-line descriptions for the channel picker, the same in the dashboard and the host app. */
export const CHANNEL_INFO: Record<BuildChannel, { label: string; description: string }> = {
  stable: { label: "Stable", description: "Tested releases from main. Recommended." },
  beta: { label: "Beta", description: "Upcoming features from dev, and stable releases when they are newer." },
  experimental: { label: "Experimental", description: "Early, unfinished work. May break. Also takes beta and stable releases." },
  development: { label: "Development", description: "Built locally or from another branch. Takes no published updates." },
};

/** "Remote 1.4.0 · Beta". */
export const buildLabel = (version: string, channel: BuildChannel) => `Remote ${version} · ${CHANNEL_INFO[channel].label}`;

/** The channel a branch releases to. Anything but main, dev and experimental is a development build. */
export function channelForBranch(branch: string): BuildChannel {
  return branch === "main" ? "stable" : branch === "dev" ? "beta" : branch === "experimental" ? "experimental" : "development";
}

/** The channel a release version belongs to: no pre-release part is stable, "beta.N" beta, "experimental.N" experimental. */
export function channelOfVersion(version: string): Channel | null {
  const v = parseTag(version);
  if (!v) return null;
  if (!v[3]) return "stable";
  const m = /^(beta|experimental)\.(0|[1-9]\d{0,8})$/.exec(v[3]);
  return m ? (m[1] as Channel) : null;
}

/** The release channels a selected channel takes: each channel also takes every more stable one. */
export function acceptedChannels(selected: Channel): Channel[] {
  return CHANNELS.slice(0, CHANNELS.indexOf(selected) + 1);
}

export const acceptsChannel = (selected: Channel, release: Channel) => acceptedChannels(selected).includes(release);

/**
 * The version a build of `base` (tauri.conf.json's plain 1.2.3) carries on a channel: beta and experimental builds
 * add their pre-release number (1.2.3-beta.7), stable and development builds keep the plain version. Throws when the
 * channel and the pre-release number don't go together, so no build is stamped with a version of another channel.
 */
export function stampVersion(base: string, channel: BuildChannel, prerelease?: string | number): string {
  if (!isCanonicalVersion(base) || base.includes("-")) throw new Error(`${base} isn't a plain release version.`);
  const n = prerelease === undefined || prerelease === "" ? undefined : String(prerelease);
  if (channel === "beta" || channel === "experimental") {
    if (!n || !/^(0|[1-9]\d{0,8})$/.test(n)) throw new Error(`A ${channel} build needs a pre-release number.`);
    return `${base}-${channel}.${n}`;
  }
  if (channel !== "stable" && channel !== "development") throw new Error(`Unknown channel ${String(channel)}.`);
  if (n) throw new Error(`A ${channel} build has no pre-release number.`);
  return base;
}

/** The channel a build follows by default: its own, or stable for a development build. */
export const defaultChannel = (build: BuildChannel): Channel => (build === "development" ? "stable" : build);
export const MANIFEST_NAME = "remote-release.json";
export const ML_SIGNATURE_NAME = "remote-release.json.mldsa65.sig";
export const SIGNATURE_NAME = "remote-release.json.sig";
/** Signed bytes are this prefix followed by the manifest file's exact bytes, so a signature can't be reused for anything else. */
export const SIGNATURE_CONTEXT = "remote-release-manifest-v1\n";
/**
 * Ed25519 public keys (base64 of the raw 32 bytes) whose signatures this build trusts. Empty until the
 * maintainers create a release signing key: with no key, no release can be verified and nothing installs.
 * The desktop embeds REMOTE_RELEASE_PUBLIC_KEY at build time.
 */
export const RELEASE_SIGNING_KEYS: readonly string[] = [];
/** The pre-release set's Ed25519 keys, for beta and experimental releases. The desktop embeds REMOTE_PRERELEASE_PUBLIC_KEY. */
export const PRERELEASE_SIGNING_KEYS: readonly string[] = [];

/** Which key set signs a channel's releases. */
export type KeySet = "stable" | "prerelease";
export const KEY_SETS: readonly KeySet[] = ["stable", "prerelease"];
export const keySetFor = (channel: Channel): KeySet => (channel === "stable" ? "stable" : "prerelease");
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
  /** The release channel, from the signed manifest. */
  channel?: Channel;
}

export interface ReleaseCheck {
  current: string;
  /** The channel whose releases were checked: the owner's choice. */
  channel?: Channel;
  /** What the running build was made as. */
  buildChannel?: BuildChannel;
  /** When GitHub was last asked, in milliseconds since 1970. Missing when no check has finished. */
  checkedAt?: number;
  /** Installable releases newer than `current`, newest first. Empty when up to date. */
  releases: Release[];
  /** Why the check failed, such as a private repository. The update button then shows this. */
  error?: string;
  /** Why the listed releases can't be installed here, such as no trusted signing key. Install stays off while set. */
  blocked?: string;
  /**
   * The host app only: after switching to a more stable channel, its newest release when that is older than this
   * build. Never installed by itself, only by an explicit "Install <version> from <channel>", and only offered when
   * that release can read this computer's data (its manifest's dataSchema).
   */
  downgrade?: Release;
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

/** Semantic version order: beta.10 is newer than beta.9, and a pre-release sorts before the release it leads up to. */
export function compareVersions(a: Version, b: Version) {
  for (let i = 0; i < 3; i++) if (a[i] !== b[i]) return (a[i] as number) - (b[i] as number);
  if (a[3] === b[3]) return 0;
  if (!a[3]) return 1;
  if (!b[3]) return -1;
  const x = a[3].split("."), y = b[3].split(".");
  for (let i = 0; i < Math.min(x.length, y.length); i++) {
    const p = x[i]!, q = y[i]!;
    if (p === q) continue;
    const pn = /^\d+$/.test(p), qn = /^\d+$/.test(q);
    // Numeric identifiers compare as numbers and sort before alphanumeric ones.
    if (pn && qn) return p.length !== q.length ? p.length - q.length : p < q ? -1 : 1;
    if (pn !== qn) return pn ? -1 : 1;
    return p < q ? -1 : 1;
  }
  return x.length - y.length;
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

// The canonical version grammar, the same as canonical_version in apps/desktop/src/channel.rs: major.minor.patch, each
// 0 or a number of up to 9 digits without a leading zero, then optionally "-" and dot-separated identifiers. A numeric
// identifier follows the same rule; any other is letters, digits and "-". 01.2.3, 1.2.3-beta.01 and 1.2.3- are refused.
const NUMBER = "(?:0|[1-9]\\d{0,8})";
const IDENTIFIER = `(?:${NUMBER}|\\d*[A-Za-z-][0-9A-Za-z-]*)`;
const CANONICAL = new RegExp(`^${NUMBER}\\.${NUMBER}\\.${NUMBER}(?:-${IDENTIFIER}(?:\\.${IDENTIFIER})*)?$`);

/** Whether `version` (without a leading v) is written in the canonical grammar. */
export const isCanonicalVersion = (version: string) => CANONICAL.test(version);

/** A tag that is exactly a canonical version: 1.2.3 or v1.2.3, with an optional pre-release. Nothing else around it. */
export function parseTag(tag: string): Version | null {
  const version = tag.startsWith("v") ? tag.slice(1) : tag;
  return isCanonicalVersion(version) ? parseVersion(version) : null;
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
  /** The newest host data schema the release reads (apps/desktop/src/datadir.rs). Manifests from before the field read 1. */
  dataSchema?: number;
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
  if (m.dataSchema !== undefined && (!Number.isSafeInteger(m.dataSchema) || m.dataSchema < 1)) return "The release manifest has no valid data schema.";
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
  const mismatch = channelMismatch(manifest.channel, manifest.version, release.prerelease);
  if (mismatch) return mismatch;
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

/**
 * Why a signed channel and version disagree, or "". The suffix is part of the signed version, so a signed beta can't be
 * relabelled stable (or the other way round), and GitHub's pre-release flag must say the same.
 */
export function channelMismatch(channel: unknown, version: string, prerelease?: boolean): string {
  if (!isChannel(channel)) return `The manifest is for the ${String(channel)} channel, which no copy of Remote takes.`;
  if (channelOfVersion(version) !== channel) return `The manifest says ${channel}, but ${version} isn't a ${channel} version.`;
  if (prerelease !== undefined && prerelease !== (channel !== "stable")) return `${version} is marked as ${prerelease ? "a pre-release" : "a full release"} on GitHub, which doesn't match the ${channel} channel.`;
  return "";
}

/** A release that has the files an install needs. The manifest itself is still unread. */
export interface Candidate {
  release: GitHubRelease;
  version: string;
  manifest: GitHubAsset;
  signature: GitHubAsset;
  mlSignature?: GitHubAsset;
}

/**
 * Published releases newer than `current` from the channels `selected` takes, with a tag that is exactly their version
 * and a manifest and signature, newest first. A release's channel comes from its version, and GitHub's pre-release
 * flag must agree with it (stable is never a pre-release, beta and experimental always are).
 */
export function installableCandidates(current: string, list: GitHubRelease[], selected: Channel = "stable"): Candidate[] {
  const now = parseVersion(current);
  if (!now) return [];
  const out: { v: Version; c: Candidate }[] = [];
  for (const r of list) {
    if (r.draft) continue;
    const v = parseTag(r.tag_name);
    const channel = channelOfVersion(r.tag_name);
    if (!v || !channel || !acceptsChannel(selected, channel) || r.prerelease !== (channel !== "stable") || compareVersions(v, now) <= 0) continue;
    const named = (name: string) => r.assets?.filter((a) => a.name === name) ?? [];
    const manifests = named(MANIFEST_NAME);
    const signatures = named(SIGNATURE_NAME);
    const mlSignatures = named(ML_SIGNATURE_NAME);
    if (manifests.length !== 1 || signatures.length !== 1 || mlSignatures.length > 1) continue;
    out.push({ v, c: { release: r, version: formatVersion(v), manifest: manifests[0], signature: signatures[0], mlSignature: mlSignatures[0] } });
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
    ...(manifest && isChannel(manifest.channel) && { channel: manifest.channel }),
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
