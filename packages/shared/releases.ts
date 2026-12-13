// Release checks shared by the dashboard (server and page) and the host app's window.
// No imports and no DOM, so the Node server, the browser and the Tauri window can all use it.

export interface Release {
  version: string;
  name: string;
  /** The release body from GitHub, in Markdown. */
  notes: string;
  url: string;
  publishedAt: string;
}

export interface ReleaseCheck {
  current: string;
  /** Releases newer than `current`, newest first. Empty when up to date. */
  releases: Release[];
  /** Why the check failed, such as a private repository. The update button then shows this. */
  error?: string;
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
}

type Version = [major: number, minor: number, patch: number, pre: string];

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

/** Published, stable releases newer than `current`, newest first. */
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
