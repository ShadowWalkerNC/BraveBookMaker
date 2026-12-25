import { describe, expect, it } from "vitest";
import {
  countOverwritePages,
  splitManuscriptVerbatim,
  previewManuscriptSplit,
  validateManuscriptPages,
} from "./manuscript";
import type { Page } from "./types";

function makePage(pos: number, text: string): Page {
  return {
    id: `p-${pos}`,
    position: pos,
    text,
    text_align: "left",
    font_size: "md",
    layout: "art-top",
    image_file: null,
    image_alt: "",
    caption: "",
    image_fit: "contain",
    audio_file: null,
  };
}

describe("manuscript verbatim splitter", () => {
  it("preserves exact author words, punctuation, and internal line breaks", () => {
    const raw =
      "\"Look at the morning star!\"\r\n whispered Hannah.\r\n\r\n" +
      "Every prayer rose\nlike a tiny lantern.\n\n" +
      "2 < 3 lanterns glowed softly.";
    const pages = splitManuscriptVerbatim(raw, "blank-lines");
    expect(pages).toEqual([
      "\"Look at the morning star!\"\n whispered Hannah.",
      "Every prayer rose\nlike a tiny lantern.",
      "2 < 3 lanterns glowed softly.",
    ]);
    expect(validateManuscriptPages(pages)).toBeNull();
  });

  it("splits multi-paragraph pages cleanly on divider lines", () => {
    const raw = "First para.\n\nSecond para.\n---\nPage two line one.\n===\nPage three.";
    expect(splitManuscriptVerbatim(raw, "divider")).toEqual([
      "First para.\n\nSecond para.",
      "Page two line one.",
      "Page three.",
    ]);
  });

  it("preserves intentional manuscript edge whitespace", () => {
    const raw = "  indented A  \r\nnext line  \r\n\r\n   \r\n\r\nB";
    expect(splitManuscriptVerbatim(raw, "blank-lines")).toEqual(["  indented A  \nnext line  ", "B"]);
  });

  it("preserves a literal divider in blank-line mode and inner blank lines in divider mode", () => {
    const raw = "\uFEFF  A < 3  \r---\rinner  **token**\r\rB!  ";
    expect(splitManuscriptVerbatim(raw, "blank-lines")).toEqual(["  A < 3  \n---\ninner  **token**", "B!  "]);
    expect(splitManuscriptVerbatim(raw, "divider")).toEqual(["  A < 3  ", "inner  **token**\n\nB!  "]);
  });

  it("reports omitted empty chunks without changing neighboring authored text", () => {
    const raw = "  A!  \r\n---\r\n   \r\n---\r\nB?";
    expect(previewManuscriptSplit(raw, "divider")).toEqual({ pages: ["  A!  ", "B?"], omittedEmptyChunks: 1 });
  });

  it("rejects a whitespace-only retained page before apply", () => {
    expect(validateManuscriptPages(["safe", "  \t\n"])).toContain("Page 2");
  });

  it("rejects empty text, >64 pages, and markup while counting overwrites", () => {
    expect(validateManuscriptPages([])).toContain("at least one page");
    expect(validateManuscriptPages(Array(65).fill("Page"))).toContain("64 pages");
    expect(validateManuscriptPages(["Safe text", "<script>bad()</script>"])).toContain("Page 2");
    expect(
      countOverwritePages([makePage(1, "Keep me"), makePage(2, "   "), makePage(3, "Also me")], 2),
    ).toBe(1);
    expect(validateManuscriptPages(["é".repeat(16_385)])).toContain("32 KiB");
  });
});
