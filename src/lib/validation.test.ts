import { describe, expect, it } from "vitest";
import { containsMarkup, validateBookInput, isValidBookInput } from "./validation";
import type { NewBookInput } from "./types";

const valid: NewBookInput = {
  title: "Moon Boat",
  author: "Nate",
  age_band: "4-7",
  page_count: 12,
};

describe("containsMarkup", () => {
  it("allows ordinary prose and math comparisons", () => {
    expect(containsMarkup("2 < 3")).toBe(false);
    expect(containsMarkup("x < y and y > z")).toBe(false);
    expect(containsMarkup("Bramble the Brave Bunny")).toBe(false);
  });

  it("rejects HTML-like tags and javascript URLs", () => {
    expect(containsMarkup("<script>alert(1)</script>")).toBe(true);
    expect(containsMarkup("<b>bold</b>")).toBe(true);
    expect(containsMarkup("<!-- comment -->")).toBe(true);
    expect(containsMarkup("javascript \t: void(0)")).toBe(true);
  });
});

describe("validateBookInput", () => {
  it("accepts a complete valid input", () => {
    expect(validateBookInput(valid)).toEqual({});
    expect(isValidBookInput(valid)).toBe(true);
  });

  it("rejects blank, overlong, and markup title and author", () => {
    expect(validateBookInput({ ...valid, title: "   " })).toHaveProperty("title");
    expect(validateBookInput({ ...valid, title: "A".repeat(121) })).toHaveProperty("title");
    expect(validateBookInput({ ...valid, title: "<b>Nope</b>" })).toHaveProperty("title");
    expect(validateBookInput({ ...valid, author: "" })).toHaveProperty("author");
    expect(validateBookInput({ ...valid, author: "B".repeat(121) })).toHaveProperty("author");
    expect(validateBookInput({ ...valid, author: "<img src=x>" })).toHaveProperty("author");
  });

  it("rejects unknown age bands", () => {
    expect(validateBookInput({ ...valid, age_band: "13-99" })).toHaveProperty("age_band");
    for (const band of ["0-3", "4-7", "8-12"]) {
      expect(validateBookInput({ ...valid, age_band: band })).not.toHaveProperty("age_band");
    }
  });

  it("enforces page count 4-64", () => {
    expect(validateBookInput({ ...valid, page_count: 3 })).toHaveProperty("page_count");
    expect(validateBookInput({ ...valid, page_count: 65 })).toHaveProperty("page_count");
    expect(validateBookInput({ ...valid, page_count: 4 })).not.toHaveProperty("page_count");
    expect(validateBookInput({ ...valid, page_count: 64 })).not.toHaveProperty("page_count");
  });
});
