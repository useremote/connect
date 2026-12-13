// Serves the built dashboard and the auth API. Run `npm run build` first, then `npm start`.
import { config } from "./config.ts";
import { startServer } from "./app.ts";
import { load } from "./store.ts";

await startServer();
console.log(`Remote on ${config.origin} (listening on ${config.host}:${config.port})`);
if (!load().passkeys.length) console.log("No passkey yet. The first visit creates the owner and their passkey.");
