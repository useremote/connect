// One place for every time the dashboard shows, so the personal "Clock" setting (12 or 24 hour) applies everywhere:
// History, Sessions, tooltips and the countdown hovers. Dates keep the browser's language and time zone.
import { getState, useStore } from "./store";

export type Clock = "12h" | "24h";

const formats = new Map<string, Intl.DateTimeFormat>();
function format(clock: Clock, shape: "date-time" | "time" | "time-seconds" | "date") {
  const key = clock + shape;
  let f = formats.get(key);
  if (!f) {
    const hour12 = clock === "12h";
    f = new Intl.DateTimeFormat(undefined, shape === "date" ? { dateStyle: "medium" }
      : shape === "time" ? { hour: "numeric", minute: "2-digit", hour12, hourCycle: hour12 ? "h12" : "h23" }
      : shape === "time-seconds" ? { hour: "numeric", minute: "2-digit", second: "2-digit", hour12, hourCycle: hour12 ? "h12" : "h23" }
      : { dateStyle: "medium", timeStyle: "short", hour12, hourCycle: hour12 ? "h12" : "h23" });
    formats.set(key, f);
  }
  return f;
}

/** The clock this person chose, for code outside a component. */
export const currentClock = (): Clock => (getState().personal?.clock === "24h" ? "24h" : "12h");

const toDate = (value: string | number | Date) => (value instanceof Date ? value : new Date(value));
const valid = (d: Date) => Number.isFinite(d.getTime());

/** "Dec 17, 2026, 2:05 PM" or "Dec 17, 2026, 14:05". Empty for a value that isn't a time. */
export function formatDateTime(value: string | number | Date | null | undefined, clock: Clock = currentClock()) {
  if (value === null || value === undefined || value === "") return "";
  const d = toDate(value);
  return valid(d) ? format(clock, "date-time").format(d) : "";
}
export function formatTime(value: string | number | Date | null | undefined, clock: Clock = currentClock(), seconds = false) {
  if (value === null || value === undefined || value === "") return "";
  const d = toDate(value);
  return valid(d) ? format(clock, seconds ? "time-seconds" : "time").format(d) : "";
}
export function formatDate(value: string | number | Date | null | undefined) {
  if (value === null || value === undefined || value === "") return "";
  const d = toDate(value);
  return valid(d) ? format("12h", "date").format(d) : "";
}

/** Formatters that follow the person's choice and re-render the component when they change it. */
export function useClock() {
  const clock = useStore(s => (s.personal?.clock === "24h" ? "24h" : "12h")) as Clock;
  return {
    clock,
    dateTime: (value: string | number | Date | null | undefined) => formatDateTime(value, clock),
    time: (value: string | number | Date | null | undefined, seconds = false) => formatTime(value, clock, seconds),
    expiry: (value: string, now: number) => {
      const end = toDate(value);
      if (!valid(end)) return "";
      const today = toDate(now);
      const tomorrow = new Date(today.getFullYear(), today.getMonth(), today.getDate() + 1);
      const day = end.toDateString();
      if (day === today.toDateString()) return `today at ${formatTime(end, clock)}`;
      if (day === tomorrow.toDateString()) return `tomorrow at ${formatTime(end, clock)}`;
      return `on ${formatDate(end)} at ${formatTime(end, clock)}`;
    },
  };
}
