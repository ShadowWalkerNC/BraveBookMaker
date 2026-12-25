import { describe, expect, it } from "vitest";
import { clamp01, inkKey, normalizePoint, parse, serialize } from "./ink";

describe("ink storage keys", () => {
  it("builds per page keys with cover support", () => {
    expect(inkKey("book-1", "page-2")).toBe("pagemaster.ink.v1.book-1.page-2");
    expect(inkKey("book-1", "cover")).toBe("pagemaster.ink.v1.book-1.cover");
  });
});

describe("ink serialize/parse", () => {
  it("round-trips strokes", () => {
    const strokes = [
      { points: [{ x: 0.1, y: 0.2 }, { x: 0.5, y: 0.9 }] },
      { points: [{ x: 0, y: 1 }] },
    ];
    expect(parse(serialize(strokes))).toEqual(strokes);
  });

  it("rejects malformed data with an empty list", () => {
    expect(parse(null)).toEqual([]);
    expect(parse(undefined)).toEqual([]);
    expect(parse("")).toEqual([]);
    expect(parse("not json")).toEqual([]);
    expect(parse(JSON.stringify({ points: [] }))).toEqual([]);
    expect(parse(JSON.stringify([{ points: [{ x: "bad", y: 0 }] }]))).toEqual([]);
    expect(parse(JSON.stringify([{ points: [{ x: 0 }] }]))).toEqual([]);
    expect(parse(JSON.stringify([{ noPoints: true }]))).toEqual([]);
    expect(parse(JSON.stringify("just a string"))).toEqual([]);
  });

  it("clamps points into the 0..1 sheet range", () => {
    expect(clamp01(-2)).toBe(0);
    expect(clamp01(2)).toBe(1);
    expect(clamp01(Number.NaN)).toBe(0);
    const strokes = [{ points: [{ x: -0.5, y: 1.5 }] }];
    expect(parse(serialize(strokes))).toEqual([{ points: [{ x: 0, y: 1 }] }]);
    expect(normalizePoint(500, -10, 0, 0, 100, 100)).toEqual({ x: 1, y: 0 });
  });
});
