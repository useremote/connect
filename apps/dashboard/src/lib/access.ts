import type { Access } from "./types";

export const accessModes = ["full", "user", "view"] as const;
export const defaultConnectAccess = "view";

export const accessLabel: Record<Access, string> = {
  full: "Full Access",
  user: "User Access",
  view: "View Only",
};

export function isAccess(value: unknown): value is Access {
  return value === "full" || value === "user" || value === "view";
}

export function accessAtMost(access: Access, maximum: Access) {
  return accessModes.indexOf(access) >= accessModes.indexOf(maximum);
}
