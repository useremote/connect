// Shared sessions: one controller and any number of View only participants watch one host stream (devices.ts).
import type { Role } from "./store.ts";

/** Whether a participant controls the shared stream or watches it. */
export type Seat = "control" | "view";

/** The stream's last color format (record type 6) and display (type 4), which a joining viewer is told at once. */
export type Media = { color?: Buffer; display?: Buffer };

/** Past this much unsent video a watcher skips ahead: its frames wait for a keyframe once it has caught up. */
export const WATCHER_BEHIND = 4 * 1024 * 1024;
const WATCHER_CAUGHT_UP = 256 * 1024;
/** Remote Host passes on one keyframe request a second, so a request sent sooner would be lost. */
const KEYFRAME_EVERY_MS = 1100;

/** `skipping`: the watcher has nothing to decode against (just joined, or fell behind) and gets no deltas until a keyframe. */
export type Watching = { skipping?: true };

/**
 * Whether a video record goes to this watcher now, and whether the stream needs a keyframe for them. The engine sends
 * none by itself, so the request repeats until one arrives. A watcher still draining its backlog asks for nothing.
 */
export function watcherFrame(w: Watching, type: number, backlog: number): { send: boolean; wantsKeyframe: boolean } {
  if (type !== 1 && type !== 2) return { send: !w.skipping, wantsKeyframe: false };
  if (!w.skipping && backlog > WATCHER_BEHIND) w.skipping = true;
  if (!w.skipping) return { send: true, wantsKeyframe: false };
  if (backlog > WATCHER_CAUGHT_UP) return { send: false, wantsKeyframe: false };
  if (type !== 1) return { send: false, wantsKeyframe: true };
  delete w.skipping;
  return { send: true, wantsKeyframe: false };
}

/** Whether the host may be asked for a keyframe again. */
export const mayAskKeyframe = (asked: number | undefined, now: number) => asked === undefined || now - asked >= KEYFRAME_EVERY_MS;

const ROLE_RANK: Record<Role, number> = { User: 0, Admin: 1, Owner: 2 };

/**
 * Whether a controller who turned off more viewers keeps this person out. A User blocks Users, an Admin blocks Users
 * and Admins, the Owner blocks everyone. A higher rank may still join. It never lets in anyone otherwise refused.
 */
export function blocks(blocker: Role, joiner: Role) {
  return ROLE_RANK[joiner] <= ROLE_RANK[blocker];
}

/** Whether a person whose role is `joiner` may take the control seat from a holder who only watches. */
export function mayTakeIdleSeat(holder: Role, joiner: Role) {
  return ROLE_RANK[joiner] >= ROLE_RANK[holder];
}
