import type { SignInMethods } from "./types";

/**
 * Whether this page can use passkeys and security keys at all. A browser refuses them without a secure connection, on a
 * numeric address, and on a certificate it was told to trust by hand. The last can't be asked about: a .local name is
 * how Remote Server is reached on a home network with its own certificate, so there they are offered only once one
 * exists, which proves they work.
 */
export function passkeysUsable(methods?: SignInMethods) {
  if (!window.isSecureContext || !window.PublicKeyCredential) return false;
  const host = location.hostname;
  if (/^\d+(\.\d+){3}$/.test(host) || host.startsWith("[")) return false;
  return !host.endsWith(".local") || !!(methods?.passkey || methods?.key);
}
