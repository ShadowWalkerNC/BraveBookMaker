// Shared contract between the Svelte frontend and the Rust backend.
// Field names are snake_case to match the serde JSON from Tauri commands.

export interface Book {
  id: string;
  title: string;
  author: string;
  age_band: string;
  page_count: number;
  trim: string;
  created_at: string;
  updated_at: string;
}

export interface Page {
  page_number: number;
  text: string;
}

export interface BookWithPages {
  book: Book;
  pages: Page[];
}

export interface NewBookInput {
  title: string;
  author: string;
  age_band: string;
  page_count: number;
}

export const AGE_BANDS = ["0-3", "4-7", "8-12"] as const;
export type AgeBand = (typeof AGE_BANDS)[number];

/** PR1 ships one fixed trim. Later slices may add more. */
export const FIXED_TRIM_ID = "square-8x8";
export const FIXED_TRIM_LABEL = "Square 8\u00d78 in (fixed)";

export const PAGE_COUNT_MIN = 4;
export const PAGE_COUNT_MAX = 64;
export const PAGE_COUNT_DEFAULT = 12;
