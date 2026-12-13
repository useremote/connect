// For a lost passkey or password only. Run it on the server itself:
//   npm run reset-passkeys -- --yes
// It removes the account and every sign-in method and session. The first person to complete setup becomes the owner.
import { config } from "./config.ts";
import { changeCredentials, load } from "./store.ts";

if (!process.argv.includes("--yes")) {
  const { owner, passkeys } = load();
  console.log(`This removes the owner (${owner?.name ?? "none"}), ${passkeys.length} passkey(s) and security key(s), the password, authenticator app, single sign-on settings and every session in ${config.authFile}.`);
  console.log("The first person to complete setup becomes the owner. Restrict access until setup is complete. To go ahead: npm run reset-passkeys -- --yes");
  process.exit(1);
}
changeCredentials(load().revision, (d) => {
  d.owner = null;
  d.passkeys = [];
  d.password = null;
  d.totp = null;
  d.sso = null;
  d.sessions = {};
  d.devices = [];
  d.grants = [];
  d.server = {};
  delete d.hostKey;
});
console.log(`Done. Open ${config.origin} to create the new account.`);
