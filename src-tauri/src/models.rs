//! Pagemaster data model: books with ordered, UUID-identified pages in local SQLite.

use serde::{Deserialize, Serialize};

pub const TRIM_SQUARE_8X8: &str = "square-8x8";
pub const TRIM_PORTRAIT_85X11: &str = "portrait-8.5x11";
pub const TRIM_TRADE_6X9: &str = "trade-6x9";
pub const TRIMS: [&str; 3] = [TRIM_SQUARE_8X8, TRIM_PORTRAIT_85X11, TRIM_TRADE_6X9];
pub const AGE_BANDS: [&str; 9] = [
    "0-3", "4-6", "4-7", "7-9", "8-12", "10-13", "14-18", "Adult", "College",
];

/// Display label for an age band without producing awkward strings like "Ages Adult".
pub fn age_band_label(age_band: &str) -> String {
    if age_band
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit())
    {
        format!("Ages {age_band}")
    } else {
        age_band.to_string()
    }
}
pub const TEXT_ALIGNS: [&str; 3] = ["left", "center", "right"];
pub const FONT_SIZES: [&str; 3] = ["sm", "md", "lg"];
pub const PAGE_LAYOUTS: [&str; 4] = ["art-top", "side-by-side", "full-bleed", "text-only"];
pub const IMAGE_FITS: [&str; 2] = ["contain", "cover"];
pub const DEFAULT_COVER_COLOR: &str = "#8c3f1d";
#[allow(dead_code)]
pub const COVER_COLORS: [&str; 6] = [
    "#8c3f1d", "#2a5c4f", "#334b76", "#7a3647", "#6b5825", "#4e3f6b",
];
pub const PAGE_COUNT_MIN: i64 = 4;
pub const PAGE_COUNT_MAX: i64 = 64;
pub const TITLE_MAX_CHARS: usize = 120;
pub const AUTHOR_MAX_CHARS: usize = 120;
pub const IMAGE_ALT_MAX_CHARS: usize = 240;
pub const COVER_ALT_MAX_CHARS: usize = 240;
pub const DEDICATION_MAX_CHARS: usize = 400;
pub const CREDITS_MAX_CHARS: usize = 600;
pub const CAPTION_MAX_CHARS: usize = 240;
pub const READER_NOTE_MAX_CHARS: usize = 4000;
pub const MAX_READER_INK_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Book {
    pub id: String,
    pub title: String,
    pub author: String,
    pub age_band: String,
    pub page_count: i64,
    pub written_pages: i64,
    pub trim: String,
    pub cover_color: String,
    pub cover_image: Option<String>,
    pub cover_alt: String,
    #[serde(default)]
    pub dedication: String,
    #[serde(default)]
    pub credits: String,
    pub is_sample: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Page {
    pub id: String,
    pub position: i64,
    pub text: String,
    pub text_align: String,
    pub font_size: String,
    pub layout: String,
    pub image_file: Option<String>,
    pub image_alt: String,
    #[serde(default)]
    pub caption: String,
    pub image_fit: String,
    pub audio_file: Option<String>,
}

/// Private per-page reader ink and study notes stored separately from author text.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReaderPageState {
    pub page_key: String,
    pub note_text: String,
    pub ink_json: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BookWithPages {
    pub book: Book,
    pub pages: Vec<Page>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewBookInput {
    pub title: String,
    pub author: String,
    pub age_band: String,
    pub page_count: i64,
    #[serde(default = "default_trim")]
    pub trim: String,
}

fn default_trim() -> String {
    TRIM_SQUARE_8X8.to_string()
}

fn default_image_fit() -> String {
    "contain".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateBookInput {
    pub id: String,
    pub title: String,
    pub author: String,
    pub age_band: String,
    #[serde(default = "default_trim")]
    pub trim: String,
    pub cover_color: String,
    pub cover_alt: String,
    #[serde(default)]
    pub dedication: String,
    #[serde(default)]
    pub credits: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavePageInput {
    pub id: String,
    pub page_id: String,
    pub original_text: String,
    pub text: String,
    pub text_align: String,
    pub font_size: String,
    pub layout: String,
    pub image_alt: String,
    #[serde(default)]
    pub caption: String,
    #[serde(default = "default_image_fit")]
    pub image_fit: String,
}

fn validate_book_fields(title: &str, author: &str, age_band: &str) -> Result<(), String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("Title is required.".to_string());
    }
    if title.chars().count() > TITLE_MAX_CHARS {
        return Err(format!("Title must be {TITLE_MAX_CHARS} characters or fewer."));
    }
    if crate::publication::contains_markup(title) {
        return Err("Title must be plain text, without HTML or executable links.".to_string());
    }
    let author = author.trim();
    if author.is_empty() {
        return Err("Author is required.".to_string());
    }
    if author.chars().count() > AUTHOR_MAX_CHARS {
        return Err(format!("Author must be {AUTHOR_MAX_CHARS} characters or fewer."));
    }
    if crate::publication::contains_markup(author) {
        return Err("Author must be plain text, without HTML or executable links.".to_string());
    }
    if !AGE_BANDS.contains(&age_band) {
        return Err(format!(
            "Age band must be one of {}.",
            AGE_BANDS.join(", ")
        ));
    }
    Ok(())
}

pub fn validate_trim(trim: &str) -> Result<(), String> {
    if !TRIMS.contains(&trim) {
        return Err(format!("Trim size must be one of {}.", TRIMS.join(", ")));
    }
    Ok(())
}

pub fn validate_image_fit(image_fit: &str) -> Result<(), String> {
    if !IMAGE_FITS.contains(&image_fit) {
        return Err(format!("Image fit must be one of {}.", IMAGE_FITS.join(", ")));
    }
    Ok(())
}

/// Backend-side validation. Mirrors the frontend so bad input can never
/// reach the database, even from a future caller.
pub fn validate_input(input: &NewBookInput) -> Result<(), String> {
    validate_book_fields(&input.title, &input.author, &input.age_band)?;
    validate_trim(&input.trim)?;
    if input.page_count < PAGE_COUNT_MIN || input.page_count > PAGE_COUNT_MAX {
        return Err(format!(
            "Page count must be {PAGE_COUNT_MIN}–{PAGE_COUNT_MAX}."
        ));
    }
    Ok(())
}

pub fn validate_cover_color(color: &str) -> Result<String, String> {
    let bytes = color.as_bytes();
    if bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(|b| b.is_ascii_hexdigit()) {
        Ok(color.to_ascii_lowercase())
    } else {
        Err("Cover color must be a valid hex color (#RRGGBB).".to_string())
    }
}

pub fn validate_cover_alt(cover_alt: &str) -> Result<(), String> {
    let trimmed = cover_alt.trim();
    if trimmed.chars().count() > COVER_ALT_MAX_CHARS {
        return Err(format!(
            "Cover description must be {COVER_ALT_MAX_CHARS} characters or fewer."
        ));
    }
    if crate::publication::contains_markup(trimmed) {
        return Err(
            "Cover description must be plain text, without HTML or executable links.".to_string(),
        );
    }
    Ok(())
}

pub fn validate_plain_optional_field(
    value: &str,
    max_chars: usize,
    label: &str,
) -> Result<(), String> {
    let trimmed = value.trim();
    if trimmed.chars().count() > max_chars {
        return Err(format!("{label} must be {max_chars} characters or fewer."));
    }
    if crate::publication::contains_markup(trimmed) {
        return Err(format!(
            "{label} must be plain text, without HTML or executable links."
        ));
    }
    Ok(())
}

pub fn validate_dedication(dedication: &str) -> Result<(), String> {
    validate_plain_optional_field(dedication, DEDICATION_MAX_CHARS, "Dedication")
}

pub fn validate_credits(credits: &str) -> Result<(), String> {
    validate_plain_optional_field(credits, CREDITS_MAX_CHARS, "Credits")
}

pub fn validate_caption(caption: &str) -> Result<(), String> {
    validate_plain_optional_field(caption, CAPTION_MAX_CHARS, "Caption")
}

pub fn validate_update_book(input: &UpdateBookInput) -> Result<String, String> {
    if input.id.trim().is_empty() {
        return Err("Book not found.".to_string());
    }
    validate_book_fields(&input.title, &input.author, &input.age_band)?;
    validate_trim(&input.trim)?;
    let normalized_color = validate_cover_color(&input.cover_color)?;
    validate_cover_alt(&input.cover_alt)?;
    validate_dedication(&input.dedication)?;
    validate_credits(&input.credits)?;
    Ok(normalized_color)
}

pub fn validate_layout(layout: &str) -> Result<(), String> {
    if !PAGE_LAYOUTS.contains(&layout) {
        return Err(format!(
            "Page layout must be one of {}.",
            PAGE_LAYOUTS.join(", ")
        ));
    }
    Ok(())
}

pub fn validate_formatting(text_align: &str, font_size: &str, image_alt: &str) -> Result<(), String> {
    if !TEXT_ALIGNS.contains(&text_align) {
        return Err(format!(
            "Text alignment must be one of {}.",
            TEXT_ALIGNS.join(", ")
        ));
    }
    if !FONT_SIZES.contains(&font_size) {
        return Err(format!(
            "Font size must be one of {}.",
            FONT_SIZES.join(", ")
        ));
    }
    let image_alt = image_alt.trim();
    if image_alt.chars().count() > IMAGE_ALT_MAX_CHARS {
        return Err(format!(
            "Image description must be {IMAGE_ALT_MAX_CHARS} characters or fewer."
        ));
    }
    if crate::publication::contains_markup(image_alt) {
        return Err("Image description must be plain text, without HTML or executable links.".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_exact_catalog_and_legacy_age_bands_without_remapping() {
        for band in ["0-3", "4-6", "4-7", "7-9", "8-12", "10-13", "14-18", "Adult", "College"] {
            let input = NewBookInput {
                title: "Fixture Book".into(),
                author: "Author".into(),
                age_band: band.into(),
                page_count: 4,
                trim: TRIM_SQUARE_8X8.into(),
            };
            assert!(validate_input(&input).is_ok(), "expected valid age band: {band}");
        }

        for bad in ["7\u{2013}9", "13-99", "13+", "", "adult"] {
            let input = NewBookInput {
                title: "Fixture Book".into(),
                author: "Author".into(),
                age_band: bad.into(),
                page_count: 4,
                trim: TRIM_SQUARE_8X8.into(),
            };
            assert!(validate_input(&input).is_err(), "expected rejected age band: {bad:?}");
        }
    }

    #[test]
    fn formats_age_band_labels_faithfully() {
        assert_eq!(age_band_label("0-3"), "Ages 0-3");
        assert_eq!(age_band_label("4-6"), "Ages 4-6");
        assert_eq!(age_band_label("4-7"), "Ages 4-7");
        assert_eq!(age_band_label("7-9"), "Ages 7-9");
        assert_eq!(age_band_label("8-12"), "Ages 8-12");
        assert_eq!(age_band_label("10-13"), "Ages 10-13");
        assert_eq!(age_band_label("14-18"), "Ages 14-18");
        assert_eq!(age_band_label("Adult"), "Adult");
        assert_eq!(age_band_label("College"), "College");
    }
}
