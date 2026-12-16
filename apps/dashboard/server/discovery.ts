// LAN discovery, off unless REMOTE_DISCOVERY=1. The Remote app on a computer without a dashboard address broadcasts a
// probe on UDP DISCOVERY_PORT, and this answers with the dashboard's origin, so the owner can pick it instead of typing
// it. It advertises the dashboard to everyone on the local network, which is why it is opt-in.
//
// - Only an https origin is advertised. An http origin works only on this computer, so it is answered only to a probe
//   from a loopback address.
// - A reply is never larger than its probe, so a spoofed probe cannot use the dashboard to amplify traffic, and each
//   sender gets at most a few replies a minute.
// - The reply carries only the public origin. Pairing still needs the owner, signed in, to enter or confirm the code
//   (docs/security.md).
import { createSocket, type Socket } from "node:dgram";

export const DISCOVERY_PORT = 47652;
/** The probe: this prefix, padded to at least PROBE_SIZE bytes. */
export const PROBE_PREFIX = "remote-discover/1";
export const PROBE_SIZE = 256;
const REPLIES_PER_MINUTE = 6;

/** The reply to a probe from `address`, or null when none is due. Pure, for tests. */
export function discoveryReply(probe: Buffer, address: string, origin: string): Buffer | null {
  if (probe.length < PROBE_SIZE || !probe.subarray(0, PROBE_PREFIX.length).equals(Buffer.from(PROBE_PREFIX))) return null;
  let url: URL;
  try { url = new URL(origin); } catch { return null; }
  const loopback = address === "127.0.0.1" || address === "::1" || address === "::ffff:127.0.0.1";
  if (url.protocol !== "https:" && !(url.protocol === "http:" && loopback && ["localhost", "127.0.0.1"].includes(url.hostname))) return null;
  const reply = Buffer.from(JSON.stringify({ service: "remote-dashboard", v: 1, origin: url.origin }));
  return reply.length <= probe.length ? reply : null;
}

/** Answers probes until the returned socket is closed. */
export function startDiscovery(origin: string, port = DISCOVERY_PORT): Socket {
  const socket = createSocket({ type: "udp4", reuseAddr: true });
  const recent = new Map<string, number[]>();
  socket.on("message", (probe, peer) => {
    if (!peer.port) return;
    const reply = discoveryReply(probe, peer.address, origin);
    if (!reply) return;
    const now = Date.now();
    const hits = (recent.get(peer.address) ?? []).filter(t => t > now - 60_000);
    if (hits.length >= REPLIES_PER_MINUTE) return;
    hits.push(now);
    recent.set(peer.address, hits);
    if (recent.size > 4096) recent.clear();
    try {
      socket.send(reply, peer.port, peer.address, () => { /* Best effort, including async send errors. */ });
    } catch {
      // The socket may already be closing. Drop this reply.
    }
  });
  socket.on("error", error => console.error("LAN discovery stopped: " + error.message));
  socket.bind(port, () => console.log(`LAN discovery is on: answering Remote apps on UDP port ${port} with ${origin}.`));
  return socket;
}
