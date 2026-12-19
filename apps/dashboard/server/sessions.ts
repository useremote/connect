// Shared sessions: one controller and any number of View only participants watch one host stream (devices.ts).
import type { Role } from "./store.ts";

/** Whether a participant controls the shared stream or watches it. */
export type Seat = "control" | "view";

/**
 * What a joining viewer needs to start decoding at once: the last keyframe (record type 1) and the deltas after it,
 * the last color format (type 6) and display (type 4). The engine has no keyframe request on stdin yet (Remote Host
 * passes a `keyframe` line on, which today's engine ignores), so a joiner is sent this instead. Past the cap the
 * deltas are dropped and a joiner waits for the next keyframe.
 */
export const MEDIA_CACHE_MAX = Number(process.env.REMOTE_TEST_MEDIA_CACHE) || 16 * 1024 * 1024;
export type Media = { frames: Buffer[]; bytes: number; overflow: boolean; color?: Buffer; display?: Buffer };
export const newMedia = (): Media => ({ frames: [], bytes: 0, overflow: false });

/** Keeps one host record (type byte first) for later joiners. */
export function cacheMedia(media: Media, record: Buffer) {
  const type = record[0];
  if (type === 1) {
    media.frames = [record];
    media.bytes = record.length;
    media.overflow = false;
  } else if (type === 2 && media.frames.length && !media.overflow) {
    if (media.bytes + record.length > MEDIA_CACHE_MAX) Object.assign(media, { frames: [], bytes: 0, overflow: true });
    else {
      media.frames.push(record);
      media.bytes += record.length;
    }
  } else if (type === 4) media.display = record;
  else if (type === 6) media.color = record;
}

/** Whether a joiner can start decoding from the cache. */
export const mediaReady = (media: Media | undefined) => !!media?.frames.length && !media.overflow;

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
