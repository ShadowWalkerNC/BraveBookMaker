import { PAGE_COUNT_MAX, type Page } from "./types";
import { containsMarkup } from "./validation";

export const MAX_PAGE_TEXT_BYTES = 32 * 1024;
export type ManuscriptSplitMode = "blank-lines" | "divider";

/**
 * Split author-supplied manuscript text into ordered pages verbatim.
 * Zero rewriting, summarizing, or AI generation.
 */
export interface ManuscriptSplitPreview {
  pages: string[];
  omittedEmptyChunks: number;
}

/** Normalize line endings and strip an encoding BOM, not author whitespace.
 * Only the selected boundary lines are removed; omitted chunks are disclosed.
 */
export function previewManuscriptSplit(
  raw: string,
  mode: ManuscriptSplitMode,
): ManuscriptSplitPreview {
  const normalized = raw.replace(/^\uFEFF/, "").replace(/\r\n?/g, "\n");
  const pages: string[] = [];
  let omittedEmptyChunks = 0;
  let current: string[] = [];
  const flush = () => {
    const chunk = current.join("\n");
    if (chunk.trim().length === 0) omittedEmptyChunks += 1;
    else pages.push(chunk);
    current = [];
  };
  for (const line of normalized.split("\n")) {
    const boundary = line.replace(/^[ \t]+|[ \t]+$/g, "");
    const separator = mode === "divider"
      ? boundary === "---" || boundary === "===" || boundary === "***"
      : boundary.length === 0;
    if (separator) flush();
    else current.push(line);
  }
  if (current.length > 0) flush();
  return { pages, omittedEmptyChunks };
}

/** Compatibility accessor; the actual intake uses the full preview disclosure. */
export function splitManuscriptVerbatim(
  raw: string,
  mode: ManuscriptSplitMode = "blank-lines",
): string[] {
  return previewManuscriptSplit(raw, mode).pages;
}

/** Validate verbatim page chunks against app safety and page-count rules. */
export function validateManuscriptPages(pages: string[]): string | null {
  if (pages.length === 0) {
    return "Paste or load at least one page of story text.";
  }
  if (pages.length > PAGE_COUNT_MAX) {
    return `Too many pages (${pages.length}). Pagemaster supports up to ${PAGE_COUNT_MAX} pages per book.`;
  }
  const encoder = new TextEncoder();
  for (let i = 0; i < pages.length; i += 1) {
    if (pages[i].trim().length === 0) {
      return `Page ${i + 1} is empty. Remove empty pages before applying.`;
    }
    if (encoder.encode(pages[i]).length > MAX_PAGE_TEXT_BYTES) {
      return `Page ${i + 1} exceeds the 32 KiB text limit for one page.`;
    }
    if (containsMarkup(pages[i])) {
      return `Page ${i + 1} contains HTML tags or executable links. Use plain text (or # / ** / * formatting).`;
    }
  }
  return null;
}

/** Count existing non-empty pages that applying `incomingCount` pages would replace. */
export function countOverwritePages(existing: Page[], incomingCount: number): number {
  const limit = Math.min(existing.length, incomingCount);
  let count = 0;
  for (let i = 0; i < limit; i += 1) {
    if (existing[i].text.trim().length > 0) count += 1;
  }
  return count;
}
