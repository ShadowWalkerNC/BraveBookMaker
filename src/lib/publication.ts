import type { BookWithPages, Publication } from "./types";

/** Convert a loaded SQLite book into a format-v1 Publication object for the reader. */
export function toPublication(source: BookWithPages): Publication {
  const ordered = [...source.pages].sort((a, b) => a.position - b.position);
  return {
    format: "pagemaster-publication",
    version: 1,
    id: source.book.id,
    title: source.book.title,
    author: source.book.author,
    age_band: source.book.age_band,
    trim: source.book.trim,
    created_at: source.book.created_at,
    updated_at: source.book.updated_at,
    pages: ordered.map((p) => ({ id: p.id, text: p.text })),
    assets: [],
  };
}
