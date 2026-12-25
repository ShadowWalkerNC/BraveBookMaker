import { describe, expect, it } from "vitest";
import { parseStoryBlocks } from "./richtext";
import {
  buildSpokenWindow,
  collectPageWords,
  countSentences,
  countWords,
  resolveWordIndexAtCharOffset,
  splitRunPreservingSpaces,
  spokenTextFrom,
  tokenizeText,
} from "./wordNarration";

describe("wordNarration", () => {
  it("splits run text into word tokens with a global index", () => {
    expect(tokenizeText("The velvet owl", 0)).toEqual([
      { word: "The", index: 0 },
      { word: "velvet", index: 1 },
      { word: "owl", index: 2 },
    ]);
    expect(tokenizeText("flew home.", 3)).toEqual([
      { word: "flew", index: 3 },
      { word: "home.", index: 4 },
    ]);
  });

  it("preserves spaces for rendering without losing the index", () => {
    const parts = splitRunPreservingSpaces("Hi  there", 5);
    expect(parts).toEqual([
      { kind: "word", word: "Hi", index: 5 },
      { kind: "space", text: "  " },
      { kind: "word", word: "there", index: 6 },
    ]);
  });

  it("collects page words in reading order and speaks from an index", () => {
    const blocks = parseStoryBlocks("# Night Sky\nThe **velvet** owl *flew*.");
    const words = collectPageWords(blocks);
    expect(words).toEqual(["Night", "Sky", "The", "velvet", "owl", "flew", "."]);
    expect(spokenTextFrom(words, 2)).toBe("The velvet owl flew .");
    expect(spokenTextFrom(words, 0)).toBe("Night Sky The velvet owl flew .");
    expect(spokenTextFrom(words, 99)).toBe("");
    expect(spokenTextFrom([], 0)).toBe("");
  });

  it("counts words and sentences for reading help", () => {
    expect(countWords("Two friends by the river.")).toBe(5);
    expect(countSentences("One. Two! Three?")).toBe(3);
    expect(countSentences("No ending mark")).toBe(1);
    expect(countSentences("   ")).toBe(0);
  });

  it("builds spoken window attaching closing punctuation and maps charIndex to global word index", () => {
    const blocks = parseStoryBlocks("The tiny lantern *glowed* by the mossy bridge.");
    const words = collectPageWords(blocks);
    // Notice split punctuation token "." after *glowed* or at sentence end.
    const win = buildSpokenWindow(words, 0);
    expect(win.text).toBe("The tiny lantern glowed by the mossy bridge.");
    expect(resolveWordIndexAtCharOffset(win, 0)).toBe(0); // "The"
    expect(resolveWordIndexAtCharOffset(win, 9)).toBe(2); // "lantern"
    expect(resolveWordIndexAtCharOffset(win, win.text.indexOf("glowed"))).toBe(3);

    const mid = buildSpokenWindow(words, 3);
    expect(mid.text).toBe("glowed by the mossy bridge.");
    expect(resolveWordIndexAtCharOffset(mid, 0)).toBe(3); // global index 3
    expect(resolveWordIndexAtCharOffset(mid, mid.text.indexOf("mossy"))).toBe(6);
    expect(resolveWordIndexAtCharOffset(mid, 999)).toBeNull();
  });
});
