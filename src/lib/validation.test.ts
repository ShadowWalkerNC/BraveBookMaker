import { describe, expect, it } from "vitest";
import {
  containsMarkup,
  isValidBookInput,
  isValidCoverColor,
  validateBookInput,
  validateUpdateBookInput,
} from "./validation";
import type { NewBookInput, UpdateBookInput } from "./types";

const valid: NewBookInput = {
  title: "Moon Boat",
  author: "Nate",
  age_band: "4-7",
  page_count: 12,
  trim: "square-8x8",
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

  it("accepts only supported trim sizes", () => {
    for (const trim of ["square-8x8", "portrait-8.5x11", "trade-6x9"]) {
      expect(validateBookInput({ ...valid, trim })).not.toHaveProperty("trim");
    }
    expect(validateBookInput({ ...valid, trim: "poster-24x36" })).toHaveProperty("trim");
  });
});

describe("isValidCoverColor", () => {
  it("accepts exact 6-digit hex colors and rejects malformed values", () => {
    expect(isValidCoverColor("#8c3f1d")).toBe(true);
    expect(isValidCoverColor("#2A5C4F")).toBe(true);
    expect(isValidCoverColor("8c3f1d")).toBe(false);
    expect(isValidCoverColor("#fff")).toBe(false);
    expect(isValidCoverColor("#1234567")).toBe(false);
    expect(isValidCoverColor("#12345g")).toBe(false);
  });
});

describe("validateUpdateBookInput", () => {
  const validUpdate: UpdateBookInput = {
    id: "book-1",
    title: "Moon Boat",
    author: "Nate",
    age_band: "4-7",
    trim: "square-8x8",
    cover_color: "#8c3f1d",
    cover_alt: "A wooden boat under a silver moon",
  };

  it("accepts valid book settings and cover metadata", () => {
    expect(validateUpdateBookInput(validUpdate)).toEqual({});
  });

  it("rejects empty or markup title/author and invalid age band", () => {
    expect(validateUpdateBookInput({ ...validUpdate, title: "  " })).toHaveProperty("title");
    expect(validateUpdateBookInput({ ...validUpdate, title: "<h1>Bad</h1>" })).toHaveProperty("title");
    expect(validateUpdateBookInput({ ...validUpdate, author: "" })).toHaveProperty("author");
    expect(validateUpdateBookInput({ ...validUpdate, author: "javascript:alert(1)" })).toHaveProperty(
      "author",
    );
    expect(validateUpdateBookInput({ ...validUpdate, age_band: "13+" })).toHaveProperty("age_band");
    expect(validateUpdateBookInput({ ...validUpdate, trim: "unknown-trim" })).toHaveProperty("trim");
    expect(validateUpdateBookInput({ ...validUpdate, trim: "trade-6x9" })).not.toHaveProperty("trim");
  });

  it("rejects invalid cover_color and overlong or markup cover_alt", () => {
    expect(validateUpdateBookInput({ ...validUpdate, cover_color: "#123" })).toHaveProperty(
      "cover_color",
    );
    expect(validateUpdateBookInput({ ...validUpdate, cover_color: "red" })).toHaveProperty(
      "cover_color",
    );
    expect(
      validateUpdateBookInput({ ...validUpdate, cover_alt: "C".repeat(241) }),
    ).toHaveProperty("cover_alt");
    expect(
      validateUpdateBookInput({ ...validUpdate, cover_alt: "<script>xss</script>" }),
    ).toHaveProperty("cover_alt");
    expect(
      validateUpdateBookInput({ ...validUpdate, cover_alt: "2 < 3 lanterns on a hill" }),
    ).toEqual({});
  });
});
