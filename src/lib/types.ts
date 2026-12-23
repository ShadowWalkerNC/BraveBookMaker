// Shared contract between the Svelte frontend and the Rust backend.
// Field names are snake_case to match the serde JSON from Tauri commands.

export type TextAlign = "left" | "center" | "right";
export type FontSize = "sm" | "md" | "lg";

export const PAGE_LAYOUTS = [
  "art-top",
  "side-by-side",
  "full-bleed",
  "text-only",
] as const;
export type PageLayout = (typeof PAGE_LAYOUTS)[number];

export const IMAGE_FITS = ["contain", "cover"] as const;
export type ImageFit = (typeof IMAGE_FITS)[number];

export const TRIM_OPTIONS = [
  { id: "square-8x8", label: "Square 8\u00d78 in" },
  { id: "portrait-8.5x11", label: "Portrait 8.5\u00d711 in" },
  { id: "trade-6x9", label: "Trade 6\u00d79 in" },
] as const;
export type TrimId = (typeof TRIM_OPTIONS)[number]["id"];
export const TRIM_IDS: readonly TrimId[] = TRIM_OPTIONS.map((t) => t.id);

export function trimLabel(trim: string): string {
  return TRIM_OPTIONS.find((t) => t.id === trim)?.label ?? trim;
}

export const DEFAULT_COVER_COLOR = "#8c3f1d";
export const COVER_COLORS = [
  "#8c3f1d",
  "#2a5c4f",
  "#334b76",
  "#7a3647",
  "#6b5825",
  "#4e3f6b",
] as const;
export const COVER_ALT_MAX_CHARS = 240;

export interface Book {
  id: string;
  title: string;
  author: string;
  age_band: string;
  page_count: number;
  written_pages: number;
  trim: string;
  cover_color: string;
  cover_image: string | null;
  cover_alt: string;
  is_sample: boolean;
  created_at: string;
  updated_at: string;
}

export interface Page {
  id: string;
  position: number;
  text: string;
  text_align: TextAlign;
  font_size: FontSize;
  layout: PageLayout;
  image_file: string | null;
  image_alt: string;
  image_fit: ImageFit;
  audio_file: string | null;
}

export interface OfflineVoice {
  name: string;
  culture: string;
  gender: string;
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
  trim: string;
}

export interface UpdateBookInput {
  id: string;
  title: string;
  author: string;
  age_band: string;
  trim: string;
  cover_color: string;
  cover_alt: string;
}

export interface SavePageInput {
  id: string;
  page_id: string;
  original_text: string;
  text: string;
  text_align: TextAlign;
  font_size: FontSize;
  layout: PageLayout;
  image_alt: string;
  image_fit: ImageFit;
}

/** Format v1 portable book package consumed by the reader. */
export interface PublicationPage {
  id: string;
  text: string;
  text_align: TextAlign;
  font_size: FontSize;
  layout: PageLayout;
  image_file: string | null;
  image_alt: string;
  image_fit: ImageFit;
  audio_file: string | null;
}

export interface Publication {
  format: "pagemaster-publication";
  version: 1;
  id: string;
  title: string;
  author: string;
  age_band: string;
  trim: string;
  cover_color: string;
  cover_image: string | null;
  cover_alt: string;
  created_at: string;
  updated_at: string;
  pages: PublicationPage[];
  assets: never[];
}

export const AGE_BANDS = ["0-3", "4-7", "8-12"] as const;
export type AgeBand = (typeof AGE_BANDS)[number];

/** Default trim size. Multi-trim supports square, portrait, and trade sizes. */
export const FIXED_TRIM_ID: TrimId = "square-8x8";
export const FIXED_TRIM_LABEL = "Square 8\u00d78 in";

export const PAGE_COUNT_MIN = 4;
export const PAGE_COUNT_MAX = 64;
export const PAGE_COUNT_DEFAULT = 8;
export const TITLE_MAX_CHARS = 120;
export const AUTHOR_MAX_CHARS = 120;
export const IMAGE_ALT_MAX_CHARS = 240;
