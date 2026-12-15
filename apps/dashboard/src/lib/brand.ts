// The install channel, fixed at build time by REMOTE_CHANNEL (`REMOTE_CHANNEL=dev npm run build`), so a dev or
// experimental dashboard beside the stable one says which it is: "Remote (dev)". The stable build is plain "Remote".
declare const __REMOTE_CHANNEL__: string;
const channel = typeof __REMOTE_CHANNEL__ === "string" && /^(dev|experimental)$/.test(__REMOTE_CHANNEL__) ? __REMOTE_CHANNEL__ : "";

/** " (dev)", " (experimental)" or nothing. */
export const CHANNEL_TAG = channel ? ` (${channel})` : "";
/** "Remote", "Remote (dev)" or "Remote (experimental)". */
export const BRAND = "Remote" + CHANNEL_TAG;
