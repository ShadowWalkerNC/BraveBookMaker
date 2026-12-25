import { describe, expect, it } from "vitest";
import {
  clampTypeScale,
  DEFAULT_SETTINGS,
  isDeskTheme,
  parseSettings,
  READER_SETTINGS_KEY,
} from "./readerSettings";

describe("readerSettings", () => {
  it("exposes the stable storage key", () => {
    expect(READER_SETTINGS_KEY).toBe("pagemaster.readerSettings.v1");
  });

  it("clamps type scale to 0.9..1.4 in 0.1 steps", () => {
    expect(clampTypeScale(1)).toBe(1);
    expect(clampTypeScale(0.5)).toBe(0.9);
    expect(clampTypeScale(2)).toBe(1.4);
    expect(clampTypeScale(1.05)).toBe(1.1);
    expect(clampTypeScale(Number.NaN)).toBe(DEFAULT_SETTINGS.typeScale);
  });

  it("validates desk themes", () => {
    expect(isDeskTheme("paper")).toBe(true);
    expect(isDeskTheme("cream")).toBe(true);
    expect(isDeskTheme("dark")).toBe(true);
    expect(isDeskTheme("midnight")).toBe(false);
  });

  it("parses stored settings and falls back on malformed data", () => {
    expect(parseSettings(JSON.stringify({ typeScale: 1.2, deskTheme: "dark" }))).toEqual({
      typeScale: 1.2,
      deskTheme: "dark",
    });
    expect(parseSettings(null)).toEqual(DEFAULT_SETTINGS);
    expect(parseSettings("not json")).toEqual(DEFAULT_SETTINGS);
    expect(parseSettings(JSON.stringify({ typeScale: 9, deskTheme: "nope" }))).toEqual({
      typeScale: 1.4,
      deskTheme: "paper",
    });
  });
});
