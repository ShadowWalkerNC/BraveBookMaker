import { describe, expect, it } from "vitest";
import { flipLeafFor, spreadFor } from "./pageSpread";

describe("pageSpread", () => {
  it("keeps the cover as its own spread, never beside page 1", () => {
    expect(spreadFor(0)).toEqual({
      right: { kind: "cover" },
      left: { kind: "blank" },
    });
    // Turning from the cover lands on page 1 with a blank inside-cover left.
    expect(spreadFor(1)).toEqual({
      right: { kind: "page", page: 1 },
      left: { kind: "blank" },
    });
  });

  it("shows consecutive pages from page 2 on", () => {
    expect(spreadFor(2)).toEqual({
      right: { kind: "page", page: 2 },
      left: { kind: "page", page: 1 },
    });
    expect(spreadFor(4)).toEqual({
      right: { kind: "page", page: 4 },
      left: { kind: "page", page: 3 },
    });
  });

  it("turning next carries the current right page left", () => {
    // Leaving the cover: front shows the cover, back is blank inside-cover.
    expect(flipLeafFor(0, "next")).toEqual({
      front: { kind: "cover" },
      back: { kind: "blank" },
    });
    // Mid-book: the leaf is the same sheet on both faces.
    expect(flipLeafFor(2, "next")).toEqual({
      front: { kind: "page", page: 2 },
      back: { kind: "page", page: 2 },
    });
  });

  it("turning back carries the current left page right", () => {
    // Returning to the cover: blank back lands showing the cover front.
    expect(flipLeafFor(1, "prev")).toEqual({
      front: { kind: "cover" },
      back: { kind: "blank" },
    });
    expect(flipLeafFor(3, "prev")).toEqual({
      front: { kind: "page", page: 2 },
      back: { kind: "page", page: 2 },
    });
  });
});
