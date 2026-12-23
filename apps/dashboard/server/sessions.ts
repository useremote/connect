// Shared sessions: one controller and any number of View only participants watch one host stream (devices.ts).
import type { Standing } from "./access.ts";

/** Whether a participant controls the shared stream or watches it. */
export type Seat = "control" | "view";

/** The stream's last color format (record type 6) and display (type 4), which a joining viewer is told at once. */
export type Media = { color?: Buffer; display?: Buffer };

/** Past this much unsent video a watcher skips ahead: its frames wait for a keyframe once it has caught up. */
export const WATCHER_BEHIND = 4 * 1024 * 1024;
const WATCHER_CAUGHT_UP = 256 * 1024;
/** Keep about a quarter second of video queued, with headroom for low-bitrate frame bursts. */
export const controllerBacklog = (kbps: number) => Math.max(512 * 1024, Math.ceil(kbps * 1000 / 8 / 4));
/** Remote Host passes on one keyframe request a second, so a request sent sooner would be lost. */
const KEYFRAME_EVERY_MS = 1100;

/** `skipping`: the viewer needs a new keyframe before it can decode deltas again. */
export type Watching = { skipping?: true; queuedKeyframe?: number };

/**
 * Whether a video record goes to this viewer now, and whether the stream needs a keyframe for them. The engine sends
 * none by itself, so the request repeats until one arrives. A viewer still draining its backlog asks for nothing.
 */
export function watcherFrame(w: Watching, type: number, backlog: number, behind = WATCHER_BEHIND): { send: boolean; wantsKeyframe: boolean } {
  if (type !== 1 && type !== 2) return { send: !w.skipping, wantsKeyframe: false };
  if (!w.skipping && backlog > behind + (w.queuedKeyframe ?? 0)) w.skipping = true;
  if (!w.skipping) return { send: true, wantsKeyframe: false };
  if (backlog > WATCHER_CAUGHT_UP) return { send: false, wantsKeyframe: false };
  if (type !== 1) return { send: false, wantsKeyframe: true };
  delete w.skipping;
  return { send: true, wantsKeyframe: false };
}

/** Whether the host may be asked for a keyframe again. */
export const mayAskKeyframe = (asked: number | undefined, now: number) => asked === undefined || now - asked >= KEYFRAME_EVERY_MS;

/**
 * Whether a controller who turned off more viewers keeps this person out: anyone of the same standing on the device or
 * lower (access.ts). A manager still joins someone who was only given access, and the device's owner joins everyone. It
 * never lets in anyone otherwise refused.
 */
export function blocks(blocker: Standing, joiner: Standing) {
  return joiner <= blocker;
}

/** Whether a person with the standing `joiner` may take the control seat from a holder who only watches. */
export function mayTakeIdleSeat(holder: Standing, joiner: Standing) {
  return joiner >= holder;
}
