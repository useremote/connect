// The owner's session history: deleting ended sessions one at a time or all at once. Each deletion is recorded
// in the same transaction (activity.ts), and events are never deleted, so the record of who removed what stays.
import type { IncomingMessage } from "node:http";
import { clearStreams, clientAddress, deleteStream } from "./activity.ts";
import { config } from "./config.ts";
import { cookies, HttpError, jsonBody, send, type Routes } from "./http.ts";
import { identity, load, sessionIsValid } from "./store.ts";

/** The owner, signed in with a full session. Members and anyone else are refused. */
function owner(req: IncomingMessage) {
  const token = cookies(req)[config.sessionCookie];
  const d = load();
  if (!d.owner || !sessionIsValid(token, d) || identity(token, d)?.id !== d.owner.id) throw new HttpError(403, "Only the owner can change history.");
  return d.owner;
}

const ID = /^[A-Za-z0-9-]{1,64}$/;

export const historyRoutes: Routes = {
  "DELETE /api/history/sessions/:id": async (req, res, params) => {
    const me = owner(req);
    if (!ID.test(params.id!)) throw new HttpError(404, "No ended session with that ID.");
    if (!deleteStream(me.id, params.id!, { user: me.name, ip: clientAddress(req) })) throw new HttpError(404, "No ended session with that ID.");
    send(res, 204);
  },
  // Clearing needs the confirmation in the body as well, so a stray request without it removes nothing.
  "DELETE /api/history/sessions": async (req, res) => {
    const me = owner(req);
    const body = await jsonBody<{ confirm: string }>(req);
    if (body.confirm !== "clear") throw new HttpError(400, "Confirm clearing the session history.");
    send(res, 200, { deleted: clearStreams(me.id, { user: me.name, ip: clientAddress(req) }) });
  },
};
