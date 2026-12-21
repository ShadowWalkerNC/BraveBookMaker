//! Text-only Pagemaster publication v1 export from the local shelf.
use crate::{db, models::BookWithPages};
use serde::Serialize;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

const MAX_PACKAGE_BYTES: usize = 256 * 1024;

#[derive(Serialize)]
struct Publication<'a> {
    format: &'static str,
    version: u8,
    id: &'a str,
    title: &'a str,
    pages: Vec<PublicationPage<'a>>,
}

#[derive(Serialize)]
struct PublicationPage<'a> {
    id: String,
    text: &'a str,
}

pub(crate) fn blank(text: &str) -> bool {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
        .is_empty()
}

// Export only plain story text. This is deliberately more conservative than the
// reader's markup checks: reject any HTML-like tag or declaration and JS URL,
// but allow ordinary math such as "2 < 3". Never sanitize away the author's text.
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
        lower[index + 1..]
            .trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
            .trim_start_matches('/')
            .trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '!' | '?'))
    })
}

fn encode(source: &BookWithPages) -> Result<Vec<u8>, String> {
    let book = &source.book;
    if blank(&book.id) || blank(&book.title) || contains_markup(&book.title) {
        return Err("Export needs a book ID and a plain-text title.".into());
    }
    if source.pages.is_empty() || usize::try_from(book.page_count).ok() != Some(source.pages.len()) {
        return Err("This book is missing one or more pages.".into());
    }
    let mut ordered: Vec<_> = source.pages.iter().collect();
    ordered.sort_unstable_by_key(|page| page.page_number);
    let mut pages = Vec::with_capacity(ordered.len());
    for (index, page) in ordered.into_iter().enumerate() {
        let number = index + 1;
        if usize::try_from(page.page_number).ok() != Some(number) {
            return Err("This book must have one page for each consecutive page number.".into());
        }
        if blank(&page.text)
            || page.text == db::placeholder_page_text(page.page_number, book.page_count, &book.title)
        {
            return Err(format!("Page {number} is unfinished. Add the story text before exporting."));
        }
        if contains_markup(&page.text) {
            return Err(format!("Page {number} contains markup. Export accepts plain story text only."));
        }
        pages.push(PublicationPage {
            id: format!("{}-p{number}", book.id),
            text: &page.text,
        });
    }

    let mut output = serde_json::to_vec(&Publication {
        format: "pagemaster-publication",
        version: 1,
        id: &book.id,
        title: &book.title,
        pages,
    })
    .map_err(|error| format!("Could not encode the publication: {error}"))?;
    output.push(b'\n');
    if output.len() > MAX_PACKAGE_BYTES {
        return Err("Publication exceeds the shelf reader's 256 KiB limit.".into());
    }
    Ok(output)
}

fn write_new(path: &Path, output: &[u8]) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("Could not create a new export in Downloads: {error}"))?;
    let result = file.write_all(output).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = result {
        let cleanup = fs::remove_file(path);
        return Err(if cleanup.is_ok() {
            format!("Could not finish the export; the incomplete file was removed: {error}")
        } else {
            format!("Could not finish the export. An incomplete file may remain in Downloads: {error}")
        });
    }
    Ok(())
}

/// Save only within the Downloads folder resolved by Tauri. The frontend can
/// request a book ID, not a file name or path. No existing file is overwritten.
pub(crate) fn save(source: &BookWithPages, downloads: &Path) -> Result<PathBuf, String> {
    let output = encode(source)?;
    let path = downloads.join(format!("Pagemaster-{}.json", uuid::Uuid::new_v4()));
    write_new(&path, &output)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::NewBookInput;

    fn sample(db_path: &Path) -> BookWithPages {
        db::init_db(db_path).unwrap();
        let book = db::list_books(db_path).unwrap().remove(0);
        db::get_book(db_path, &book.id).unwrap()
    }

    #[test]
    fn saves_fictional_sample_in_stable_order_with_reader_v1_shape() {
        let folder = tempfile::tempdir().unwrap();
        let mut book = sample(&db::db_path(folder.path()));
        book.pages.reverse();
        let saved = save(&book, folder.path()).unwrap();
        assert_eq!(saved.parent(), Some(folder.path()));
        assert_eq!(saved.extension().and_then(|value| value.to_str()), Some("json"));

        let stored = fs::read(saved).unwrap();
        assert_eq!(stored, encode(&book).unwrap());
        assert!(stored.len() <= MAX_PACKAGE_BYTES);
        let parsed: serde_json::Value = serde_json::from_slice(&stored).unwrap();
        assert_eq!(parsed["format"], "pagemaster-publication");
        assert_eq!(parsed["version"], 1);
        assert_eq!(parsed["id"].as_str(), Some(book.book.id.as_str()));
        assert_eq!(parsed["title"], db::SAMPLE_TITLE);
        let pages = parsed["pages"].as_array().unwrap();
        assert_eq!(pages.len(), db::SAMPLE_PAGES.len());
        for (index, (page, expected_text)) in pages.iter().zip(db::SAMPLE_PAGES).enumerate() {
            let expected_id = format!("{}-p{}", book.book.id, index + 1);
            assert_eq!(page["id"].as_str(), Some(expected_id.as_str()));
            assert_eq!(page["text"], expected_text);
        }
    }

    #[test]
    fn newly_written_book_can_be_exported_in_page_order() {
        let folder = tempfile::tempdir().unwrap();
        let db_path = db::db_path(folder.path());
        db::init_db(&db_path).unwrap();
        let input = NewBookInput {
            title: "Test story".into(),
            author: "Test author".into(),
            age_band: db::SAMPLE_AGE_BAND.into(),
            page_count: 4,
        };
        let book = db::create_book(&db_path, &input).unwrap();
        for page in book.pages.iter().rev() {
            let text = format!("Story page {}.", page.page_number);
            db::save_page_text(&db_path, &book.book.id, page.page_number, &page.text, &text).unwrap();
        }
        let reopened = db::get_book(&db_path, &book.book.id).unwrap();
        let path = save(&reopened, folder.path()).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(json["title"], "Test story");
        assert_eq!(json["pages"].as_array().unwrap().len(), 4);
        assert_eq!(json["pages"][0]["text"], "Story page 1.");
        assert_eq!(json["pages"][3]["text"], "Story page 4.");
    }

    #[test]
    fn rejects_unfinished_export_and_never_overwrites_an_existing_file() {
        let folder = tempfile::tempdir().unwrap();
        let db_path = db::db_path(folder.path());
        let mut sample_book = sample(&db_path);
        let input = NewBookInput {
            title: "Not written yet".into(),
            author: "Test Author".into(),
            age_band: db::SAMPLE_AGE_BAND.into(),
            page_count: 4,
        };
        let draft = db::create_book(&db_path, &input).unwrap();
        assert!(save(&draft, folder.path()).unwrap_err().contains("unfinished"));
        sample_book.pages[0].text = " \n\t\u{feff}".into();
        assert!(encode(&sample_book).unwrap_err().contains("unfinished"));
        sample_book.pages[0].text = "<img src=x onerror = value>".into();
        assert!(encode(&sample_book).unwrap_err().contains("markup"));
        sample_book.pages[0].text = "javascript \t: not story text".into();
        assert!(encode(&sample_book).unwrap_err().contains("markup"));
        sample_book.pages[0].text = "é".repeat(MAX_PACKAGE_BYTES / 2);
        assert!(encode(&sample_book).unwrap_err().contains("256 KiB"));
        sample_book.pages[0].text = "2 < 3".into();
        assert!(encode(&sample_book).is_ok());
        sample_book.pages[0].page_number = 2;
        assert!(encode(&sample_book).unwrap_err().contains("consecutive"));

        let old = folder.path().join("keep.json");
        fs::write(&old, b"keep me").unwrap();
        assert!(write_new(&old, b"replace").is_err());
        assert_eq!(fs::read(old).unwrap().as_slice(), b"keep me");
    }
}
