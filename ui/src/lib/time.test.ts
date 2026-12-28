import { describe, expect, it } from "vitest";
import { dayName, dayOf, duration, relativeTime } from "./time";

const now = Date.parse("2026-11-27T12:00:00.000Z");
const ago = (minutes: number) => new Date(now - minutes * 60_000).toISOString();

describe("relativeTime", () => {
  it("uses plain words", () => {
    expect(relativeTime(ago(0.2), now)).toBe("just now");
    expect(relativeTime(ago(1), now)).toBe("1 minute ago");
    expect(relativeTime(ago(5), now)).toBe("5 minutes ago");
    expect(relativeTime(ago(90), now)).toBe("1 hour ago");
    expect(relativeTime(ago(180), now)).toBe("3 hours ago");
    expect(relativeTime(ago(30 * 60), now)).toBe("yesterday");
    expect(relativeTime(ago(4 * 24 * 60), now)).toBe("4 days ago");
    expect(relativeTime(ago(75 * 24 * 60), now)).toBe("2 months ago");
  });

  it("is empty for missing or broken timestamps", () => {
    expect(relativeTime(null, now)).toBe("");
    expect(relativeTime("not a date", now)).toBe("");
  });
});

describe("duration", () => {
  it("uses plain words", () => {
    expect(duration(20_000)).toBe("under a minute");
    expect(duration(20 * 60_000)).toBe("20 min");
    expect(duration(60 * 60_000)).toBe("1 h");
    expect(duration(65 * 60_000)).toBe("1 h 5 min");
  });
});

describe("days", () => {
  // Built from local parts, so these hold in every time zone.
  const local = (day: number, hour: number) => new Date(2026, 11, day, hour, 30);

  it("groups times by the day on this computer's clock", () => {
    expect(dayOf(local(15, 0).toISOString())).toBe("2026-12-15");
    expect(dayOf(local(15, 23).toISOString())).toBe("2026-12-15");
    expect(dayOf("2026-12-15")).toBe("2026-12-15");
  });

  it("names recent days", () => {
    const today = local(17, 9).getTime();
    expect(dayName("2026-12-17", today)).toBe("Today");
    expect(dayName("2026-12-16", today)).toBe("Yesterday");
    expect(dayName("2026-12-15", today)).toMatch(/15/);
  });
});
