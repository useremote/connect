// Serves the built dashboard and the auth API. Run `npm run build` first, then `npm start`.
import { config } from "./config.ts";
import { startServer } from "./app.ts";
import { DataError, prepareDataDir } from "./data-dir.ts";
import { load } from "./store.ts";
import { startDiscovery } from "./discovery.ts";
import { buildLabel } from "@remote/shared/releases";

// One server per data folder, and never one older than its data (data-dir.ts).
try {
  prepareDataDir(config.authFile);
} catch (e) {
  if (!(e instanceof DataError)) throw e;
  console.error(e.message);
  process.exit(1);
}
await startServer();
// Off unless asked for: it advertises the dashboard on the local network (discovery.ts).
if (process.env.REMOTE_DISCOVERY === "1") startDiscovery(config.origin);
console.log(`${buildLabel(config.version, config.buildChannel)} on ${config.origin} (listening on ${config.host}:${config.port})`);
if (!load().passkeys.length) console.log("No passkey yet. The first visit creates the owner and their passkey.");
