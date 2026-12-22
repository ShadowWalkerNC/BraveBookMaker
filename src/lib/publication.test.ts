import { describe, expect, it } from "vitest";
import { toPublication } from "./publication";
import type { BookWithPages } from "./types";

describe("toPublication", () => {
  it("converts a BookWithPages into a sorted format-v1 Publication", () => {
    const source: BookWithPages = {
      book: {
        id: "book-1",
        title: "Lantern Hill",
        author: "Jordan",
        age_band: "4-7",
        page_count: 2,
        trim: "square-8x8",
        is_sample: false,
        created_at: "100",
        updated_at: "200",
      },
      pages: [
        { id: "p-2", position: 2, text: "Page two." },
        { id: "p-1", position: 1, text: "Page one." },
      ],
    };

    const pub = toPublication(source);
    expect(pub.format).toBe("pagemaster-publication");
    expect(pub.version).toBe(1);
    expect(pub.id).toBe("book-1");
    expect(pub.title).toBe("Lantern Hill");
    expect(pub.author).toBe("Jordan");
    expect(pub.age_band).toBe("4-7");
    expect(pub.trim).toBe("square-8x8");
    expect(pub.assets).toEqual([]);
    expect(pub.pages).toEqual([
      { id: "p-1", text: "Page one." },
      { id: "p-2", text: "Page two." },
    ]);
  });
});
