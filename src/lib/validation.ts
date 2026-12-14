import {
  AGE_BANDS,
  PAGE_COUNT_MAX,
  PAGE_COUNT_MIN,
  type NewBookInput,
} from "./types";

export type BookInputErrors = Partial<Record<"title" | "author" | "age_band" | "page_count", string>>;

/** Pure validation shared by the form (and mirrored by the Rust backend). */
export function validateBookInput(input: NewBookInput): BookInputErrors {
  const errors: BookInputErrors = {};
  if (!input.title.trim()) errors.title = "Title is required.";
  if (!input.author.trim()) errors.author = "Author is required.";
  if (!(AGE_BANDS as readonly string[]).includes(input.age_band)) {
    errors.age_band = `Age band must be one of ${AGE_BANDS.join(", ")}.`;
  }
  if (
    !Number.isInteger(input.page_count) ||
    input.page_count < PAGE_COUNT_MIN ||
    input.page_count > PAGE_COUNT_MAX
  ) {
    errors.page_count = `Page count must be ${PAGE_COUNT_MIN}\u2013${PAGE_COUNT_MAX}.`;
  }
  return errors;
}

export function isValidBookInput(input: NewBookInput): boolean {
  return Object.keys(validateBookInput(input)).length === 0;
}
