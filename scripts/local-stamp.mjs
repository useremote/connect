// What a local build is made as when nothing says so: on the dev branch a Dev build numbered by its commits, so the apps
// say "(Dev)" and two builds can be told apart. Any other branch gives a development build. The release workflow always
// sets REMOTE_CHANNEL_STAMP and REMOTE_PRERELEASE.
import { execFileSync } from "node:child_process";

export function localStamp(cwd) {
  const git = (...args) => execFileSync("git", args, { cwd, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
  try {
    if (git("symbolic-ref", "--short", "HEAD") === "dev") return { channel: "dev", prerelease: git("rev-list", "--count", "HEAD") };
  } catch {}
  return { channel: "development", prerelease: undefined };
}
