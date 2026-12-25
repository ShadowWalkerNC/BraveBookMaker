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
    cover_color: source.book.cover_color,
    cover_image: source.book.cover_image,
    cover_alt: source.book.cover_alt,
    dedication: source.book.dedication ?? "",
    credits: source.book.credits ?? "",
    created_at: source.book.created_at,
    updated_at: source.book.updated_at,
    pages: ordered.map((p) => ({
      id: p.id,
      text: p.text,
      text_align: p.text_align,
      font_size: p.font_size,
      layout: p.layout,
      image_file: p.image_file,
      image_alt: p.image_alt,
      caption: p.caption ?? "",
      image_fit: p.image_fit ?? "contain",
      audio_file: p.audio_file ?? null,
    })),
    assets: [],
  };
}
