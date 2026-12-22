// Shared contract between the Svelte frontend and the Rust backend.
// Field names are snake_case to match the serde JSON from Tauri commands.

export interface Book {
  id: string;
  title: string;
  author: string;
  age_band: string;
  page_count: number;
  trim: string;
  is_sample: boolean;
  created_at: string;
  updated_at: string;
}

export interface Page {
  id: string;
  position: number;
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

/** Format v1 portable book package consumed by the reader. */
export interface PublicationPage {
  id: string;
  text: string;
}

export interface Publication {
  format: "pagemaster-publication";
  version: 1;
  id: string;
  title: string;
  author: string;
  age_band: string;
  trim: string;
  created_at: string;
  updated_at: string;
  pages: PublicationPage[];
  assets: never[];
}

export const AGE_BANDS = ["0-3", "4-7", "8-12"] as const;
export type AgeBand = (typeof AGE_BANDS)[number];

/** Release 1 ships one fixed trim. Later slices may add more. */
export const FIXED_TRIM_ID = "square-8x8";
export const FIXED_TRIM_LABEL = "Square 8\u00d78 in (fixed)";

export const PAGE_COUNT_MIN = 4;
export const PAGE_COUNT_MAX = 64;
export const PAGE_COUNT_DEFAULT = 12;
export const TITLE_MAX_CHARS = 120;
export const AUTHOR_MAX_CHARS = 120;
