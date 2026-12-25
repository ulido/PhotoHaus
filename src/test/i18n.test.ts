import { describe, expect, it } from "vitest";
import { formatBytes, formatDuration } from "../api";
import { de } from "../i18n/de";
import { en } from "../i18n/en";

describe("i18n parity", () => {
  it("has identical translation keys in German and English", () => {
    expect(Object.keys(en).sort()).toEqual(Object.keys(de).sort());
  });

  it("formats German and English counts cleanly", () => {
    expect(de.itemsCount(1)).toBe("1 Eintrag");
    expect(de.itemsCount(5)).toBe("5 Einträge");
    expect(en.itemsCount(1)).toBe("1 item");
    expect(en.itemsCount(5)).toBe("5 items");
  });
});

describe("formatting utilities", () => {
  it("formats byte sizes readably", () => {
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1024 * 1024 * 2.5)).toBe("2.5 MB");
  });

  it("formats video durations in mm:ss", () => {
    expect(formatDuration(84_000)).toBe("1:24");
    expect(formatDuration(null)).toBe("");
  });
});
