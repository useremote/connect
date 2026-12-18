import type { Access, Role } from "./types";

export const accessModes = ["full", "user", "view"] as const;
export const defaultConnectAccess = "view";

export const accessLabel: Record<Access, string> = {
  full: "Administrative",
  user: "Control",
  view: "View only",
};

/** The Owner and Admins administer: users, devices, sessions and settings. Users only use the devices they were given. */
export const isAdmin = (me: { role?: Role } | null | undefined) => me?.role === "Owner" || me?.role === "Admin";

/** The one Owner. Only the Owner changes roles and hands ownership on. */
export const isOwner = (me: { role?: Role } | null | undefined) => me?.role === "Owner";

/** The labels for what a User can be given: Control (mouse and keyboard) or View only. Elevated keys are a separate switch. */
export const userAccessLabel: Record<"user" | "view", string> = { user: "Control", view: "View only" };

export function isAccess(value: unknown): value is Access {
  return value === "full" || value === "user" || value === "view";
}

export function accessAtMost(access: Access, maximum: Access) {
  return accessModes.indexOf(access) >= accessModes.indexOf(maximum);
}

/**
 * The person's default connection access: what a plain "Connect" asks for. It is read from their personal settings
 * (`connect_access`) when they have chosen one, and is View only until then.
 */
export function defaultConnectionAccess(personal: unknown): Access {
  const chosen = (personal as { connect_access?: unknown } | null | undefined)?.connect_access;
  return isAccess(chosen) ? chosen : defaultConnectAccess;
}

/** The access to ask for on one device: the default, lowered to what this device allows the person. Never more. */
export function connectAccessFor(preferred: Access, allowed: Access): Access {
  return accessAtMost(preferred, allowed) ? preferred : allowed;
}
