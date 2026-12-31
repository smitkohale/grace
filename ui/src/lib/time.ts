import { t } from "../strings/en";

export const DAY_MS = 86_400_000;

/** "5 minutes ago", "yesterday", "3 days ago" … for an RFC 3339 timestamp. */
export function relativeTime(iso: string | null | undefined, now: number = Date.now()): string {
  if (!iso) return "";
  const then = Date.parse(iso);
  if (Number.isNaN(then)) return "";
  const minutes = Math.floor((now - then) / 60_000);
  if (minutes < 1) return t.time.justNow;
  if (minutes < 60) return t.time.minutes(minutes);
  if (minutes < 120) return t.time.hours(1);
  if (minutes < 1440) return t.time.hours(Math.floor(minutes / 60));
  if (minutes < 2880) return t.time.yesterday;
  if (minutes < 43_200) return t.time.days(Math.floor(minutes / 1440));
  return t.time.months(Math.max(1, Math.floor(minutes / 43_200)));
}

/** A readable local date and time, e.g. "23 Nov 2026, 13:15". */
export function dateTime(iso: string | null | undefined): string {
  if (!iso) return "";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  return date.toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
}

/** How long something took: "under a minute", "20 min", "1 h 5 min". */
export function duration(ms: number): string {
  const minutes = Math.floor(ms / 60_000);
  if (minutes < 1) return t.time.underAMinute;
  return t.time.lasted(Math.floor(minutes / 60), minutes % 60);
}

const two = (n: number) => String(n).padStart(2, "0");

function localDay(date: Date): string {
  return `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())}`;
}

/** The day something happened on this computer's clock: "2026-12-15". A day stays as it is. */
export function dayOf(at: string): string {
  return at.length === 10 ? at : localDay(new Date(at));
}

/** "Today", "Yesterday", or "Tuesday 15 December" for a day from `dayOf`. */
export function dayName(day: string, now: number = Date.now()): string {
  const today = new Date(now);
  if (day === localDay(today)) return t.time.today;
  today.setDate(today.getDate() - 1);
  if (day === localDay(today)) return t.time.yesterdayHeading;
  const [year = 0, month = 1, date = 1] = day.split("-").map(Number);
  return new Date(year, month - 1, date).toLocaleDateString(undefined, {
    weekday: "long",
    day: "numeric",
    month: "long",
  });
}

/** The time of day, e.g. "13:15". */
export function clock(iso: string): string {
  return new Date(iso).toLocaleTimeString(undefined, { timeStyle: "short" });
}
