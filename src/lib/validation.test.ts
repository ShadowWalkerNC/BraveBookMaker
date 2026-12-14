import { describe, expect, it } from "vitest";
import { validateBookInput, isValidBookInput } from "./validation";
import type { NewBookInput } from "./types";

const valid: NewBookInput = {
  title: "Moon Boat",
  author: "Nate",
  age_band: "4-7",
  page_count: 12,
};

describe("validateBookInput", () => {
  it("accepts a complete valid input", () => {
    expect(validateBookInput(valid)).toEqual({});
    expect(isValidBookInput(valid)).toBe(true);
  });

  it("rejects blank title and author", () => {
    expect(validateBookInput({ ...valid, title: "   " })).toHaveProperty("title");
    expect(validateBookInput({ ...valid, author: "" })).toHaveProperty("author");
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
