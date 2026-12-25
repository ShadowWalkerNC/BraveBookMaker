/**
 * Pure helpers for select-a-word narration in the quiet reader.
 * Words keep a global page index so a tap can speak from that word
 * to the end of the page with the device voice.
 */
import type { StoryBlock } from "./richtext";

export interface WordToken {
  word: string;
  index: number;
}

/** Split one run of text into word tokens starting at startIndex. */
export function tokenizeText(text: string, startIndex = 0): WordToken[] {
  const words = text.split(/\s+/).filter((w) => w.length > 0);
  return words.map((word, i) => ({ word, index: startIndex + i }));
}

/** Split one run while preserving whitespace gaps for faithful rendering. */
export type RunPart =
  | { kind: "word"; word: string; index: number }
  | { kind: "space"; text: string };

export function splitRunPreservingSpaces(text: string, startIndex = 0): RunPart[] {
  const parts: RunPart[] = [];
  const chunks = text.split(/(\s+)/);
  let next = startIndex;
  for (const chunk of chunks) {
    if (chunk === "") continue;
    if (/^\s+$/.test(chunk)) {
      parts.push({ kind: "space", text: chunk });
    } else {
      parts.push({ kind: "word", word: chunk, index: next });
      next += 1;
    }
  }
  return parts;
}

/** Flat reading-order word list for a page. */
export function collectPageWords(blocks: StoryBlock[]): string[] {
  const words: string[] = [];
  for (const block of blocks) {
    for (const run of block.runs) {
      for (const token of tokenizeText(run.text, 0)) {
        words.push(token.word);
      }
    }
  }
  return words;
}

/** Spoken text from a word index to the end of the page. */
export function spokenTextFrom(words: string[], fromIndex: number): string {
  if (!Array.isArray(words) || words.length === 0) return "";
  const start = Math.min(Math.max(0, Math.floor(fromIndex)), words.length);
  return words.slice(start).join(" ");
}

export function countWords(text: string): number {
  return text.split(/\s+/).filter(Boolean).length;
}

export function countSentences(text: string): number {
  const matches = text.match(/[^.!?]+[.!?]+/g);
  if (!matches) return text.trim() ? 1 : 0;
  return matches.length;
}
