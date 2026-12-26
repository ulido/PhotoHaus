import { describe, expect, it } from "vitest";
import { formatBytes, formatDuration, formatTakenAt } from "../api";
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

  it("formats capture dates and times without timezone drift", () => {
    expect(formatTakenAt("2020-09-12T14:35:22", "de")).toBe("12.09.2020, 14:35");
    expect(formatTakenAt("2020-09-12T14:35:22", "en")).toBe("2020-09-12, 14:35");
    expect(formatTakenAt("2020-09-01", "de")).toBe("01.09.2020");
    expect(formatTakenAt(null, "de")).toBe("");
  });
});
