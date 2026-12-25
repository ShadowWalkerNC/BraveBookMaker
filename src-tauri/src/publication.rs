//! Pagemaster publication format v1: encode, decode, validate, save, and load.
//!
//! Format v1 is a single UTF-8 JSON file with full book metadata, ordered pages
//! carrying persistent UUIDs, and an `assets` array that must be empty in v1
//! (reserved for a future media-bundle milestone).

use crate::models::{
    AGE_BANDS, AUTHOR_MAX_CHARS, BookWithPages, DEFAULT_COVER_COLOR, PAGE_COUNT_MAX,
    PAGE_COUNT_MIN, TITLE_MAX_CHARS, validate_cover_alt, validate_cover_color,
    validate_formatting, validate_image_fit, validate_layout, validate_trim,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
};

pub(crate) const FORMAT_ID: &str = "pagemaster-publication";
pub(crate) const FORMAT_VERSION: u8 = 1;
pub(crate) const MAX_PACKAGE_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const MAX_PAGE_TEXT_BYTES: usize = 32 * 1024;
const MAX_ID_LEN: usize = 128;
pub(crate) const MAX_TIMESTAMP_LEN: usize = 64;

pub(crate) fn valid_identifier(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_LEN
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn default_cover_color() -> String {
    DEFAULT_COVER_COLOR.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub(crate) struct Publication {
    pub format: String,
    pub version: u8,
    pub id: String,
    pub title: String,
    pub author: String,
    pub age_band: String,
    pub trim: String,
    #[serde(default = "default_cover_color")]
    pub cover_color: String,
    #[serde(default)]
    pub cover_alt: String,
    #[serde(default)]
    pub dedication: String,
    #[serde(default)]
    pub credits: String,
    pub created_at: String,
    pub updated_at: String,
    pub pages: Vec<PublicationPage>,
    pub assets: Vec<serde_json::Value>,
}

fn default_text_align() -> String {
    "left".to_string()
}

fn default_font_size() -> String {
    "md".to_string()
}

fn default_layout() -> String {
    "art-top".to_string()
}

fn default_image_fit() -> String {
    "contain".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub(crate) struct PublicationPage {
    pub id: String,
    pub text: String,
    #[serde(default = "default_text_align")]
    pub text_align: String,
    #[serde(default = "default_font_size")]
    pub font_size: String,
    #[serde(default = "default_layout")]
    pub layout: String,
    #[serde(default)]
    pub image_alt: String,
    #[serde(default)]
    pub caption: String,
    #[serde(default = "default_image_fit")]
    pub image_fit: String,
    #[serde(default)]
    pub audio_file: Option<String>,
}

pub(crate) fn blank(text: &str) -> bool {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
        .is_empty()
}

/// Reject HTML-like tags (`<tag>`, `</tag>`, `<!--`, `<?xml`) and `javascript:`
/// URLs while allowing ordinary prose and math such as `"2 < 3"` and `"x < y"`.
pub(crate) fn contains_markup(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.match_indices("javascript").any(|(index, matched)| {
        lower[index + matched.len()..]
            .trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
            .starts_with(':')
    }) {
        return true;
    }
    lower.match_indices('<').any(|(index, _)| {
        let rest = &lower[index + 1..];
        let mut chars = rest.chars();
        match chars.next() {
            Some('/') => chars.next().is_some_and(|c| c.is_ascii_alphabetic()),
            Some(c) => c.is_ascii_alphabetic() || matches!(c, '!' | '?'),
            None => false,
        }
    })
}

pub(crate) fn validate_metadata(pub_data: &Publication) -> Result<(), String> {
    if pub_data.format != FORMAT_ID {
        return Err("This file is not a Pagemaster book package.".into());
    }
    if pub_data.version != FORMAT_VERSION {
        return Err(format!(
            "Unsupported Pagemaster book format version: {}.",
            pub_data.version
        ));
    }
    if !valid_identifier(&pub_data.id) {
        return Err("Export needs a valid book ID.".into());
    }
    if pub_data.created_at.len() > MAX_TIMESTAMP_LEN
        || pub_data.updated_at.len() > MAX_TIMESTAMP_LEN
    {
        return Err("Book timestamps are too long.".into());
    }
    let title = pub_data.title.trim();
    if title.is_empty() || title.chars().count() > TITLE_MAX_CHARS || contains_markup(title) {
        return Err("Book title must be plain text (1–120 characters).".into());
    }
    let author = pub_data.author.trim();
    if author.is_empty() || author.chars().count() > AUTHOR_MAX_CHARS || contains_markup(author) {
        return Err("Author must be plain text (1–120 characters).".into());
    }
    if !AGE_BANDS.contains(&pub_data.age_band.as_str()) {
        return Err(format!("Age band must be one of {}.", AGE_BANDS.join(", ")));
    }
    validate_trim(&pub_data.trim)?;
    validate_cover_color(&pub_data.cover_color)?;
    validate_cover_alt(&pub_data.cover_alt)?;
    crate::models::validate_dedication(&pub_data.dedication)?;
    crate::models::validate_credits(&pub_data.credits)?;
    if !pub_data.assets.is_empty() {
        return Err("Release 1 book packages must have an empty assets list.".into());
    }
    let page_count = i64::try_from(pub_data.pages.len()).unwrap_or(i64::MAX);
    if !(PAGE_COUNT_MIN..=PAGE_COUNT_MAX).contains(&page_count) {
        return Err(format!(
            "Book must contain between {PAGE_COUNT_MIN} and {PAGE_COUNT_MAX} pages."
        ));
    }
    let mut seen_ids = HashSet::with_capacity(pub_data.pages.len());
    for (index, page) in pub_data.pages.iter().enumerate() {
        let number = index + 1;
        if !valid_identifier(&page.id) {
            return Err(format!("Page {number} is missing a valid stable ID."));
        }
        if !seen_ids.insert(page.id.as_str()) {
            return Err(format!("Page {number} has a duplicate page ID."));
        }
        if blank(&page.text) {
            return Err(format!(
                "Page {number} is unfinished. Add the story text before exporting."
            ));
        }
        if page.text.len() > MAX_PAGE_TEXT_BYTES {
            return Err(format!("Page {number} exceeds the 32 KiB text limit."));
        }
        if contains_markup(&page.text) {
            return Err(format!(
                "Page {number} contains markup. Export accepts plain story text only."
            ));
        }
        validate_formatting(&page.text_align, &page.font_size, &page.image_alt)
            .map_err(|e| format!("Page {number}: {e}"))?;
        crate::models::validate_caption(&page.caption)
            .map_err(|e| format!("Page {number}: {e}"))?;
        validate_layout(&page.layout)
            .map_err(|e| format!("Page {number}: {e}"))?;
        validate_image_fit(&page.image_fit)
            .map_err(|e| format!("Page {number}: {e}"))?;
    }
    Ok(())
}

pub(crate) fn from_book(source: &BookWithPages) -> Result<Publication, String> {
    let book = &source.book;
    if source.pages.is_empty() || usize::try_from(book.page_count).ok() != Some(source.pages.len())
    {
        return Err("This book is missing one or more pages.".into());
    }
    let mut ordered: Vec<_> = source.pages.iter().collect();
    ordered.sort_unstable_by_key(|page| page.position);
    let mut pages = Vec::with_capacity(ordered.len());
    for (index, page) in ordered.into_iter().enumerate() {
        let number = index + 1;
        if usize::try_from(page.position).ok() != Some(number) {
            return Err("This book must have one page for each consecutive page number.".into());
        }
        pages.push(PublicationPage {
            id: page.id.clone(),
            text: page.text.clone(),
            text_align: page.text_align.clone(),
            font_size: page.font_size.clone(),
            layout: page.layout.clone(),
            image_alt: page.image_alt.clone(),
            caption: page.caption.clone(),
            image_fit: page.image_fit.clone(),
            audio_file: page.audio_file.clone(),
        });
    }
    let pub_data = Publication {
        format: FORMAT_ID.to_string(),
        version: FORMAT_VERSION,
        id: book.id.clone(),
        title: book.title.clone(),
        author: book.author.clone(),
        age_band: book.age_band.clone(),
        trim: book.trim.clone(),
        cover_color: book.cover_color.clone(),
        cover_alt: book.cover_alt.clone(),
        dedication: book.dedication.clone(),
        credits: book.credits.clone(),
        created_at: book.created_at.clone(),
        updated_at: book.updated_at.clone(),
        pages,
        assets: Vec::new(),
    };
    validate_metadata(&pub_data)?;
    Ok(pub_data)
}

pub(crate) fn encode(source: &BookWithPages) -> Result<Vec<u8>, String> {
    let pub_data = from_book(source)?;
    let mut output = serde_json::to_vec_pretty(&pub_data)
        .map_err(|error| format!("Could not encode the publication: {error}"))?;
    output.push(b'\n');
    if output.len() > MAX_PACKAGE_BYTES {
        return Err("Publication exceeds the 4 MiB limit.".into());
    }
    Ok(output)
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Publication, String> {
    if bytes.len() > MAX_PACKAGE_BYTES {
        return Err("Book file exceeds the 4 MiB limit.".into());
    }
    let pub_data: Publication = serde_json::from_slice(bytes)
        .map_err(|error| format!("Could not read book package JSON: {error}"))?;
    validate_metadata(&pub_data)?;
    Ok(pub_data)
}

fn write_atomic(path: &Path, output: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "Choose a valid folder to save the book file.".to_string())?;
    let tmp_path = parent.join(format!(".pagemaster-tmp-{}.json", uuid::Uuid::new_v4()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp_path)
        .map_err(|error| format!("Could not create export file: {error}"))?;
    let result = file.write_all(output).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = result {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Could not finish writing the book file: {error}"));
    }
    if let Err(error) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Could not save the book file: {error}"));
    }
    Ok(())
}

pub(crate) fn save_to_path(source: &BookWithPages, path: &Path) -> Result<(), String> {
    let output = encode(source)?;
    write_atomic(path, &output)
}

pub(crate) fn load_from_path(path: &Path) -> Result<Publication, String> {
    let file = File::open(path).map_err(|error| format!("Could not open book file: {error}"))?;
    let mut bytes = Vec::new();
    file.take((MAX_PACKAGE_BYTES as u64) + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Could not read book file: {error}"))?;
    decode(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{self, Database};
    use crate::models::{NewBookInput, TRIM_SQUARE_8X8};

    #[test]
    fn round_trips_full_metadata_and_persistent_page_ids() {
        let folder = tempfile::tempdir().unwrap();
        let database = Database::open(&db::db_path(folder.path())).unwrap();
        let input = NewBookInput {
            title: "Starlight Boat".into(),
            author: "Jordan".into(),
            age_band: "4-7".into(),
            page_count: 4,
            trim: TRIM_SQUARE_8X8.into(),
        };
        let mut book = database.create_book(&input).unwrap();
        for page in &book.pages {
            let text = format!("Page {} says 2 < 3 and x < y.", page.position);
            database
                .save_page_text(&book.book.id, &page.id, &page.text, &text)
                .unwrap();
        }
        book = database.get_book(&book.book.id).unwrap();
        let expected_ids: Vec<String> = book.pages.iter().map(|p| p.id.clone()).collect();

        let export_path = folder.path().join("starlight.json");
        save_to_path(&book, &export_path).unwrap();
        let loaded = load_from_path(&export_path).unwrap();

        assert_eq!(loaded.format, FORMAT_ID);
        assert_eq!(loaded.version, FORMAT_VERSION);
        assert_eq!(loaded.id, book.book.id);
        assert_eq!(loaded.title, "Starlight Boat");
        assert_eq!(loaded.author, "Jordan");
        assert_eq!(loaded.age_band, "4-7");
        assert_eq!(loaded.trim, TRIM_SQUARE_8X8);
        assert!(loaded.assets.is_empty());
        assert_eq!(
            loaded.pages.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            expected_ids.iter().map(|s| s.as_str()).collect::<Vec<_>>()
        );

        database.delete_book(&book.book.id).unwrap();
        let imported = database.import_publication(&loaded).unwrap();
        assert_eq!(imported.book.id, loaded.id);
        assert_eq!(imported.book.title, loaded.title);
        assert_eq!(imported.book.author, loaded.author);
        assert_eq!(imported.pages.len(), 4);
        assert_eq!(imported.pages[0].id, expected_ids[0]);
        assert_eq!(imported.pages[3].id, expected_ids[3]);
    }

    #[test]
    fn rejects_invalid_packages_and_non_empty_assets() {
        let folder = tempfile::tempdir().unwrap();
        let database = Database::open(&db::db_path(folder.path())).unwrap();
        let sample_meta = database.list_books().unwrap().remove(0);
        let sample = database.get_book(&sample_meta.id).unwrap();

        let mut pub_data = from_book(&sample).unwrap();
        pub_data.format = "other-format".into();
        let bad = serde_json::to_vec(&pub_data).unwrap();
        assert!(decode(&bad).unwrap_err().contains("not a Pagemaster"));

        let mut pub_data = from_book(&sample).unwrap();
        pub_data.version = 2;
        assert!(decode(&serde_json::to_vec(&pub_data).unwrap()).is_err());

        let mut pub_data = from_book(&sample).unwrap();
        pub_data.assets.push(serde_json::json!({ "kind": "image" }));
        assert!(
            decode(&serde_json::to_vec(&pub_data).unwrap())
                .unwrap_err()
                .contains("empty assets")
        );

        let mut pub_data = from_book(&sample).unwrap();
        pub_data.pages[1].id = pub_data.pages[0].id.clone();
        assert!(
            decode(&serde_json::to_vec(&pub_data).unwrap())
                .unwrap_err()
                .contains("duplicate")
        );

        let mut pub_data = from_book(&sample).unwrap();
        pub_data.pages[0].text = "<script>nope</script>".into();
        assert!(
            decode(&serde_json::to_vec(&pub_data).unwrap())
                .unwrap_err()
                .contains("markup")
        );

        let mut draft_sample = sample.clone();
        draft_sample.pages[2].text = "  ".into();
        assert!(encode(&draft_sample).unwrap_err().contains("Page 3 is unfinished"));
    }

    #[test]
    fn rejects_oversized_file_on_load() {
        let folder = tempfile::tempdir().unwrap();
        let huge_path = folder.path().join("huge.json");
        fs::write(&huge_path, vec![b' '; MAX_PACKAGE_BYTES + 16]).unwrap();
        assert!(load_from_path(&huge_path).unwrap_err().contains("4 MiB"));
    }

    #[test]
    fn decodes_legacy_v1_json_without_cover_or_layout_fields() {
        let legacy_json = br#"{
            "format": "pagemaster-publication",
            "version": 1,
            "id": "legacy-book-1",
            "title": "Old Story",
            "author": "Legacy Author",
            "age_band": "4-7",
            "trim": "square-8x8",
            "created_at": "100",
            "updated_at": "100",
            "pages": [
                {"id": "p1", "text": "One"},
                {"id": "p2", "text": "Two"},
                {"id": "p3", "text": "Three"},
                {"id": "p4", "text": "Four"}
            ],
            "assets": []
        }"#;
        let decoded = decode(legacy_json).unwrap();
        assert_eq!(decoded.cover_color, DEFAULT_COVER_COLOR);
        assert_eq!(decoded.cover_alt, "");
        assert_eq!(decoded.pages[0].layout, "art-top");
        assert_eq!(decoded.pages[0].text_align, "left");
        assert_eq!(decoded.pages[0].font_size, "md");
    }

    #[test]
    fn round_trips_catalog_age_bands_and_rejects_en_dash() {
        let folder = tempfile::tempdir().unwrap();
        let database = Database::open(&db::db_path(folder.path())).unwrap();
        let created = database
            .create_book(&NewBookInput {
                title: "Catalog Age Test".into(),
                author: "Jordan".into(),
                age_band: "7-9".into(),
                page_count: 4,
                trim: TRIM_SQUARE_8X8.into(),
            })
            .unwrap();
        for page in &created.pages {
            database
                .save_page_text(
                    &created.book.id,
                    &page.id,
                    &page.text,
                    &format!("Page {} text.", page.position),
                )
                .unwrap();
        }
        let mut sample = database.get_book(&created.book.id).unwrap();
        let decoded = decode(&encode(&sample).unwrap()).unwrap();
        assert_eq!(decoded.age_band, "7-9");

        sample.book.age_band = "Adult".into();
        let decoded = decode(&encode(&sample).unwrap()).unwrap();
        assert_eq!(decoded.age_band, "Adult");

        let mut bad = decoded;
        bad.age_band = "7\u{2013}9".into();
        assert!(decode(&serde_json::to_vec(&bad).unwrap()).is_err());
    }
}
