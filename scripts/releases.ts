// How Remote Connect's releases are named and signed, for the build and release scripts. The app has the same rules in
// crates/update, and protocol/protocol.json what both apps share.
//
//   stable        main   1.2.3
//   dev           dev    1.2.3-dev.N, a pre-release on GitHub
// A build from any other branch is "development" and is never offered updates.

export type Channel = "stable" | "dev";
export type BuildChannel = Channel | "development";

/** `product` in the signed manifest. */
export const PRODUCT = "remote";
/** The one file of a release. It has the same name in every release, so a link to the newest one always works. */
export const INSTALLER = "Remote-Connect-Setup-x64.exe";
/** Signed bytes are this prefix followed by the manifest's exact bytes, so a signature can't be reused for anything else. */
export const SIGNATURE_CONTEXT = "remote-release-manifest-v1\n";

/** The channel a branch releases to. */
export function channelForBranch(branch: string): BuildChannel {
  return branch === "main" ? "stable" : branch === "dev" ? "dev" : "development";
}

const NUMBER = "(?:0|[1-9]\\d{0,8})";
const PLAIN = new RegExp(`^${NUMBER}\\.${NUMBER}\\.${NUMBER}$`);
const DEV = new RegExp(`^${NUMBER}\\.${NUMBER}\\.${NUMBER}-dev\\.${NUMBER}$`);

/** The channel a release version belongs to, or null for any other version. */
export const channelOfVersion = (version: string): Channel | null => (PLAIN.test(version) ? "stable" : DEV.test(version) ? "dev" : null);

/**
 * The version a build of `base` (tauri.conf.json's plain 1.2.3) carries on a channel: Dev builds add their pre-release
 * number (1.2.3-dev.7), stable and development builds keep the plain version. Throws when the channel and the
 * pre-release number don't go together, so no build is stamped with a version of another channel.
 */
export function stampVersion(base: string, channel: BuildChannel, prerelease?: string | number): string {
  if (!PLAIN.test(base)) throw new Error(`${base} isn't a plain release version.`);
  const n = prerelease === undefined || prerelease === "" ? undefined : String(prerelease);
  if (channel === "dev") {
    if (!n || !DEV.test(`${base}-dev.${n}`)) throw new Error("A dev build needs a pre-release number.");
    return `${base}-dev.${n}`;
  }
  if (channel !== "stable" && channel !== "development") throw new Error(`Unknown channel ${String(channel)}.`);
  if (n) throw new Error(`A ${channel} build has no pre-release number.`);
  return base;
}
