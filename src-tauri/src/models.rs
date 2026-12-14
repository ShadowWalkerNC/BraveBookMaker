//! PR1 data model: books with ordered pages, stored in local SQLite.

use serde::{Deserialize, Serialize};

pub const TRIM_SQUARE_8X8: &str = "square-8x8";
pub const AGE_BANDS: [&str; 3] = ["0-3", "4-7", "8-12"];
pub const PAGE_COUNT_MIN: i64 = 4;
pub const PAGE_COUNT_MAX: i64 = 64;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Book {
    pub id: String,
    pub title: String,
    pub author: String,
    pub age_band: String,
    pub page_count: i64,
    pub trim: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Page {
    pub page_number: i64,
    pub text: String,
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
}

/// Backend-side validation. Mirrors the frontend so bad input can never
/// reach the database, even from a future caller.
pub fn validate_input(input: &NewBookInput) -> Result<(), String> {
    if input.title.trim().is_empty() {
        return Err("Title is required.".to_string());
    }
    if input.author.trim().is_empty() {
        return Err("Author is required.".to_string());
    }
    if !AGE_BANDS.contains(&input.age_band.as_str()) {
        return Err(format!(
            "Age band must be one of {}.",
            AGE_BANDS.join(", ")
        ));
    }
    if input.page_count < PAGE_COUNT_MIN || input.page_count > PAGE_COUNT_MAX {
        return Err(format!(
            "Page count must be {PAGE_COUNT_MIN}–{PAGE_COUNT_MAX}."
        ));
    }
    Ok(())
}
