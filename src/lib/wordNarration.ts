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

export interface SpokenWordSpan {
  wordIndex: number;
  startChar: number;
  endChar: number;
}

export interface SpokenWindow {
  text: string;
  spans: SpokenWordSpan[];
}

const CLOSING_PUNCT_RE = /^[.,!?;:)\]]+$/;

/**
 * Build natural spoken text from `fromIndex` while tracking exact character spans
 * back to global page word indices so SpeechSynthesis `onboundary` events can
 * highlight the right word without duplicating spacing bugs around punctuation.
 */
export function buildSpokenWindow(words: string[], fromIndex: number): SpokenWindow {
  if (!Array.isArray(words) || words.length === 0) {
    return { text: "", spans: [] };
  }
  const start = Math.min(Math.max(0, Math.floor(fromIndex)), words.length);
  const spans: SpokenWordSpan[] = [];
  let text = "";

  for (let i = start; i < words.length; i += 1) {
    const token = words[i];
    if (token.length === 0) continue;
    const attach = text.length > 0 && CLOSING_PUNCT_RE.test(token);
    if (text.length > 0 && !attach) {
      text += " ";
    }
    const startChar = text.length;
    text += token;
    spans.push({ wordIndex: i, startChar, endChar: text.length });
  }

  return { text, spans };
}

/** Resolve a SpeechSynthesis `charIndex` back to the global page word index. */
export function resolveWordIndexAtCharOffset(
  window: SpokenWindow,
  charIndex: number,
): number | null {
  if (!window || window.spans.length === 0 || !Number.isFinite(charIndex) || charIndex < 0) {
    return null;
  }
  const off = Math.floor(charIndex);
  if (off >= window.text.length) return null;

  for (const span of window.spans) {
    if (off >= span.startChar && off < span.endChar) {
      return span.wordIndex;
    }
  }
  // If charIndex falls on an inter-word space, pick the next upcoming word if within text.
  for (const span of window.spans) {
    if (span.startChar >= off) {
      return span.wordIndex;
    }
  }
  return null;
}
