//! Local-first SQLite storage (rusqlite, bundled).
//!
//! One connection is opened at startup with WAL mode, a 5-second busy timeout,
//! and foreign keys enabled. Schema migration and first-run sample seeding
//! happen once during `Database::open`.

use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::models::{
    AGE_BANDS, Book, BookWithPages, NewBookInput, PAGE_COUNT_MAX, PAGE_COUNT_MIN, Page,
    TRIM_SQUARE_8X8, validate_input,
};

pub const DB_FILE_NAME: &str = "pagemaster.db";
const META_SAMPLE_SEEDED: &str = "sample_seeded";
const MAX_PAGE_TEXT_BYTES: usize = 32 * 1024;

/// Fictional sample book seeded once on first launch. Entirely invented.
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

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    /// Open the database, apply pragmas, run migrations once, and seed the
    /// fictional sample book exactly once (tracked in `meta`).
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create data folder: {e}"))?;
        }
        let mut conn =
            Connection::open(path).map_err(|e| format!("Could not open local database: {e}"))?;
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA journal_mode = WAL;",
        )
        .map_err(|e| format!("Could not configure local database: {e}"))?;
        migrate(&conn)?;
        seed_sample_once(&mut conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, String> {
        self.conn
            .lock()
            .map_err(|_| "Local database lock was interrupted.".to_string())
    }

    pub fn list_books(&self) -> Result<Vec<Book>, String> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, title, author, age_band, page_count, trim, is_sample, created_at, updated_at
                 FROM books ORDER BY created_at ASC, title ASC",
            )
            .map_err(|e| format!("Could not read shelf: {e}"))?;
        let books = stmt
            .query_map([], row_to_book)
            .map_err(|e| format!("Could not read shelf: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Could not read shelf: {e}"))?;
        Ok(books)
    }

    pub fn get_book(&self, id: &str) -> Result<BookWithPages, String> {
        let conn = self.lock()?;
        let book: Option<Book> = conn
            .query_row(
                "SELECT id, title, author, age_band, page_count, trim, is_sample, created_at, updated_at
                 FROM books WHERE id = ?1",
                params![id],
                row_to_book,
            )
            .optional()
            .map_err(|e| format!("Could not open book: {e}"))?;
        let book = book.ok_or_else(|| "Book not found.".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT page_uuid, position, text
                 FROM pages WHERE book_id = ?1 ORDER BY position ASC",
            )
            .map_err(|e| format!("Could not open book: {e}"))?;
        let pages = stmt
            .query_map(params![id], |row| {
                Ok(Page {
                    id: row.get("page_uuid")?,
                    position: row.get("position")?,
                    text: row.get("text")?,
                })
            })
            .map_err(|e| format!("Could not open book: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Could not open book: {e}"))?;
        Ok(BookWithPages { book, pages })
    }

    pub fn create_book(&self, input: &NewBookInput) -> Result<BookWithPages, String> {
        validate_input(input)?;
        debug_assert!(AGE_BANDS.contains(&input.age_band.as_str()));
        debug_assert!((PAGE_COUNT_MIN..=PAGE_COUNT_MAX).contains(&input.page_count));
        let now = now_unix_secs();
        let id = uuid::Uuid::new_v4().to_string();
        let title = input.title.trim().to_string();
        let author = input.author.trim().to_string();

        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin book save: {e}"))?;
        tx.execute(
            "INSERT INTO books (id, title, author, age_band, page_count, trim, is_sample, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8)",
            params![
                id,
                title,
                author,
                input.age_band,
                input.page_count,
                TRIM_SQUARE_8X8,
                now,
                now
            ],
        )
        .map_err(|e| format!("Could not save book: {e}"))?;

        let mut pages = Vec::with_capacity(input.page_count as usize);
        for position in 1..=input.page_count {
            let page_uuid = uuid::Uuid::new_v4().to_string();
            tx.execute(
                "INSERT INTO pages (page_uuid, book_id, position, text) VALUES (?1, ?2, ?3, '')",
                params![page_uuid, id, position],
            )
            .map_err(|e| format!("Could not save book pages: {e}"))?;
            pages.push(Page {
                id: page_uuid,
                position,
                text: String::new(),
            });
        }
        tx.commit()
            .map_err(|e| format!("Could not finish saving book: {e}"))?;

        let book = Book {
            id,
            title,
            author,
            age_band: input.age_band.clone(),
            page_count: input.page_count,
            trim: TRIM_SQUARE_8X8.to_string(),
            is_sample: false,
            created_at: now.clone(),
            updated_at: now,
        };
        Ok(BookWithPages { book, pages })
    }

    pub fn save_page_text(
        &self,
        book_id: &str,
        page_id: &str,
        original_text: &str,
        text: &str,
    ) -> Result<Page, String> {
        if book_id.trim().is_empty() || page_id.trim().is_empty() {
            return Err("Choose an existing book and page.".into());
        }
        if crate::publication::blank(text) || text.len() > MAX_PAGE_TEXT_BYTES {
            return Err("Enter plain story text between 1 byte and 32 KiB.".into());
        }
        if crate::publication::contains_markup(text) {
            return Err("Use plain story text, without HTML or executable links.".into());
        }

        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin page save: {e}"))?;

        let is_sample: Option<bool> = tx
            .query_row(
                "SELECT is_sample != 0 FROM books WHERE id = ?1",
                params![book_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("Could not read book: {e}"))?;
        match is_sample {
            None => return Err("Book not found.".into()),
            Some(true) => return Err("The sample book is read-only.".into()),
            Some(false) => {}
        }

        let current: Option<(i64, String)> = tx
            .query_row(
                "SELECT position, text FROM pages WHERE book_id = ?1 AND page_uuid = ?2",
                params![book_id, page_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("Could not read page: {e}"))?;
        let (position, existing_text) = match current {
            None => return Err("Page not found.".into()),
            Some(pair) => pair,
        };
        if existing_text != original_text {
            return Err("This page changed since you opened it. Reload before saving.".into());
        }

        tx.execute(
            "UPDATE pages SET text = ?1 WHERE book_id = ?2 AND page_uuid = ?3",
            params![text, book_id, page_id],
        )
        .map_err(|e| format!("Could not save the page: {e}"))?;
        tx.execute(
            "UPDATE books SET updated_at = ?1 WHERE id = ?2",
            params![now_unix_secs(), book_id],
        )
        .map_err(|e| format!("Could not update the book: {e}"))?;
        tx.commit()
            .map_err(|e| format!("Could not finish saving the page: {e}"))?;
        Ok(Page {
            id: page_id.to_owned(),
            position,
            text: text.to_owned(),
        })
    }

    pub fn delete_book(&self, id: &str) -> Result<(), String> {
        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin book delete: {e}"))?;
        let removed = tx
            .execute("DELETE FROM books WHERE id = ?1", params![id])
            .map_err(|e| format!("Could not delete book: {e}"))?;
        if removed == 0 {
            return Err("Book not found.".to_string());
        }
        tx.commit()
            .map_err(|e| format!("Could not finish deleting book: {e}"))?;
        Ok(())
    }

    pub fn add_page(&self, book_id: &str) -> Result<BookWithPages, String> {
        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin adding page: {e}"))?;
        let (is_sample, page_count): (bool, i64) = tx
            .query_row(
                "SELECT is_sample != 0, page_count FROM books WHERE id = ?1",
                params![book_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("Could not read book: {e}"))?
            .ok_or_else(|| "Book not found.".to_string())?;
        if is_sample {
            return Err("The sample book is read-only.".into());
        }
        if page_count >= PAGE_COUNT_MAX {
            return Err(format!("Books can have at most {PAGE_COUNT_MAX} pages."));
        }
        let new_count = page_count + 1;
        let page_uuid = uuid::Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO pages (page_uuid, book_id, position, text) VALUES (?1, ?2, ?3, '')",
            params![page_uuid, book_id, new_count],
        )
        .map_err(|e| format!("Could not add page: {e}"))?;
        tx.execute(
            "UPDATE books SET page_count = ?1, updated_at = ?2 WHERE id = ?3",
            params![new_count, now_unix_secs(), book_id],
        )
        .map_err(|e| format!("Could not update book: {e}"))?;
        tx.commit()
            .map_err(|e| format!("Could not finish adding page: {e}"))?;
        drop(conn);
        self.get_book(book_id)
    }

    pub fn delete_page(&self, book_id: &str, page_id: &str) -> Result<BookWithPages, String> {
        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin deleting page: {e}"))?;
        let (is_sample, page_count): (bool, i64) = tx
            .query_row(
                "SELECT is_sample != 0, page_count FROM books WHERE id = ?1",
                params![book_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("Could not read book: {e}"))?
            .ok_or_else(|| "Book not found.".to_string())?;
        if is_sample {
            return Err("The sample book is read-only.".into());
        }
        if page_count <= PAGE_COUNT_MIN {
            return Err(format!("Books must keep at least {PAGE_COUNT_MIN} pages."));
        }
        let removed = tx
            .execute(
                "DELETE FROM pages WHERE book_id = ?1 AND page_uuid = ?2",
                params![book_id, page_id],
            )
            .map_err(|e| format!("Could not delete page: {e}"))?;
        if removed == 0 {
            return Err("Page not found.".into());
        }
        let remaining_ids: Vec<String> = {
            let mut stmt = tx
                .prepare("SELECT page_uuid FROM pages WHERE book_id = ?1 ORDER BY position ASC")
                .map_err(|e| format!("Could not read remaining pages: {e}"))?;
            let rows = stmt
                .query_map(params![book_id], |row| row.get(0))
                .map_err(|e| format!("Could not read remaining pages: {e}"))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("Could not read remaining pages: {e}"))?
        };
        for (i, uuid) in remaining_ids.iter().enumerate() {
            tx.execute(
                "UPDATE pages SET position = ?1 WHERE book_id = ?2 AND page_uuid = ?3",
                params![-((i + 1) as i64), book_id, uuid],
            )
            .map_err(|e| format!("Could not renumber pages: {e}"))?;
        }
        for (i, uuid) in remaining_ids.iter().enumerate() {
            tx.execute(
                "UPDATE pages SET position = ?1 WHERE book_id = ?2 AND page_uuid = ?3",
                params![(i + 1) as i64, book_id, uuid],
            )
            .map_err(|e| format!("Could not renumber pages: {e}"))?;
        }
        tx.execute(
            "UPDATE books SET page_count = ?1, updated_at = ?2 WHERE id = ?3",
            params![remaining_ids.len() as i64, now_unix_secs(), book_id],
        )
        .map_err(|e| format!("Could not update book: {e}"))?;
        tx.commit()
            .map_err(|e| format!("Could not finish deleting page: {e}"))?;
        drop(conn);
        self.get_book(book_id)
    }

    pub fn reorder_page(
        &self,
        book_id: &str,
        page_id: &str,
        direction: &str,
    ) -> Result<BookWithPages, String> {
        let delta: i64 = match direction {
            "up" => -1,
            "down" => 1,
            _ => return Err("Reorder direction must be 'up' or 'down'.".into()),
        };
        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin reordering page: {e}"))?;
        let is_sample: Option<bool> = tx
            .query_row(
                "SELECT is_sample != 0 FROM books WHERE id = ?1",
                params![book_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("Could not read book: {e}"))?;
        match is_sample {
            None => return Err("Book not found.".into()),
            Some(true) => return Err("The sample book is read-only.".into()),
            Some(false) => {}
        }
        let current_pos: i64 = tx
            .query_row(
                "SELECT position FROM pages WHERE book_id = ?1 AND page_uuid = ?2",
                params![book_id, page_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("Could not read page: {e}"))?
            .ok_or_else(|| "Page not found.".to_string())?;
        let target_pos = current_pos + delta;
        let neighbor_id: Option<String> = tx
            .query_row(
                "SELECT page_uuid FROM pages WHERE book_id = ?1 AND position = ?2",
                params![book_id, target_pos],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("Could not read neighbor page: {e}"))?;
        let neighbor_id = match neighbor_id {
            Some(id) => id,
            None => {
                drop(tx);
                drop(conn);
                return self.get_book(book_id);
            }
        };
        // Swap using position 0 as temporary slot so UNIQUE(book_id, position) never collides.
        tx.execute(
            "UPDATE pages SET position = 0 WHERE book_id = ?1 AND page_uuid = ?2",
            params![book_id, page_id],
        )
        .map_err(|e| format!("Could not reorder page: {e}"))?;
        tx.execute(
            "UPDATE pages SET position = ?1 WHERE book_id = ?2 AND page_uuid = ?3",
            params![current_pos, book_id, neighbor_id],
        )
        .map_err(|e| format!("Could not reorder page: {e}"))?;
        tx.execute(
            "UPDATE pages SET position = ?1 WHERE book_id = ?2 AND page_uuid = ?3",
            params![target_pos, book_id, page_id],
        )
        .map_err(|e| format!("Could not reorder page: {e}"))?;
        tx.execute(
            "UPDATE books SET updated_at = ?1 WHERE id = ?2",
            params![now_unix_secs(), book_id],
        )
        .map_err(|e| format!("Could not update book: {e}"))?;
        tx.commit()
            .map_err(|e| format!("Could not finish reordering page: {e}"))?;
        drop(conn);
        self.get_book(book_id)
    }

    pub(crate) fn import_publication(
        &self,
        pub_data: &crate::publication::Publication,
    ) -> Result<BookWithPages, String> {
        crate::publication::validate_metadata(pub_data)?;
        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin book import: {e}"))?;

        let book_exists: bool = tx
            .query_row(
                "SELECT 1 FROM books WHERE id = ?1",
                params![pub_data.id],
                |_| Ok(true),
            )
            .optional()
            .map_err(|e| format!("Could not check existing books: {e}"))?
            .unwrap_or(false);
        let book_id = if book_exists {
            uuid::Uuid::new_v4().to_string()
        } else {
            pub_data.id.clone()
        };
        let now = now_unix_secs();
        let created_at = if pub_data.created_at.trim().is_empty() {
            now.as_str()
        } else {
            pub_data.created_at.as_str()
        };
        let updated_at = if pub_data.updated_at.trim().is_empty() {
            now.as_str()
        } else {
            pub_data.updated_at.as_str()
        };

        tx.execute(
            "INSERT INTO books (id, title, author, age_band, page_count, trim, is_sample, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8)",
            params![
                book_id,
                pub_data.title.trim(),
                pub_data.author.trim(),
                pub_data.age_band,
                pub_data.pages.len() as i64,
                pub_data.trim,
                created_at,
                updated_at,
            ],
        )
        .map_err(|e| format!("Could not import book: {e}"))?;

        for (index, page) in pub_data.pages.iter().enumerate() {
            let page_exists: bool = tx
                .query_row(
                    "SELECT 1 FROM pages WHERE page_uuid = ?1",
                    params![page.id],
                    |_| Ok(true),
                )
                .optional()
                .map_err(|e| format!("Could not check existing pages: {e}"))?
                .unwrap_or(false);
            let page_uuid = if book_exists || page_exists {
                uuid::Uuid::new_v4().to_string()
            } else {
                page.id.clone()
            };
            tx.execute(
                "INSERT INTO pages (page_uuid, book_id, position, text) VALUES (?1, ?2, ?3, ?4)",
                params![page_uuid, book_id, (index + 1) as i64, page.text],
            )
            .map_err(|e| format!("Could not import page: {e}"))?;
        }
        tx.commit()
            .map_err(|e| format!("Could not finish importing book: {e}"))?;
        drop(conn);
        self.get_book(&book_id)
    }
}

fn migrate(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS meta (
           key TEXT PRIMARY KEY,
           value TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS books (
           id TEXT PRIMARY KEY,
           title TEXT NOT NULL,
           author TEXT NOT NULL,
           age_band TEXT NOT NULL,
           page_count INTEGER NOT NULL,
           trim TEXT NOT NULL,
           is_sample INTEGER NOT NULL DEFAULT 0,
           created_at TEXT NOT NULL,
           updated_at TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS pages (
           page_uuid TEXT PRIMARY KEY,
           book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
           position INTEGER NOT NULL,
           text TEXT NOT NULL,
           UNIQUE(book_id, position)
         );",
    )
    .map_err(|e| format!("Could not set up local database: {e}"))
}

fn seed_sample_once(conn: &mut Connection) -> Result<(), String> {
    let tx = conn
        .transaction()
        .map_err(|e| format!("Could not begin sample seed: {e}"))?;
    let already_seeded: Option<String> = tx
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            params![META_SAMPLE_SEEDED],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("Could not read local database: {e}"))?;
    if already_seeded.is_some() {
        return Ok(());
    }

    let now = now_unix_secs();
    let id = uuid::Uuid::new_v4().to_string();
    tx.execute(
        "INSERT INTO books (id, title, author, age_band, page_count, trim, is_sample, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, ?8)",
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
        let page_uuid = uuid::Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO pages (page_uuid, book_id, position, text) VALUES (?1, ?2, ?3, ?4)",
            params![page_uuid, id, (i + 1) as i64, text],
        )
        .map_err(|e| format!("Could not seed sample pages: {e}"))?;
    }
    tx.execute(
        "INSERT INTO meta (key, value) VALUES (?1, '1')",
        params![META_SAMPLE_SEEDED],
    )
    .map_err(|e| format!("Could not record sample seed: {e}"))?;
    tx.commit()
        .map_err(|e| format!("Could not finish sample seed: {e}"))
}

fn row_to_book(row: &rusqlite::Row<'_>) -> rusqlite::Result<Book> {
    let is_sample_int: i64 = row.get("is_sample")?;
    Ok(Book {
        id: row.get("id")?,
        title: row.get("title")?,
        author: row.get("author")?,
        age_band: row.get("age_band")?,
        page_count: row.get("page_count")?,
        trim: row.get("trim")?,
        is_sample: is_sample_int != 0,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::NewBookInput;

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
    fn init_seeds_fictional_sample_once_and_never_reseeds_after_delete() {
        let (_dir, path) = temp_db();
        let db = Database::open(&path).expect("open");
        let books = db.list_books().expect("list");
        assert_eq!(books.len(), 1, "exactly one seeded book");
        assert_eq!(books[0].title, SAMPLE_TITLE);
        assert!(books[0].is_sample);
        assert_eq!(books[0].trim, TRIM_SQUARE_8X8);
        let full = db.get_book(&books[0].id).expect("get seeded");
        assert_eq!(full.pages.len(), SAMPLE_PAGES.len());
        assert_eq!(full.pages[0].position, 1);
        assert!(uuid::Uuid::parse_str(&full.pages[0].id).is_ok());

        db.delete_book(&books[0].id).expect("delete sample");
        drop(db);

        let reopened = Database::open(&path).expect("reopen");
        assert!(reopened.list_books().expect("list").is_empty());
    }

    #[test]
    fn create_and_get_roundtrip_with_empty_pages_and_uuids() {
        let (_dir, path) = temp_db();
        let db = Database::open(&path).expect("open");
        let created = db.create_book(&sample_input()).expect("create");
        assert_eq!(created.book.trim, TRIM_SQUARE_8X8);
        assert!(!created.book.is_sample);
        assert_eq!(created.pages.len(), 6);
        assert!(created.pages.iter().all(|p| p.text.is_empty()));
        assert!(created.pages.iter().all(|p| uuid::Uuid::parse_str(&p.id).is_ok()));
        let fetched = db.get_book(&created.book.id).expect("get");
        assert_eq!(fetched, created);
    }

    #[test]
    fn saves_and_reopens_a_page_without_touching_another_book_or_the_sample() {
        let (_dir, path) = temp_db();
        let db = Database::open(&path).unwrap();
        let sample = db.list_books().unwrap().remove(0);
        let sample_full = db.get_book(&sample.id).unwrap();
        let first = db.create_book(&sample_input()).unwrap();
        let second = db.create_book(&sample_input()).unwrap();
        let text = "The moon was bright.\nThe tide was quiet.";
        let saved = db
            .save_page_text(&first.book.id, &first.pages[1].id, &first.pages[1].text, text)
            .unwrap();
        assert_eq!(saved.text, text);
        assert_eq!(saved.id, first.pages[1].id);
        let reopened = db.get_book(&first.book.id).unwrap();
        assert_eq!(reopened.pages[0], first.pages[0]);
        assert_eq!(reopened.pages[1], saved);
        assert_eq!(db.get_book(&second.book.id).unwrap().pages, second.pages);

        let err = db
            .save_page_text(&sample.id, &sample_full.pages[0].id, SAMPLE_PAGES[0], text)
            .unwrap_err();
        assert!(err.contains("read-only"));
    }

    #[test]
    fn invalid_missing_and_stale_page_saves_return_specific_errors() {
        let (_dir, path) = temp_db();
        let db = Database::open(&path).unwrap();
        let book = db.create_book(&sample_input()).unwrap();
        let id = &book.book.id;
        let page_id = &book.pages[0].id;
        assert!(db.save_page_text("missing", page_id, "", "Story").unwrap_err().contains("Book not found"));
        assert!(db.save_page_text(id, "missing-page", "", "Story").unwrap_err().contains("Page not found"));
        assert!(db.save_page_text(id, page_id, "", "  ").is_err());
        assert!(db.save_page_text(id, page_id, "", "<script>text</script>").is_err());
        assert!(db.save_page_text(id, page_id, "", &"é".repeat(16_385)).is_err());
        db.save_page_text(id, page_id, "", "First save.").unwrap();
        assert!(db.save_page_text(id, page_id, "", "Stale edit.").unwrap_err().contains("changed"));
        assert_eq!(db.get_book(id).unwrap().pages[0].text, "First save.");
    }

    #[test]
    fn create_rejects_bad_input_including_markup_and_length() {
        let (_dir, path) = temp_db();
        let db = Database::open(&path).expect("open");
        let mut bad = sample_input();
        bad.title = "   ".to_string();
        assert!(db.create_book(&bad).is_err());
        let mut bad = sample_input();
        bad.title = "A".repeat(121);
        assert!(db.create_book(&bad).is_err());
        let mut bad = sample_input();
        bad.title = "<b>Nope</b>".to_string();
        assert!(db.create_book(&bad).is_err());
        let mut bad = sample_input();
        bad.author = String::new();
        assert!(db.create_book(&bad).is_err());
        let mut bad = sample_input();
        bad.author = "<script>x</script>".to_string();
        assert!(db.create_book(&bad).is_err());
        let mut bad = sample_input();
        bad.age_band = "13-99".to_string();
        assert!(db.create_book(&bad).is_err());
        let mut bad = sample_input();
        bad.page_count = 3;
        assert!(db.create_book(&bad).is_err());
        let mut bad = sample_input();
        bad.page_count = 65;
        assert!(db.create_book(&bad).is_err());
        assert_eq!(db.list_books().expect("list").len(), 1, "nothing extra saved");
    }

    #[test]
    fn delete_removes_book_and_pages() {
        let (_dir, path) = temp_db();
        let db = Database::open(&path).expect("open");
        let created = db.create_book(&sample_input()).expect("create");
        db.delete_book(&created.book.id).expect("delete");
        assert!(db.get_book(&created.book.id).is_err());
        assert_eq!(db.list_books().expect("list").len(), 1);
        assert!(db.delete_book(&created.book.id).is_err(), "second delete fails");
    }

    #[test]
    fn data_survives_reopen_with_wal_enabled() {
        let (_dir, path) = temp_db();
        let db = Database::open(&path).expect("open");
        let created = db.create_book(&sample_input()).expect("create");
        drop(db);

        let reopened = Database::open(&path).expect("reopen");
        let mode: String = reopened
            .lock()
            .unwrap()
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_ascii_lowercase(), "wal");
        let fetched = reopened.get_book(&created.book.id).expect("get after reopen");
        assert_eq!(fetched.book.title, "Test Title");
        assert_eq!(fetched.pages.len(), 6);
    }

    #[test]
    fn storyboard_add_reorder_delete_preserves_page_uuids() {
        let (_dir, path) = temp_db();
        let db = Database::open(&path).expect("open");
        let mut input = sample_input();
        input.page_count = 4;
        let book = db.create_book(&input).expect("create");
        let id = &book.book.id;
        let p1 = book.pages[0].id.clone();
        let p2 = book.pages[1].id.clone();

        db.save_page_text(id, &p1, "", "First").unwrap();
        db.save_page_text(id, &p2, "", "Second").unwrap();

        // Add page (4 -> 5)
        let after_add = db.add_page(id).unwrap();
        assert_eq!(after_add.book.page_count, 5);
        assert_eq!(after_add.pages.len(), 5);
        let p5 = after_add.pages[4].id.clone();
        assert_eq!(after_add.pages[4].position, 5);

        // Reorder page 1 down -> swaps with page 2 while keeping UUIDs
        let after_move = db.reorder_page(id, &p1, "down").unwrap();
        assert_eq!(after_move.pages[0].id, p2);
        assert_eq!(after_move.pages[0].text, "Second");
        assert_eq!(after_move.pages[1].id, p1);
        assert_eq!(after_move.pages[1].text, "First");

        // Delete added page (5 -> 4), then refuse below min (4)
        let after_del = db.delete_page(id, &p5).unwrap();
        assert_eq!(after_del.book.page_count, 4);
        assert_eq!(after_del.pages.len(), 4);
        assert!(db.delete_page(id, &p1).unwrap_err().contains("at least 4"));
    }
}
