import { describe, expect, it } from "vitest";
import { toPublication } from "./publication";
import type { BookWithPages } from "./types";

describe("toPublication", () => {
  it("converts a BookWithPages into a sorted format-v1 Publication with formatting", () => {
    const source: BookWithPages = {
      book: {
        id: "book-1",
        title: "Lantern Hill",
        author: "Jordan",
        age_band: "4-7",
        page_count: 2,
        written_pages: 2,
        trim: "square-8x8",
        cover_color: "#2a5c4f",
        cover_image: "cover-1.png",
        cover_alt: "Lantern on a green hill",
        dedication: "For Hannah",
        credits: "Story by Jordan",
        is_sample: false,
        created_at: "100",
        updated_at: "200",
      },
      pages: [
        {
          id: "p-2",
          position: 2,
          text: "Page two.",
          text_align: "center",
          font_size: "lg",
          layout: "side-by-side",
          image_file: "img2.png",
          image_alt: "Hill at night",
          caption: "Night falls over the hill",
          image_fit: "cover",
          audio_file: "p2-audio.wav",
        },
        {
          id: "p-1",
          position: 1,
          text: "Page one.",
          text_align: "left",
          font_size: "md",
          layout: "art-top",
          image_file: null,
          image_alt: "",
          caption: "",
          image_fit: "contain",
          audio_file: null,
        },
      ],
    };

    const pub = toPublication(source);
    expect(pub.format).toBe("pagemaster-publication");
    expect(pub.version).toBe(1);
    expect(pub.id).toBe("book-1");
    expect(pub.cover_color).toBe("#2a5c4f");
    expect(pub.cover_image).toBe("cover-1.png");
    expect(pub.cover_alt).toBe("Lantern on a green hill");
    expect(pub.dedication).toBe("For Hannah");
    expect(pub.credits).toBe("Story by Jordan");
    expect(pub.pages).toEqual([
      {
        id: "p-1",
        text: "Page one.",
        text_align: "left",
        font_size: "md",
        layout: "art-top",
        image_file: null,
        image_alt: "",
        caption: "",
        image_fit: "contain",
        audio_file: null,
      },
      {
        id: "p-2",
        text: "Page two.",
        text_align: "center",
        font_size: "lg",
        layout: "side-by-side",
        image_file: "img2.png",
        image_alt: "Hill at night",
        caption: "Night falls over the hill",
        image_fit: "cover",
        audio_file: "p2-audio.wav",
      },
    ]);
  });
});
