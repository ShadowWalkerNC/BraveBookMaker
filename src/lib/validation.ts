import {
  AGE_BANDS,
  AUTHOR_MAX_CHARS,
  CAPTION_MAX_CHARS,
  COVER_ALT_MAX_CHARS,
  CREDITS_MAX_CHARS,
  DEDICATION_MAX_CHARS,
  PAGE_COUNT_MAX,
  PAGE_COUNT_MIN,
  TITLE_MAX_CHARS,
  TRIM_IDS,
  type NewBookInput,
  type UpdateBookInput,
} from "./types";

export type BookInputErrors = Partial<
  Record<"title" | "author" | "age_band" | "page_count" | "trim", string>
>;
export type UpdateBookErrors = Partial<
  Record<
    "title" | "author" | "age_band" | "trim" | "cover_color" | "cover_alt" | "dedication" | "credits",
    string
  >
>;

/** Reject HTML-like tags and javascript: URLs while allowing prose like "2 < 3" or "x < y". */
export function containsMarkup(text: string): boolean {
  const lower = text.toLowerCase();
  if (/javascript[\s\ufeff]*:/i.test(lower)) {
    return true;
  }
  return /<(\/?[a-z]|[!?])/.test(lower);
}

export function isValidCoverColor(color: string): boolean {
  return /^#[0-9a-fA-F]{6}$/.test(color);
}

/** Pure validation shared by the form (and mirrored by the Rust backend). */
export function validateBookInput(input: NewBookInput): BookInputErrors {
  const errors: BookInputErrors = {};
  const title = input.title.trim();
  const author = input.author.trim();

  if (!title) {
    errors.title = "Title is required.";
  } else if ([...title].length > TITLE_MAX_CHARS) {
    errors.title = `Title must be ${TITLE_MAX_CHARS} characters or fewer.`;
  } else if (containsMarkup(title)) {
    errors.title = "Title must be plain text, without HTML or executable links.";
  }

  if (!author) {
    errors.author = "Author is required.";
  } else if ([...author].length > AUTHOR_MAX_CHARS) {
    errors.author = `Author must be ${AUTHOR_MAX_CHARS} characters or fewer.`;
  } else if (containsMarkup(author)) {
    errors.author = "Author must be plain text, without HTML or executable links.";
  }

  if (!(AGE_BANDS as readonly string[]).includes(input.age_band)) {
    errors.age_band = `Age band must be one of ${AGE_BANDS.join(", ")}.`;
  }

  if (!(TRIM_IDS as readonly string[]).includes(input.trim)) {
    errors.trim = `Trim size must be one of ${TRIM_IDS.join(", ")}.`;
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

export function validateUpdateBookInput(input: UpdateBookInput): UpdateBookErrors {
  const errors: UpdateBookErrors = {};
  const title = input.title.trim();
  const author = input.author.trim();
  const coverAlt = input.cover_alt.trim();

  if (!title) {
    errors.title = "Title is required.";
  } else if ([...title].length > TITLE_MAX_CHARS) {
    errors.title = `Title must be ${TITLE_MAX_CHARS} characters or fewer.`;
  } else if (containsMarkup(title)) {
    errors.title = "Title must be plain text, without HTML or executable links.";
  }

  if (!author) {
    errors.author = "Author is required.";
  } else if ([...author].length > AUTHOR_MAX_CHARS) {
    errors.author = `Author must be ${AUTHOR_MAX_CHARS} characters or fewer.`;
  } else if (containsMarkup(author)) {
    errors.author = "Author must be plain text, without HTML or executable links.";
  }

  if (!(AGE_BANDS as readonly string[]).includes(input.age_band)) {
    errors.age_band = `Age band must be one of ${AGE_BANDS.join(", ")}.`;
  }

  if (!(TRIM_IDS as readonly string[]).includes(input.trim)) {
    errors.trim = `Trim size must be one of ${TRIM_IDS.join(", ")}.`;
  }

  if (!isValidCoverColor(input.cover_color)) {
    errors.cover_color = "Cover color must be a valid hex color (#RRGGBB).";
  }

  if ([...coverAlt].length > COVER_ALT_MAX_CHARS) {
    errors.cover_alt = `Cover description must be ${COVER_ALT_MAX_CHARS} characters or fewer.`;
  } else if (containsMarkup(coverAlt)) {
    errors.cover_alt = "Cover description must be plain text, without HTML or executable links.";
  }

  const dedication = (input.dedication ?? "").trim();
  if ([...dedication].length > DEDICATION_MAX_CHARS) {
    errors.dedication = `Dedication must be ${DEDICATION_MAX_CHARS} characters or fewer.`;
  } else if (containsMarkup(dedication)) {
    errors.dedication = "Dedication must be plain text, without HTML or executable links.";
  }

  const credits = (input.credits ?? "").trim();
  if ([...credits].length > CREDITS_MAX_CHARS) {
    errors.credits = `Credits must be ${CREDITS_MAX_CHARS} characters or fewer.`;
  } else if (containsMarkup(credits)) {
    errors.credits = "Credits must be plain text, without HTML or executable links.";
  }

  return errors;
}

export function validateCaption(caption: string): string | null {
  const trimmed = caption.trim();
  if ([...trimmed].length > CAPTION_MAX_CHARS) {
    return `Caption must be ${CAPTION_MAX_CHARS} characters or fewer.`;
  }
  if (containsMarkup(trimmed)) {
    return "Caption must be plain text, without HTML or executable links.";
  }
  return null;
}

export function isValidBookInput(input: NewBookInput): boolean {
  return Object.keys(validateBookInput(input)).length === 0;
}
