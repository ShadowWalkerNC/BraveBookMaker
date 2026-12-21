//! Local-first SQLite storage (rusqlite, bundled).
//!
//! One connection is opened per command from the stored database path, so
//! every write is durable on disk and every reopen sees the same shelf.

use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::models::{
    AGE_BANDS, Book, BookWithPages, NewBookInput, PAGE_COUNT_MAX, PAGE_COUNT_MIN, Page,
    TRIM_SQUARE_8X8, validate_input,
};

pub const DB_FILE_NAME: &str = "brave-book-maker.db";

/// Fictional sample book seeded on first launch. Entirely invented.
pub const SAMPLE_TITLE: &str = "Bramble the Brave Bunny";
pub const SAMPLE_AUTHOR: &str = "Sample Storybook";
pub const SAMPLE_AGE_BAND: &str = "4-7";
pub const SAMPLE_PAGES: [&str; 8] = [
    "Bramble was a small bunny with very long ears and a very big heart. Every morning, Bramble ate one crunchy carrot and planned one brave thing.",
    "One windy morning, a little bluebird landed on the fence. \"My song flew away in the storm,\" chirped the bird. \"I cannot sing without it!\"",
    "Bramble tied a red scarf around those long ears so the wind could not tangle them. \"Then we will find your song together,\" said Bramble.",
    "They searched the sunny meadow first. The daisies hummed, the bees buzzed, but nowhere did they hear the bluebird's lost song.",
    "They searched the pebbly brook next. The water gurgled a giggly tune. \"That is close,\" said the bird, \"but it is not quite mine.\"",
    "At last they climbed Berry Hill, where the wind loves to hide things. And there, caught on a bramble bush, sparkled a tiny silver note!",
    "\"My song!\" sang the bluebird, and the whole hill sang with her. Bramble clapped two soft paws and laughed all the way home.",
    "That night, Bramble drew a picture of the hill and wrote underneath: being brave means helping someone find their song. The end.",
];

pub fn db_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(DB_FILE_NAME)
}

fn now_unix_secs() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs().to_string())
        .unwrap_or_else(|_| "0".to_string())
}

fn open(path: &Path) -> Result<Connection, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Could not create data folder: {e}"))?;
    }
    Connection::open(path).map_err(|e| format!("Could not open local database: {e}"))
}

fn migrate(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS books (
           id TEXT PRIMARY KEY,
           title TEXT NOT NULL,
           author TEXT NOT NULL,
           age_band TEXT NOT NULL,
           page_count INTEGER NOT NULL,
           trim TEXT NOT NULL,
           created_at TEXT NOT NULL,
           updated_at TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS pages (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
           page_number INTEGER NOT NULL,
           text TEXT NOT NULL,
           UNIQUE(book_id, page_number)
         );",
    )
    .map_err(|e| format!("Could not set up local database: {e}"))
}

/// Create tables if needed and seed the fictional sample on first launch.
/// Safe to call on every startup: seeding only runs when the shelf is empty.
pub fn init_db(path: &Path) -> Result<(), String> {
    let conn = open(path)?;
    migrate(&conn)?;
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM books", [], |row| row.get(0))
        .map_err(|e| format!("Could not read local database: {e}"))?;
    if count == 0 {
        seed_sample(&conn)?;
    }
    Ok(())
}

fn seed_sample(conn: &Connection) -> Result<(), String> {
    let now = now_unix_secs();
    let id = uuid::Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO books (id, title, author, age_band, page_count, trim, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            SAMPLE_TITLE,
            SAMPLE_AUTHOR,
            SAMPLE_AGE_BAND,
            SAMPLE_PAGES.len() as i64,
            TRIM_SQUARE_8X8,
            now,
            now,
        ],
    )
    .map_err(|e| format!("Could not seed sample book: {e}"))?;
    for (i, text) in SAMPLE_PAGES.iter().enumerate() {
        conn.execute(
            "INSERT INTO pages (book_id, page_number, text) VALUES (?1, ?2, ?3)",
            params![id, (i + 1) as i64, text],
        )
        .map_err(|e| format!("Could not seed sample pages: {e}"))?;
    }
    Ok(())
}

fn row_to_book(row: &rusqlite::Row<'_>) -> rusqlite::Result<Book> {
    Ok(Book {
        id: row.get("id")?,
        title: row.get("title")?,
        author: row.get("author")?,
        age_band: row.get("age_band")?,
        page_count: row.get("page_count")?,
        trim: row.get("trim")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn list_books(path: &Path) -> Result<Vec<Book>, String> {
    let conn = open(path)?;
    migrate(&conn)?;
    let mut stmt = conn
        .prepare("SELECT id, title, author, age_band, page_count, trim, created_at, updated_at FROM books ORDER BY created_at ASC, title ASC")
        .map_err(|e| format!("Could not read shelf: {e}"))?;
    let books = stmt
        .query_map([], row_to_book)
        .map_err(|e| format!("Could not read shelf: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Could not read shelf: {e}"))?;
    Ok(books)
}

pub fn get_book(path: &Path, id: &str) -> Result<BookWithPages, String> {
    let conn = open(path)?;
    migrate(&conn)?;
    let book: Option<Book> = conn
        .query_row(
            "SELECT id, title, author, age_band, page_count, trim, created_at, updated_at FROM books WHERE id = ?1",
            params![id],
            row_to_book,
        )
        .optional()
        .map_err(|e| format!("Could not open book: {e}"))?;
    let book = book.ok_or_else(|| "Book not found.".to_string())?;
    let mut stmt = conn
        .prepare("SELECT page_number, text FROM pages WHERE book_id = ?1 ORDER BY page_number ASC")
        .map_err(|e| format!("Could not open book: {e}"))?;
    let pages = stmt
        .query_map(params![id], |row| {
            Ok(Page {
                page_number: row.get("page_number")?,
                text: row.get("text")?,
            })
        })
        .map_err(|e| format!("Could not open book: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Could not open book: {e}"))?;
    Ok(BookWithPages { book, pages })
}

pub(crate) fn placeholder_page_text(page_number: i64, page_count: i64, title: &str) -> String {
    format!(
        "Page {page_number} of {page_count} — “{title}” starts here. Write this page in the storyboard slice; your words will live on this device."
    )
}

pub fn create_book(path: &Path, input: &NewBookInput) -> Result<BookWithPages, String> {
    validate_input(input)?;
    debug_assert!(AGE_BANDS.contains(&input.age_band.as_str()));
    debug_assert!((PAGE_COUNT_MIN..=PAGE_COUNT_MAX).contains(&input.page_count));
    let conn = open(path)?;
    migrate(&conn)?;
    let now = now_unix_secs();
    let id = uuid::Uuid::new_v4().to_string();
    let title = input.title.trim().to_string();
    let author = input.author.trim().to_string();
    conn.execute(
        "INSERT INTO books (id, title, author, age_band, page_count, trim, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![id, title, author, input.age_band, input.page_count, TRIM_SQUARE_8X8, now, now],
    )
    .map_err(|e| format!("Could not save book: {e}"))?;
    let mut pages = Vec::with_capacity(input.page_count as usize);
    for n in 1..=input.page_count {
        let text = placeholder_page_text(n, input.page_count, &title);
        conn.execute(
            "INSERT INTO pages (book_id, page_number, text) VALUES (?1, ?2, ?3)",
            params![id, n, text],
        )
        .map_err(|e| format!("Could not save book pages: {e}"))?;
        pages.push(Page { page_number: n, text });
    }
    let book = Book {
        id,
        title,
        author,
        age_band: input.age_band.clone(),
        page_count: input.page_count,
        trim: TRIM_SQUARE_8X8.to_string(),
        created_at: now.clone(),
        updated_at: now,
    };
    Ok(BookWithPages { book, pages })
}

pub fn delete_book(path: &Path, id: &str) -> Result<(), String> {
    let conn = open(path)?;
    migrate(&conn)?;
    let removed = conn
        .execute("DELETE FROM books WHERE id = ?1", params![id])
        .map_err(|e| format!("Could not delete book: {e}"))?;
    if removed == 0 {
        return Err("Book not found.".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::NewBookInput;
    use std::path::PathBuf;

    fn temp_db() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join(DB_FILE_NAME);
        (dir, path)
    }

    fn sample_input() -> NewBookInput {
        NewBookInput {
            title: "Test Title".to_string(),
            author: "Test Author".to_string(),
            age_band: "0-3".to_string(),
            page_count: 6,
        }
    }

    #[test]
    fn init_seeds_fictional_sample_once() {
        let (_dir, path) = temp_db();
        init_db(&path).expect("init");
        init_db(&path).expect("re-init is safe");
        let books = list_books(&path).expect("list");
        assert_eq!(books.len(), 1, "exactly one seeded book");
        assert_eq!(books[0].title, SAMPLE_TITLE);
        assert_eq!(books[0].trim, TRIM_SQUARE_8X8);
        let full = get_book(&path, &books[0].id).expect("get seeded");
        assert_eq!(full.pages.len(), SAMPLE_PAGES.len());
        assert_eq!(full.pages[0].page_number, 1);
        assert!(full.pages[0].text.contains("Bramble"));
    }

    #[test]
    fn create_and_get_roundtrip_with_fixed_trim() {
        let (_dir, path) = temp_db();
        init_db(&path).expect("init");
        let created = create_book(&path, &sample_input()).expect("create");
        assert_eq!(created.book.trim, TRIM_SQUARE_8X8);
        assert_eq!(created.pages.len(), 6);
        let books = list_books(&path).expect("list");
        assert_eq!(books.len(), 2, "sample plus new book");
        let fetched = get_book(&path, &created.book.id).expect("get");
        assert_eq!(fetched, created);
    }

    #[test]
    fn create_rejects_bad_input() {
        let (_dir, path) = temp_db();
        init_db(&path).expect("init");
        let mut bad = sample_input();
        bad.title = "   ".to_string();
        assert!(create_book(&path, &bad).is_err());
        let mut bad = sample_input();
        bad.author = String::new();
        assert!(create_book(&path, &bad).is_err());
        let mut bad = sample_input();
        bad.age_band = "13-99".to_string();
        assert!(create_book(&path, &bad).is_err());
        let mut bad = sample_input();
        bad.page_count = 3;
        assert!(create_book(&path, &bad).is_err());
        let mut bad = sample_input();
        bad.page_count = 65;
        assert!(create_book(&path, &bad).is_err());
        assert_eq!(list_books(&path).expect("list").len(), 1, "nothing extra saved");
    }

    #[test]
    fn delete_removes_book_and_pages() {
        let (_dir, path) = temp_db();
        init_db(&path).expect("init");
        let created = create_book(&path, &sample_input()).expect("create");
        delete_book(&path, &created.book.id).expect("delete");
        assert!(get_book(&path, &created.book.id).is_err());
        assert_eq!(list_books(&path).expect("list").len(), 1);
        assert!(delete_book(&path, &created.book.id).is_err(), "second delete fails");
    }

    #[test]
    fn data_survives_reopen() {
        let (_dir, path) = temp_db();
        init_db(&path).expect("init");
        let created = create_book(&path, &sample_input()).expect("create");
        // Simulate an app restart: fresh init on the same file keeps everything.
        init_db(&path).expect("re-init");
        let books = list_books(&path).expect("list");
        assert_eq!(books.len(), 2);
        let fetched = get_book(&path, &created.book.id).expect("get after reopen");
        assert_eq!(fetched.book.title, "Test Title");
        assert_eq!(fetched.pages.len(), 6);
    }
}
