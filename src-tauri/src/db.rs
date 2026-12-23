//! Local-first SQLite storage (rusqlite, bundled) plus per-book local image assets.
//!
//! One connection is opened at startup with foreign keys enabled, a 5-second
//! busy timeout, and WAL mode. Schema migration and first-run sample seeding
//! happen once during `Database::open`.

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use image::ImageFormat;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::models::{
    AGE_BANDS, Book, BookWithPages, DEFAULT_COVER_COLOR, NewBookInput, PAGE_COUNT_MAX,
    PAGE_COUNT_MIN, Page, SavePageInput, TRIM_SQUARE_8X8, UpdateBookInput, validate_cover_color,
    validate_formatting, validate_image_fit, validate_input, validate_layout, validate_update_book,
};

pub const DB_FILE_NAME: &str = "pagemaster.db";
const META_SAMPLE_SEEDED: &str = "sample_seeded";
pub(crate) const MAX_PAGE_TEXT_BYTES: usize = 32 * 1024;
pub(crate) const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
pub(crate) const MAX_AUDIO_BYTES: u64 = 15 * 1024 * 1024;

const BOOK_SELECT_SQL: &str = "SELECT b.id, b.title, b.author, b.age_band, b.page_count, b.trim,
        b.cover_color, b.cover_image, b.cover_alt,
        b.is_sample, b.created_at, b.updated_at,
        (SELECT COUNT(*) FROM pages p
         WHERE p.book_id = b.id
           AND trim(replace(replace(replace(p.text, char(9), ''), char(10), ''), char(13), '')) != '') AS written_pages
 FROM books b";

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

pub(crate) fn is_safe_asset_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 160
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub(crate) fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(crate) fn mime_for_ext(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

pub(crate) fn ext_for_mime(mime: &str) -> Option<&'static str> {
    match mime {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/webp" => Some("webp"),
        _ => None,
    }
}

pub(crate) fn audio_mime_for_ext(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        "wav" => Some("audio/wav"),
        "ogg" => Some("audio/ogg"),
        "webm" => Some("audio/webm"),
        "mp3" => Some("audio/mpeg"),
        "m4a" | "mp4" => Some("audio/mp4"),
        _ => None,
    }
}

pub(crate) fn audio_ext_for_mime(mime: &str) -> Option<&'static str> {
    match mime {
        "audio/wav" => Some("wav"),
        "audio/ogg" => Some("ogg"),
        "audio/webm" => Some("webm"),
        "audio/mpeg" => Some("mp3"),
        "audio/mp4" => Some("m4a"),
        _ => None,
    }
}

pub(crate) fn validate_audio_bytes(bytes: &[u8]) -> Result<(&'static str, &'static str), String> {
    if bytes.is_empty() {
        return Err("The selected audio file is empty.".into());
    }
    if bytes.len() as u64 > MAX_AUDIO_BYTES {
        return Err("Audio file exceeds the 15 MiB limit.".into());
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        return Ok(("wav", "audio/wav"));
    }
    if bytes.len() >= 4 && &bytes[0..4] == b"OggS" {
        return Ok(("ogg", "audio/ogg"));
    }
    if bytes.len() >= 4 && bytes[0..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        return Ok(("webm", "audio/webm"));
    }
    if (bytes.len() >= 3 && &bytes[0..3] == b"ID3")
        || (bytes.len() >= 2 && bytes[0] == 0xFF && (bytes[1] & 0xE0) == 0xE0)
    {
        return Ok(("mp3", "audio/mpeg"));
    }
    if bytes.len() >= 8 && &bytes[4..8] == b"ftyp" {
        return Ok(("m4a", "audio/mp4"));
    }
    Err("Unsupported audio format. Choose a WAV, MP3, OGG, M4A, or WebM audio file.".into())
}

fn read_validated_audio_file(source_path: &Path) -> Result<(Vec<u8>, &'static str), String> {
    let file =
        File::open(source_path).map_err(|e| format!("Could not open selected audio: {e}"))?;
    let mut bytes = Vec::new();
    file.take(MAX_AUDIO_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Could not read selected audio: {e}"))?;
    let (ext, _mime) = validate_audio_bytes(&bytes)?;
    Ok((bytes, ext))
}

pub(crate) fn validate_image_bytes(bytes: &[u8]) -> Result<&'static str, String> {
    if bytes.is_empty() {
        return Err("The selected image file is empty.".into());
    }
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        return Err("Image file exceeds the 10 MiB limit.".into());
    }
    // Sniff magic bytes — accept only PNG, JPEG, or WebP (reject SVG/HTML/unknown).
    let format = image::guess_format(bytes)
        .map_err(|_| "Unsupported image format. Choose a PNG, JPG, or WebP image.".to_string())?;
    let ext = match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::WebP => "webp",
        _ => {
            return Err(
                "Unsupported image format. Choose a PNG, JPG, or WebP image.".into(),
            );
        }
    };
    // Verify the image actually decodes cleanly so corrupt files fail early.
    image::load_from_memory_with_format(bytes, format)
        .map_err(|_| "The selected file is not a valid image.".to_string())?;
    Ok(ext)
}

fn read_validated_image_file(source_path: &Path) -> Result<(Vec<u8>, &'static str), String> {
    let file =
        File::open(source_path).map_err(|e| format!("Could not open selected image: {e}"))?;
    let mut bytes = Vec::new();
    file.take(MAX_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Could not read selected image: {e}"))?;
    let ext = validate_image_bytes(&bytes)?;
    Ok((bytes, ext))
}

pub(crate) struct ArchivePageImport {
    pub id: String,
    pub text: String,
    pub text_align: String,
    pub font_size: String,
    pub layout: String,
    pub image_alt: String,
    pub image_fit: String,
    pub image: Option<(String, Vec<u8>)>,
    pub audio: Option<(String, Vec<u8>)>,
}

pub(crate) struct ArchiveBookImport {
    pub id: String,
    pub title: String,
    pub author: String,
    pub age_band: String,
    pub trim: String,
    pub cover_color: String,
    pub cover_alt: String,
    pub created_at: String,
    pub updated_at: String,
    pub cover_image: Option<(String, Vec<u8>)>,
    pub pages: Vec<ArchivePageImport>,
}

pub(crate) fn write_file_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "Invalid asset folder.".to_string())?;
    fs::create_dir_all(parent).map_err(|e| format!("Could not create asset folder: {e}"))?;
    let tmp = parent.join(format!(".tmp-{}.bin", uuid::Uuid::new_v4()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| format!("Could not create asset file: {e}"))?;
    let res = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = res {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Could not write asset file: {e}"));
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Could not save asset file: {e}"));
    }
    Ok(())
}

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
    assets_dir: PathBuf,
}

impl Database {
    /// Open the database, apply pragmas, run migrations once, and seed the
    /// fictional sample book exactly once (tracked in `meta`).
    pub fn open(path: &Path) -> Result<Self, String> {
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(|e| format!("Could not create data folder: {e}"))?;
        let assets_dir = parent.join("assets");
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
            assets_dir,
        })
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, String> {
        self.conn
            .lock()
            .map_err(|_| "Local database lock was interrupted.".to_string())
    }

    fn book_assets_dir(&self, book_id: &str) -> Result<PathBuf, String> {
        if !is_safe_id(book_id) {
            return Err("Invalid book ID.".into());
        }
        Ok(self.assets_dir.join(book_id))
    }

    fn remove_asset_file_best_effort(&self, book_id: &str, filename: &str) {
        if !is_safe_id(book_id) || !is_safe_asset_filename(filename) {
            return;
        }
        let target = self.assets_dir.join(book_id).join(filename);
        let _ = fs::remove_file(target);
    }

    fn fetch_book(conn: &Connection, id: &str) -> Result<Book, String> {
        let sql = format!("{BOOK_SELECT_SQL} WHERE b.id = ?1");
        let book: Option<Book> = conn
            .query_row(&sql, params![id], row_to_book)
            .optional()
            .map_err(|e| format!("Could not open book: {e}"))?;
        book.ok_or_else(|| "Book not found.".to_string())
    }

    fn read_asset_bytes(
        &self,
        book_id: &str,
        filename: Option<String>,
    ) -> Result<Option<(String, Vec<u8>)>, String> {
        let Some(filename) = filename else {
            return Ok(None);
        };
        if !is_safe_id(book_id) || !is_safe_asset_filename(&filename) {
            return Err("Stored image filename is invalid.".into());
        }
        let path = self.assets_dir.join(book_id).join(&filename);
        if !path.exists() {
            return Ok(None);
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");
        let mime =
            mime_for_ext(ext).ok_or_else(|| "Unsupported stored image type.".to_string())?;
        let file = File::open(&path).map_err(|e| format!("Could not open stored image: {e}"))?;
        let mut bytes = Vec::new();
        file.take(MAX_IMAGE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Could not read stored image: {e}"))?;
        Ok(Some((mime.to_string(), bytes)))
    }

    fn read_audio_asset_bytes(
        &self,
        book_id: &str,
        filename: Option<String>,
    ) -> Result<Option<(String, Vec<u8>)>, String> {
        let Some(filename) = filename else {
            return Ok(None);
        };
        if !is_safe_id(book_id) || !is_safe_asset_filename(&filename) {
            return Err("Stored audio filename is invalid.".into());
        }
        let path = self.assets_dir.join(book_id).join(&filename);
        if !path.exists() {
            return Ok(None);
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let mime =
            audio_mime_for_ext(ext).ok_or_else(|| "Unsupported stored audio type.".to_string())?;
        let file = File::open(&path).map_err(|e| format!("Could not open stored audio: {e}"))?;
        let mut bytes = Vec::new();
        file.take(MAX_AUDIO_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Could not read stored audio: {e}"))?;
        Ok(Some((mime.to_string(), bytes)))
    }

    pub fn list_books(&self) -> Result<Vec<Book>, String> {
        let conn = self.lock()?;
        let sql = format!("{BOOK_SELECT_SQL} ORDER BY b.created_at ASC, b.title ASC");
        let mut stmt = conn
            .prepare(&sql)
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
        let book = Self::fetch_book(&conn, id)?;
        let mut stmt = conn
            .prepare(
                "SELECT page_uuid, position, text, text_align, font_size, layout, image_file, image_alt, image_fit, audio_file
                 FROM pages WHERE book_id = ?1 ORDER BY position ASC",
            )
            .map_err(|e| format!("Could not open book: {e}"))?;
        let pages = stmt
            .query_map(params![id], row_to_page)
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
            "INSERT INTO books (id, title, author, age_band, page_count, trim, cover_color, cover_image, cover_alt, is_sample, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, '', 0, ?8, ?9)",
            params![
                id,
                title,
                author,
                input.age_band,
                input.page_count,
                input.trim,
                DEFAULT_COVER_COLOR,
                now,
                now
            ],
        )
        .map_err(|e| format!("Could not save book: {e}"))?;

        let mut pages = Vec::with_capacity(input.page_count as usize);
        for position in 1..=input.page_count {
            let page_uuid = uuid::Uuid::new_v4().to_string();
            tx.execute(
                "INSERT INTO pages (page_uuid, book_id, position, text, text_align, font_size, layout, image_file, image_alt, image_fit, audio_file)
                 VALUES (?1, ?2, ?3, '', 'left', 'md', 'art-top', NULL, '', 'contain', NULL)",
                params![page_uuid, id, position],
            )
            .map_err(|e| format!("Could not save book pages: {e}"))?;
            pages.push(Page {
                id: page_uuid,
                position,
                text: String::new(),
                text_align: "left".to_string(),
                font_size: "md".to_string(),
                layout: "art-top".to_string(),
                image_file: None,
                image_alt: String::new(),
                image_fit: "contain".to_string(),
                audio_file: None,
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
            written_pages: 0,
            trim: input.trim.clone(),
            cover_color: DEFAULT_COVER_COLOR.to_string(),
            cover_image: None,
            cover_alt: String::new(),
            is_sample: false,
            created_at: now.clone(),
            updated_at: now,
        };
        Ok(BookWithPages { book, pages })
    }

    pub fn update_book(&self, input: &UpdateBookInput) -> Result<Book, String> {
        let normalized_color = validate_update_book(input)?;
        let title = input.title.trim();
        let author = input.author.trim();
        let cover_alt = input.cover_alt.trim();

        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin book update: {e}"))?;
        let is_sample: Option<bool> = tx
            .query_row(
                "SELECT is_sample != 0 FROM books WHERE id = ?1",
                params![input.id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("Could not read book: {e}"))?;
        match is_sample {
            None => return Err("Book not found.".into()),
            Some(true) => return Err("The sample book is read-only.".into()),
            Some(false) => {}
        }
        tx.execute(
            "UPDATE books
             SET title = ?1, author = ?2, age_band = ?3, trim = ?4, cover_color = ?5, cover_alt = ?6, updated_at = ?7
             WHERE id = ?8",
            params![
                title,
                author,
                input.age_band,
                input.trim,
                normalized_color,
                cover_alt,
                now_unix_secs(),
                input.id,
            ],
        )
        .map_err(|e| format!("Could not update book: {e}"))?;
        tx.commit()
            .map_err(|e| format!("Could not finish updating book: {e}"))?;
        Self::fetch_book(&conn, &input.id)
    }

    pub fn set_cover_image(&self, book_id: &str, source_path: &Path) -> Result<Book, String> {
        if !is_safe_id(book_id) {
            return Err("Book not found.".into());
        }
        let (bytes, ext) = read_validated_image_file(source_path)?;
        let new_filename = format!("cover-{}.{}", uuid::Uuid::new_v4(), ext);
        let dir = self.book_assets_dir(book_id)?;
        let dest = dir.join(&new_filename);

        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin cover image save: {e}"))?;
        let existing: Option<(bool, Option<String>)> = tx
            .query_row(
                "SELECT is_sample != 0, cover_image FROM books WHERE id = ?1",
                params![book_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("Could not read book: {e}"))?;
        let old_cover_image = match existing {
            None => return Err("Book not found.".into()),
            Some((true, _)) => return Err("The sample book is read-only.".into()),
            Some((false, old)) => old,
        };

        write_file_atomic(&dest, &bytes)?;

        if let Err(e) = tx.execute(
            "UPDATE books SET cover_image = ?1, updated_at = ?2 WHERE id = ?3",
            params![new_filename, now_unix_secs(), book_id],
        ) {
            let _ = fs::remove_file(&dest);
            return Err(format!("Could not save cover image: {e}"));
        }
        if let Err(e) = tx.commit() {
            let _ = fs::remove_file(&dest);
            return Err(format!("Could not finish saving cover image: {e}"));
        }
        if let Some(old) = old_cover_image {
            self.remove_asset_file_best_effort(book_id, &old);
        }
        Self::fetch_book(&conn, book_id)
    }

    pub fn remove_cover_image(&self, book_id: &str) -> Result<Book, String> {
        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin cover image removal: {e}"))?;
        let existing: Option<(bool, Option<String>)> = tx
            .query_row(
                "SELECT is_sample != 0, cover_image FROM books WHERE id = ?1",
                params![book_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("Could not read book: {e}"))?;
        let old_cover_image = match existing {
            None => return Err("Book not found.".into()),
            Some((true, _)) => return Err("The sample book is read-only.".into()),
            Some((false, old)) => old,
        };
        tx.execute(
            "UPDATE books SET cover_image = NULL, updated_at = ?1 WHERE id = ?2",
            params![now_unix_secs(), book_id],
        )
        .map_err(|e| format!("Could not remove cover image: {e}"))?;
        tx.commit()
            .map_err(|e| format!("Could not finish removing cover image: {e}"))?;

        if let Some(old) = old_cover_image {
            self.remove_asset_file_best_effort(book_id, &old);
        }
        Self::fetch_book(&conn, book_id)
    }

    /// Returns `(mime_type, raw_bytes)` for a book's stored cover illustration, if any.
    pub fn read_cover_image_bytes(&self, book_id: &str) -> Result<Option<(String, Vec<u8>)>, String> {
        let conn = self.lock()?;
        let cover_image: Option<String> = conn
            .query_row(
                "SELECT cover_image FROM books WHERE id = ?1",
                params![book_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("Could not read cover image metadata: {e}"))?
            .flatten();
        drop(conn);
        self.read_asset_bytes(book_id, cover_image)
    }

    /// Returns a `data:image/...;base64,...` URI safe to render under strict CSP `img-src 'self' data:`.
    pub fn read_cover_image_data_uri(&self, book_id: &str) -> Result<Option<String>, String> {
        let Some((mime, bytes)) = self.read_cover_image_bytes(book_id)? else {
            return Ok(None);
        };
        Ok(Some(format!("data:{mime};base64,{}", BASE64.encode(bytes))))
    }

    pub fn save_page(&self, input: &SavePageInput) -> Result<Page, String> {
        let book_id = input.id.as_str();
        let page_id = input.page_id.as_str();
        let text = input.text.as_str();
        let image_alt = input.image_alt.trim();

        if book_id.trim().is_empty() || page_id.trim().is_empty() {
            return Err("Choose an existing book and page.".into());
        }
        if crate::publication::blank(text) {
            return Err("This page is empty. Write your story text before saving.".into());
        }
        if text.len() > MAX_PAGE_TEXT_BYTES {
            return Err("Story text exceeds the 32 KiB limit for one page.".into());
        }
        if crate::publication::contains_markup(text) {
            return Err("Use plain story text, without HTML or executable links.".into());
        }
        validate_formatting(&input.text_align, &input.font_size, image_alt)?;
        validate_layout(&input.layout)?;
        validate_image_fit(&input.image_fit)?;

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

        let current: Option<(i64, String, Option<String>, Option<String>)> = tx
            .query_row(
                "SELECT position, text, image_file, audio_file FROM pages WHERE book_id = ?1 AND page_uuid = ?2",
                params![book_id, page_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()
            .map_err(|e| format!("Could not read page: {e}"))?;
        let (position, existing_text, image_file, audio_file) = match current {
            None => return Err("Page not found.".into()),
            Some(quad) => quad,
        };
        if existing_text != input.original_text {
            return Err("This page changed since you opened it. Reload before saving.".into());
        }

        tx.execute(
            "UPDATE pages
             SET text = ?1, text_align = ?2, font_size = ?3, layout = ?4, image_alt = ?5, image_fit = ?6
             WHERE book_id = ?7 AND page_uuid = ?8",
            params![
                text,
                input.text_align,
                input.font_size,
                input.layout,
                image_alt,
                input.image_fit,
                book_id,
                page_id
            ],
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
            text_align: input.text_align.clone(),
            font_size: input.font_size.clone(),
            layout: input.layout.clone(),
            image_file,
            image_alt: image_alt.to_owned(),
            image_fit: input.image_fit.clone(),
            audio_file,
        })
    }

    #[cfg(test)]
    pub fn save_page_text(
        &self,
        book_id: &str,
        page_id: &str,
        original_text: &str,
        text: &str,
    ) -> Result<Page, String> {
        self.save_page(&SavePageInput {
            id: book_id.to_owned(),
            page_id: page_id.to_owned(),
            original_text: original_text.to_owned(),
            text: text.to_owned(),
            text_align: "left".to_owned(),
            font_size: "md".to_owned(),
            layout: "art-top".to_owned(),
            image_alt: String::new(),
            image_fit: "contain".to_owned(),
        })
    }

    pub fn set_page_image(
        &self,
        book_id: &str,
        page_id: &str,
        source_path: &Path,
    ) -> Result<Page, String> {
        if !is_safe_id(book_id) || !is_safe_id(page_id) {
            return Err("Choose an existing book and page.".into());
        }
        let (bytes, ext) = read_validated_image_file(source_path)?;

        let new_filename = format!("{page_id}-{}.{}", uuid::Uuid::new_v4(), ext);
        let dir = self.book_assets_dir(book_id)?;
        let dest = dir.join(&new_filename);

        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin image save: {e}"))?;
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
        let existing: Option<(i64, String, String, String, String, Option<String>, String, String, Option<String>)> = tx
            .query_row(
                "SELECT position, text, text_align, font_size, layout, image_file, image_alt, image_fit, audio_file
                 FROM pages WHERE book_id = ?1 AND page_uuid = ?2",
                params![book_id, page_id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                        row.get(8)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| format!("Could not read page: {e}"))?;
        let (position, text, text_align, font_size, layout, old_image_file, image_alt, image_fit, audio_file) =
            existing.ok_or_else(|| "Page not found.".to_string())?;

        write_file_atomic(&dest, &bytes)?;

        if let Err(e) = tx.execute(
            "UPDATE pages SET image_file = ?1 WHERE book_id = ?2 AND page_uuid = ?3",
            params![new_filename, book_id, page_id],
        ) {
            let _ = fs::remove_file(&dest);
            return Err(format!("Could not link image to page: {e}"));
        }
        if let Err(e) = tx.execute(
            "UPDATE books SET updated_at = ?1 WHERE id = ?2",
            params![now_unix_secs(), book_id],
        ) {
            let _ = fs::remove_file(&dest);
            return Err(format!("Could not update book: {e}"));
        }
        if let Err(e) = tx.commit() {
            let _ = fs::remove_file(&dest);
            return Err(format!("Could not finish saving image: {e}"));
        }
        if let Some(old) = old_image_file {
            self.remove_asset_file_best_effort(book_id, &old);
        }

        Ok(Page {
            id: page_id.to_owned(),
            position,
            text,
            text_align,
            font_size,
            layout,
            image_file: Some(new_filename),
            image_alt,
            image_fit,
            audio_file,
        })
    }

    pub fn remove_page_image(&self, book_id: &str, page_id: &str) -> Result<Page, String> {
        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin image removal: {e}"))?;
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
        let existing: Option<(i64, String, String, String, String, Option<String>, String, String, Option<String>)> = tx
            .query_row(
                "SELECT position, text, text_align, font_size, layout, image_file, image_alt, image_fit, audio_file
                 FROM pages WHERE book_id = ?1 AND page_uuid = ?2",
                params![book_id, page_id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                        row.get(8)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| format!("Could not read page: {e}"))?;
        let (position, text, text_align, font_size, layout, old_image_file, image_alt, image_fit, audio_file) =
            existing.ok_or_else(|| "Page not found.".to_string())?;

        tx.execute(
            "UPDATE pages SET image_file = NULL WHERE book_id = ?1 AND page_uuid = ?2",
            params![book_id, page_id],
        )
        .map_err(|e| format!("Could not remove page image: {e}"))?;
        tx.execute(
            "UPDATE books SET updated_at = ?1 WHERE id = ?2",
            params![now_unix_secs(), book_id],
        )
        .map_err(|e| format!("Could not update book: {e}"))?;
        tx.commit()
            .map_err(|e| format!("Could not finish removing image: {e}"))?;

        if let Some(old) = old_image_file {
            self.remove_asset_file_best_effort(book_id, &old);
        }

        Ok(Page {
            id: page_id.to_owned(),
            position,
            text,
            text_align,
            font_size,
            layout,
            image_file: None,
            image_alt,
            image_fit,
            audio_file,
        })
    }

    /// Returns `(mime_type, raw_bytes)` for a page's stored illustration, if any.
    pub fn read_page_image_bytes(
        &self,
        book_id: &str,
        page_id: &str,
    ) -> Result<Option<(String, Vec<u8>)>, String> {
        let conn = self.lock()?;
        let image_file: Option<String> = conn
            .query_row(
                "SELECT image_file FROM pages WHERE book_id = ?1 AND page_uuid = ?2",
                params![book_id, page_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("Could not read page image metadata: {e}"))?
            .flatten();
        drop(conn);
        self.read_asset_bytes(book_id, image_file)
    }

    /// Returns a `data:image/...;base64,...` URI safe to render under strict CSP `img-src 'self' data:`.
    pub fn read_page_image_data_uri(
        &self,
        book_id: &str,
        page_id: &str,
    ) -> Result<Option<String>, String> {
        let Some((mime, bytes)) = self.read_page_image_bytes(book_id, page_id)? else {
            return Ok(None);
        };
        Ok(Some(format!("data:{mime};base64,{}", BASE64.encode(bytes))))
    }

    pub fn set_page_audio(
        &self,
        book_id: &str,
        page_id: &str,
        source_path: &Path,
    ) -> Result<Page, String> {
        if !is_safe_id(book_id) || !is_safe_id(page_id) {
            return Err("Choose an existing book and page.".into());
        }
        let (bytes, ext) = read_validated_audio_file(source_path)?;
        self.store_page_audio(book_id, page_id, &bytes, ext)
    }

    pub fn set_page_audio_bytes(
        &self,
        book_id: &str,
        page_id: &str,
        bytes: &[u8],
    ) -> Result<Page, String> {
        if !is_safe_id(book_id) || !is_safe_id(page_id) {
            return Err("Choose an existing book and page.".into());
        }
        let (ext, _mime) = validate_audio_bytes(bytes)?;
        self.store_page_audio(book_id, page_id, bytes, ext)
    }

    fn store_page_audio(
        &self,
        book_id: &str,
        page_id: &str,
        bytes: &[u8],
        ext: &str,
    ) -> Result<Page, String> {
        let new_filename = format!("{page_id}-audio-{}.{}", uuid::Uuid::new_v4(), ext);
        let dir = self.book_assets_dir(book_id)?;
        let dest = dir.join(&new_filename);

        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin audio save: {e}"))?;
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
        let existing: Option<(i64, String, String, String, String, Option<String>, String, String, Option<String>)> = tx
            .query_row(
                "SELECT position, text, text_align, font_size, layout, image_file, image_alt, image_fit, audio_file
                 FROM pages WHERE book_id = ?1 AND page_uuid = ?2",
                params![book_id, page_id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                        row.get(8)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| format!("Could not read page: {e}"))?;
        let (position, text, text_align, font_size, layout, image_file, image_alt, image_fit, old_audio_file) =
            existing.ok_or_else(|| "Page not found.".to_string())?;

        write_file_atomic(&dest, bytes)?;

        if let Err(e) = tx.execute(
            "UPDATE pages SET audio_file = ?1 WHERE book_id = ?2 AND page_uuid = ?3",
            params![new_filename, book_id, page_id],
        ) {
            let _ = fs::remove_file(&dest);
            return Err(format!("Could not link audio to page: {e}"));
        }
        if let Err(e) = tx.execute(
            "UPDATE books SET updated_at = ?1 WHERE id = ?2",
            params![now_unix_secs(), book_id],
        ) {
            let _ = fs::remove_file(&dest);
            return Err(format!("Could not update book: {e}"));
        }
        if let Err(e) = tx.commit() {
            let _ = fs::remove_file(&dest);
            return Err(format!("Could not finish saving audio: {e}"));
        }
        if let Some(old) = old_audio_file {
            self.remove_asset_file_best_effort(book_id, &old);
        }

        Ok(Page {
            id: page_id.to_owned(),
            position,
            text,
            text_align,
            font_size,
            layout,
            image_file,
            image_alt,
            image_fit,
            audio_file: Some(new_filename),
        })
    }

    pub fn remove_page_audio(&self, book_id: &str, page_id: &str) -> Result<Page, String> {
        if !is_safe_id(book_id) || !is_safe_id(page_id) {
            return Err("Choose an existing book and page.".into());
        }
        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin audio removal: {e}"))?;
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
        let existing: Option<(i64, String, String, String, String, Option<String>, String, String, Option<String>)> = tx
            .query_row(
                "SELECT position, text, text_align, font_size, layout, image_file, image_alt, image_fit, audio_file
                 FROM pages WHERE book_id = ?1 AND page_uuid = ?2",
                params![book_id, page_id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                        row.get(8)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| format!("Could not read page: {e}"))?;
        let (position, text, text_align, font_size, layout, image_file, image_alt, image_fit, old_audio_file) =
            existing.ok_or_else(|| "Page not found.".to_string())?;

        tx.execute(
            "UPDATE pages SET audio_file = NULL WHERE book_id = ?1 AND page_uuid = ?2",
            params![book_id, page_id],
        )
        .map_err(|e| format!("Could not remove page audio: {e}"))?;
        tx.execute(
            "UPDATE books SET updated_at = ?1 WHERE id = ?2",
            params![now_unix_secs(), book_id],
        )
        .map_err(|e| format!("Could not update book: {e}"))?;
        tx.commit()
            .map_err(|e| format!("Could not finish removing audio: {e}"))?;

        if let Some(old) = old_audio_file {
            self.remove_asset_file_best_effort(book_id, &old);
        }

        Ok(Page {
            id: page_id.to_owned(),
            position,
            text,
            text_align,
            font_size,
            layout,
            image_file,
            image_alt,
            image_fit,
            audio_file: None,
        })
    }

    pub fn read_page_audio_bytes(
        &self,
        book_id: &str,
        page_id: &str,
    ) -> Result<Option<(String, Vec<u8>)>, String> {
        let conn = self.lock()?;
        let audio_file: Option<String> = conn
            .query_row(
                "SELECT audio_file FROM pages WHERE book_id = ?1 AND page_uuid = ?2",
                params![book_id, page_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("Could not read page audio metadata: {e}"))?
            .flatten();
        drop(conn);
        self.read_audio_asset_bytes(book_id, audio_file)
    }

    pub fn read_page_audio_data_uri(
        &self,
        book_id: &str,
        page_id: &str,
    ) -> Result<Option<String>, String> {
        let Some((mime, bytes)) = self.read_page_audio_bytes(book_id, page_id)? else {
            return Ok(None);
        };
        Ok(Some(format!("data:{mime};base64,{}", BASE64.encode(bytes))))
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
        drop(conn);
        if is_safe_id(id) {
            let _ = fs::remove_dir_all(self.assets_dir.join(id));
        }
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
            "INSERT INTO pages (page_uuid, book_id, position, text, text_align, font_size, layout, image_file, image_alt, image_fit, audio_file)
             VALUES (?1, ?2, ?3, '', 'left', 'md', 'art-top', NULL, '', 'contain', NULL)",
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
        let old_files: Option<(Option<String>, Option<String>)> = tx
            .query_row(
                "SELECT image_file, audio_file FROM pages WHERE book_id = ?1 AND page_uuid = ?2",
                params![book_id, page_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("Could not read page: {e}"))?;
        let (old_image_file, old_audio_file) = old_files.unwrap_or((None, None));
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
        if let Some(old) = old_image_file {
            self.remove_asset_file_best_effort(book_id, &old);
        }
        if let Some(old) = old_audio_file {
            self.remove_asset_file_best_effort(book_id, &old);
        }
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
        let normalized_color = validate_cover_color(&pub_data.cover_color)?;
        let cover_alt = pub_data.cover_alt.trim();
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
            "INSERT INTO books (id, title, author, age_band, page_count, trim, cover_color, cover_image, cover_alt, is_sample, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, ?8, 0, ?9, ?10)",
            params![
                book_id,
                pub_data.title.trim(),
                pub_data.author.trim(),
                pub_data.age_band,
                pub_data.pages.len() as i64,
                pub_data.trim,
                normalized_color,
                cover_alt,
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
                "INSERT INTO pages (page_uuid, book_id, position, text, text_align, font_size, layout, image_file, image_alt, image_fit, audio_file)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, ?8, ?9, NULL)",
                params![
                    page_uuid,
                    book_id,
                    (index + 1) as i64,
                    page.text,
                    page.text_align,
                    page.font_size,
                    page.layout,
                    page.image_alt.trim(),
                    page.image_fit,
                ],
            )
            .map_err(|e| format!("Could not import page: {e}"))?;
        }
        tx.commit()
            .map_err(|e| format!("Could not finish importing book: {e}"))?;
        drop(conn);
        self.get_book(&book_id)
    }

    pub(crate) fn import_archive_book(
        &self,
        import: &ArchiveBookImport,
    ) -> Result<BookWithPages, String> {
        let normalized_color = validate_cover_color(&import.cover_color)?;
        let cover_alt = import.cover_alt.trim();
        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin archive import: {e}"))?;

        let book_exists: bool = tx
            .query_row(
                "SELECT 1 FROM books WHERE id = ?1",
                params![import.id],
                |_| Ok(true),
            )
            .optional()
            .map_err(|e| format!("Could not check existing books: {e}"))?
            .unwrap_or(false);
        let book_collided = book_exists || !is_safe_id(&import.id);
        let assigned_book_id = if book_collided {
            uuid::Uuid::new_v4().to_string()
        } else {
            import.id.clone()
        };

        let book_dir = self.book_assets_dir(&assigned_book_id)?;
        let dir_existed_before = book_dir.exists();
        let mut written_files: Vec<PathBuf> = Vec::new();
        let cleanup_written = |files: &[PathBuf]| {
            for f in files {
                let _ = fs::remove_file(f);
            }
            if !dir_existed_before {
                let _ = fs::remove_dir(&book_dir);
            }
        };

        let cover_filename = if let Some((ext, bytes)) = &import.cover_image {
            let fname = format!("cover-{}.{}", uuid::Uuid::new_v4(), ext);
            let dest = book_dir.join(&fname);
            if let Err(e) = write_file_atomic(&dest, bytes) {
                cleanup_written(&written_files);
                return Err(e);
            }
            written_files.push(dest);
            Some(fname)
        } else {
            None
        };

        let now = now_unix_secs();
        let created_at = if import.created_at.trim().is_empty() {
            now.as_str()
        } else {
            import.created_at.as_str()
        };
        let updated_at = if import.updated_at.trim().is_empty() {
            now.as_str()
        } else {
            import.updated_at.as_str()
        };

        if let Err(e) = tx.execute(
            "INSERT INTO books (id, title, author, age_band, page_count, trim, cover_color, cover_image, cover_alt, is_sample, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10, ?11)",
            params![
                assigned_book_id,
                import.title.trim(),
                import.author.trim(),
                import.age_band,
                import.pages.len() as i64,
                import.trim,
                normalized_color,
                cover_filename,
                cover_alt,
                created_at,
                updated_at,
            ],
        ) {
            cleanup_written(&written_files);
            return Err(format!("Could not import book: {e}"));
        }

        for (index, page) in import.pages.iter().enumerate() {
            let page_exists: bool = match tx
                .query_row(
                    "SELECT 1 FROM pages WHERE page_uuid = ?1",
                    params![page.id],
                    |_| Ok(true),
                )
                .optional()
            {
                Ok(v) => v.unwrap_or(false),
                Err(e) => {
                    cleanup_written(&written_files);
                    return Err(format!("Could not check existing pages: {e}"));
                }
            };
            let assigned_page_id = if book_collided || page_exists || !is_safe_id(&page.id) {
                uuid::Uuid::new_v4().to_string()
            } else {
                page.id.clone()
            };

            let page_filename = if let Some((ext, bytes)) = &page.image {
                let fname = format!("{assigned_page_id}-{}.{}", uuid::Uuid::new_v4(), ext);
                let dest = book_dir.join(&fname);
                if let Err(e) = write_file_atomic(&dest, bytes) {
                    cleanup_written(&written_files);
                    return Err(e);
                }
                written_files.push(dest);
                Some(fname)
            } else {
                None
            };

            let audio_filename = if let Some((ext, bytes)) = &page.audio {
                let fname = format!("{assigned_page_id}-audio-{}.{}", uuid::Uuid::new_v4(), ext);
                let dest = book_dir.join(&fname);
                if let Err(e) = write_file_atomic(&dest, bytes) {
                    cleanup_written(&written_files);
                    return Err(e);
                }
                written_files.push(dest);
                Some(fname)
            } else {
                None
            };

            if let Err(e) = tx.execute(
                "INSERT INTO pages (page_uuid, book_id, position, text, text_align, font_size, layout, image_file, image_alt, image_fit, audio_file)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    assigned_page_id,
                    assigned_book_id,
                    (index + 1) as i64,
                    page.text,
                    page.text_align,
                    page.font_size,
                    page.layout,
                    page_filename,
                    page.image_alt.trim(),
                    page.image_fit,
                    audio_filename,
                ],
            ) {
                cleanup_written(&written_files);
                return Err(format!("Could not import page: {e}"));
            }
        }

        if let Err(e) = tx.commit() {
            cleanup_written(&written_files);
            return Err(format!("Could not finish importing archive: {e}"));
        }
        drop(conn);
        self.get_book(&assigned_book_id)
    }
}

fn table_columns(conn: &Connection, table: &str) -> Result<HashSet<String>, String> {
    let sql = format!("PRAGMA table_info({table})");
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| format!("Could not inspect database schema: {e}"))?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|e| format!("Could not read database schema: {e}"))?;
    rows.collect::<Result<HashSet<_>, _>>()
        .map_err(|e| format!("Could not read database schema: {e}"))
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
           cover_color TEXT NOT NULL DEFAULT '#8c3f1d',
           cover_image TEXT,
           cover_alt TEXT NOT NULL DEFAULT '',
           is_sample INTEGER NOT NULL DEFAULT 0,
           created_at TEXT NOT NULL,
           updated_at TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS pages (
           page_uuid TEXT PRIMARY KEY,
           book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
           position INTEGER NOT NULL,
           text TEXT NOT NULL,
           text_align TEXT NOT NULL DEFAULT 'left',
           font_size TEXT NOT NULL DEFAULT 'md',
           layout TEXT NOT NULL DEFAULT 'art-top',
           image_file TEXT,
           image_alt TEXT NOT NULL DEFAULT '',
           image_fit TEXT NOT NULL DEFAULT 'contain',
           audio_file TEXT,
           UNIQUE(book_id, position)
         );",
    )
    .map_err(|e| format!("Could not set up local database: {e}"))?;

    // Upgrade existing Release 1 databases in place without losing books.
    let book_cols = table_columns(conn, "books")?;
    let book_additions = [
        (
            "cover_color",
            "ALTER TABLE books ADD COLUMN cover_color TEXT NOT NULL DEFAULT '#8c3f1d'",
        ),
        ("cover_image", "ALTER TABLE books ADD COLUMN cover_image TEXT"),
        (
            "cover_alt",
            "ALTER TABLE books ADD COLUMN cover_alt TEXT NOT NULL DEFAULT ''",
        ),
    ];
    for (col, ddl) in book_additions {
        if !book_cols.contains(col) {
            conn.execute(ddl, [])
                .map_err(|e| format!("Could not upgrade books.{col}: {e}"))?;
        }
    }

    let page_cols = table_columns(conn, "pages")?;
    let page_additions = [
        (
            "text_align",
            "ALTER TABLE pages ADD COLUMN text_align TEXT NOT NULL DEFAULT 'left'",
        ),
        (
            "font_size",
            "ALTER TABLE pages ADD COLUMN font_size TEXT NOT NULL DEFAULT 'md'",
        ),
        ("image_file", "ALTER TABLE pages ADD COLUMN image_file TEXT"),
        (
            "image_alt",
            "ALTER TABLE pages ADD COLUMN image_alt TEXT NOT NULL DEFAULT ''",
        ),
        (
            "layout",
            "ALTER TABLE pages ADD COLUMN layout TEXT NOT NULL DEFAULT 'art-top'",
        ),
        (
            "image_fit",
            "ALTER TABLE pages ADD COLUMN image_fit TEXT NOT NULL DEFAULT 'contain'",
        ),
        ("audio_file", "ALTER TABLE pages ADD COLUMN audio_file TEXT"),
    ];
    for (col, ddl) in page_additions {
        if !page_cols.contains(col) {
            conn.execute(ddl, [])
                .map_err(|e| format!("Could not upgrade pages.{col}: {e}"))?;
        }
    }

    conn.execute_batch("PRAGMA user_version = 3;")
        .map_err(|e| format!("Could not record schema version: {e}"))?;
    Ok(())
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
        "INSERT INTO books (id, title, author, age_band, page_count, trim, cover_color, cover_image, cover_alt, is_sample, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, '', 1, ?8, ?9)",
        params![
            id,
            SAMPLE_TITLE,
            SAMPLE_AUTHOR,
            SAMPLE_AGE_BAND,
            SAMPLE_PAGES.len() as i64,
            TRIM_SQUARE_8X8,
            DEFAULT_COVER_COLOR,
            now,
            now,
        ],
    )
    .map_err(|e| format!("Could not seed sample book: {e}"))?;
    for (i, text) in SAMPLE_PAGES.iter().enumerate() {
        let page_uuid = uuid::Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO pages (page_uuid, book_id, position, text, text_align, font_size, layout, image_file, image_alt, image_fit, audio_file)
             VALUES (?1, ?2, ?3, ?4, 'left', 'md', 'art-top', NULL, '', 'contain', NULL)",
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
        written_pages: row.get("written_pages")?,
        trim: row.get("trim")?,
        cover_color: row.get("cover_color")?,
        cover_image: row.get("cover_image")?,
        cover_alt: row.get("cover_alt")?,
        is_sample: is_sample_int != 0,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn row_to_page(row: &rusqlite::Row<'_>) -> rusqlite::Result<Page> {
    Ok(Page {
        id: row.get("page_uuid")?,
        position: row.get("position")?,
        text: row.get("text")?,
        text_align: row.get("text_align")?,
        font_size: row.get("font_size")?,
        layout: row.get("layout")?,
        image_file: row.get("image_file")?,
        image_alt: row.get("image_alt")?,
        image_fit: row.get("image_fit")?,
        audio_file: row.get("audio_file")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{NewBookInput, TRIM_PORTRAIT_85X11};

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
            trim: TRIM_SQUARE_8X8.to_string(),
        }
    }

    fn tiny_png_bytes() -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([220, 120, 80, 255]));
        let mut cursor = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cursor, ImageFormat::Png)
            .unwrap();
        cursor.into_inner()
    }

    #[test]
    fn init_seeds_fictional_sample_once_and_never_reseeds_after_delete() {
        let (_dir, path) = temp_db();
        let db = Database::open(&path).expect("open");
        let books = db.list_books().expect("list");
        assert_eq!(books.len(), 1, "exactly one seeded book");
        assert_eq!(books[0].title, SAMPLE_TITLE);
        assert!(books[0].is_sample);
        assert_eq!(books[0].written_pages, SAMPLE_PAGES.len() as i64);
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
    fn migrates_legacy_pages_table_without_losing_books() {
        let (_dir, path) = temp_db();
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 CREATE TABLE books (
                   id TEXT PRIMARY KEY, title TEXT NOT NULL, author TEXT NOT NULL,
                   age_band TEXT NOT NULL, page_count INTEGER NOT NULL, trim TEXT NOT NULL,
                   is_sample INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
                 );
                 CREATE TABLE pages (
                   page_uuid TEXT PRIMARY KEY,
                   book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
                   position INTEGER NOT NULL, text TEXT NOT NULL,
                   UNIQUE(book_id, position)
                 );
                 INSERT INTO meta VALUES ('sample_seeded', '1');
                 INSERT INTO books VALUES ('b1', 'Old Book', 'Author', '4-7', 4, 'square-8x8', 0, '1', '1');
                 INSERT INTO pages VALUES ('p1', 'b1', 1, 'Hello');",
            )
            .unwrap();
        }
        let db = Database::open(&path).expect("migrate legacy db");
        let user_version: i64 = db
            .lock()
            .unwrap()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(user_version, 3);
        let book = db.get_book("b1").expect("old book preserved");
        assert_eq!(book.book.written_pages, 1);
        assert_eq!(book.book.cover_color, DEFAULT_COVER_COLOR);
        assert_eq!(book.book.cover_image, None);
        assert_eq!(book.book.cover_alt, "");
        assert_eq!(book.pages[0].text, "Hello");
        assert_eq!(book.pages[0].text_align, "left");
        assert_eq!(book.pages[0].font_size, "md");
        assert_eq!(book.pages[0].layout, "art-top");
        assert_eq!(book.pages[0].image_file, None);
        assert_eq!(book.pages[0].image_alt, "");
        assert_eq!(book.pages[0].image_fit, "contain");
        assert_eq!(book.pages[0].audio_file, None);
    }

    #[test]
    fn migrates_v1_schema_to_v2_with_default_image_fit() {
        let (_dir, path) = temp_db();
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 CREATE TABLE books (
                   id TEXT PRIMARY KEY, title TEXT NOT NULL, author TEXT NOT NULL,
                   age_band TEXT NOT NULL, page_count INTEGER NOT NULL, trim TEXT NOT NULL,
                   cover_color TEXT NOT NULL DEFAULT '#8c3f1d',
                   cover_image TEXT,
                   cover_alt TEXT NOT NULL DEFAULT '',
                   is_sample INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
                 );
                 CREATE TABLE pages (
                   page_uuid TEXT PRIMARY KEY,
                   book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
                   position INTEGER NOT NULL, text TEXT NOT NULL,
                   text_align TEXT NOT NULL DEFAULT 'left',
                   font_size TEXT NOT NULL DEFAULT 'md',
                   layout TEXT NOT NULL DEFAULT 'art-top',
                   image_file TEXT,
                   image_alt TEXT NOT NULL DEFAULT '',
                   UNIQUE(book_id, position)
                 );
                 PRAGMA user_version = 1;
                 INSERT INTO meta VALUES ('sample_seeded', '1');
                 INSERT INTO books VALUES ('v1b', 'V1 Book', 'Author', '4-7', 4, 'square-8x8', '#2a5c4f', NULL, '', 0, '1', '1');
                 INSERT INTO pages VALUES ('v1p', 'v1b', 1, 'Hello v1', 'left', 'md', 'art-top', NULL, '');",
            )
            .unwrap();
        }
        let db = Database::open(&path).expect("migrate v1 db to v2");
        let user_version: i64 = db
            .lock()
            .unwrap()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(user_version, 3);
        let book = db.get_book("v1b").expect("v1 book preserved");
        assert_eq!(book.pages[0].text, "Hello v1");
        assert_eq!(book.pages[0].image_fit, "contain");
        assert_eq!(book.pages[0].audio_file, None);
    }

    #[test]
    fn migrates_v2_schema_to_v3_and_validates_page_audio() {
        let (dir, path) = temp_db();
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 CREATE TABLE books (
                   id TEXT PRIMARY KEY, title TEXT NOT NULL, author TEXT NOT NULL,
                   age_band TEXT NOT NULL, page_count INTEGER NOT NULL, trim TEXT NOT NULL,
                   cover_color TEXT NOT NULL DEFAULT '#8c3f1d',
                   cover_image TEXT,
                   cover_alt TEXT NOT NULL DEFAULT '',
                   is_sample INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
                 );
                 CREATE TABLE pages (
                   page_uuid TEXT PRIMARY KEY,
                   book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
                   position INTEGER NOT NULL, text TEXT NOT NULL,
                   text_align TEXT NOT NULL DEFAULT 'left',
                   font_size TEXT NOT NULL DEFAULT 'md',
                   layout TEXT NOT NULL DEFAULT 'art-top',
                   image_file TEXT,
                   image_alt TEXT NOT NULL DEFAULT '',
                   image_fit TEXT NOT NULL DEFAULT 'contain',
                   UNIQUE(book_id, position)
                 );
                 PRAGMA user_version = 2;
                 INSERT INTO meta VALUES ('sample_seeded', '1');
                 INSERT INTO books VALUES ('v2b', 'V2 Book', 'Author', '4-7', 4, 'square-8x8', '#2a5c4f', NULL, '', 0, '1', '1');
                 INSERT INTO books VALUES ('samp', 'Sample', 'Author', '4-7', 4, 'square-8x8', '#2a5c4f', NULL, '', 1, '1', '1');
                 INSERT INTO pages VALUES ('v2p', 'v2b', 1, 'Hello v2', 'left', 'md', 'art-top', NULL, '', 'contain');
                 INSERT INTO pages VALUES ('sp1', 'samp', 1, 'Read only', 'left', 'md', 'art-top', NULL, '', 'contain');",
            )
            .unwrap();
        }
        let db = Database::open(&path).expect("migrate v2 to v3");
        let uv: i64 = db
            .lock()
            .unwrap()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(uv, 3);
        assert_eq!(db.get_book("v2b").unwrap().pages[0].audio_file, None);

        // Reject fake HTML/SVG and sample book writes.
        assert!(db.set_page_audio_bytes("v2b", "v2p", b"<svg></svg>").is_err());
        let wav = b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00".to_vec();
        assert!(db.set_page_audio_bytes("samp", "sp1", &wav).unwrap_err().contains("read-only"));

        // Save via file path (WAV), read data URI, replace via bytes (WebM), then remove.
        let wav_path = dir.path().join("narration.wav");
        fs::write(&wav_path, &wav).unwrap();
        let saved = db.set_page_audio("v2b", "v2p", &wav_path).unwrap();
        assert!(saved.audio_file.as_deref().unwrap().ends_with(".wav"));
        let uri = db.read_page_audio_data_uri("v2b", "v2p").unwrap().unwrap();
        assert!(uri.starts_with("data:audio/wav;base64,"));

        let webm = vec![0x1A, 0x45, 0xDF, 0xA3, 0x01, 0x02, 0x03, 0x04];
        let replaced = db.set_page_audio_bytes("v2b", "v2p", &webm).unwrap();
        assert!(replaced.audio_file.as_deref().unwrap().ends_with(".webm"));
        let uri2 = db.read_page_audio_data_uri("v2b", "v2p").unwrap().unwrap();
        assert!(uri2.starts_with("data:audio/webm;base64,"));

        let removed = db.remove_page_audio("v2b", "v2p").unwrap();
        assert!(removed.audio_file.is_none());
        assert!(db.read_page_audio_data_uri("v2b", "v2p").unwrap().is_none());
    }

    #[test]
    fn create_and_get_roundtrip_with_empty_pages_and_uuids() {
        let (_dir, path) = temp_db();
        let db = Database::open(&path).expect("open");
        let created = db.create_book(&sample_input()).expect("create");
        assert_eq!(created.book.trim, TRIM_SQUARE_8X8);
        assert_eq!(created.book.written_pages, 0);
        assert!(!created.book.is_sample);
        assert_eq!(created.pages.len(), 6);
        assert!(created.pages.iter().all(|p| p.text.is_empty()));
        assert!(created.pages.iter().all(|p| uuid::Uuid::parse_str(&p.id).is_ok()));
        let fetched = db.get_book(&created.book.id).expect("get");
        assert_eq!(fetched, created);
    }

    #[test]
    fn saves_formatting_and_reopens_without_touching_another_book_or_sample() {
        let (_dir, path) = temp_db();
        let db = Database::open(&path).unwrap();
        let sample = db.list_books().unwrap().remove(0);
        let sample_full = db.get_book(&sample.id).unwrap();
        let first = db.create_book(&sample_input()).unwrap();
        let second = db.create_book(&sample_input()).unwrap();
        let text = "# Night Sky\nThe **moon** was *bright*.";
        let saved = db
            .save_page(&SavePageInput {
                id: first.book.id.clone(),
                page_id: first.pages[1].id.clone(),
                original_text: first.pages[1].text.clone(),
                text: text.to_string(),
                text_align: "center".to_string(),
                font_size: "lg".to_string(),
                layout: "side-by-side".to_string(),
                image_alt: "A bright moon over calm water".to_string(),
                image_fit: "cover".to_string(),
            })
            .unwrap();
        assert_eq!(saved.text, text);
        assert_eq!(saved.text_align, "center");
        assert_eq!(saved.font_size, "lg");
        assert_eq!(saved.layout, "side-by-side");
        assert_eq!(saved.image_alt, "A bright moon over calm water");
        assert_eq!(saved.image_fit, "cover");
        let reopened = db.get_book(&first.book.id).unwrap();
        assert_eq!(reopened.book.written_pages, 1);
        assert_eq!(reopened.pages[0], first.pages[0]);
        assert_eq!(reopened.pages[1], saved);
        assert_eq!(db.get_book(&second.book.id).unwrap().pages, second.pages);

        let err = db
            .save_page_text(&sample.id, &sample_full.pages[0].id, SAMPLE_PAGES[0], text)
            .unwrap_err();
        assert!(err.contains("read-only"));
    }

    #[test]
    fn stores_validates_reads_and_removes_page_images() {
        let (dir, path) = temp_db();
        let db = Database::open(&path).unwrap();
        let book = db.create_book(&sample_input()).unwrap();
        let id = &book.book.id;
        let page_id = &book.pages[0].id;

        // Reject SVG/markup disguised as image.
        let svg_path = dir.path().join("bad.svg");
        fs::write(&svg_path, b"<svg xmlns='http://www.w3.org/2000/svg'></svg>").unwrap();
        assert!(db.set_page_image(id, page_id, &svg_path).is_err());

        // Accept valid PNG.
        let png_path = dir.path().join("good.png");
        fs::write(&png_path, tiny_png_bytes()).unwrap();
        let updated = db.set_page_image(id, page_id, &png_path).unwrap();
        assert!(updated.image_file.as_deref().unwrap().ends_with(".png"));

        let data_uri = db.read_page_image_data_uri(id, page_id).unwrap().unwrap();
        assert!(data_uri.starts_with("data:image/png;base64,"));

        let removed = db.remove_page_image(id, page_id).unwrap();
        assert!(removed.image_file.is_none());
        assert!(db.read_page_image_data_uri(id, page_id).unwrap().is_none());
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
        assert!(db.save_page_text(id, page_id, "", "  ").unwrap_err().contains("empty"));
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

        let after_add = db.add_page(id).unwrap();
        assert_eq!(after_add.book.page_count, 5);
        assert_eq!(after_add.pages.len(), 5);
        let p5 = after_add.pages[4].id.clone();
        assert_eq!(after_add.pages[4].position, 5);

        let after_move = db.reorder_page(id, &p1, "down").unwrap();
        assert_eq!(after_move.pages[0].id, p2);
        assert_eq!(after_move.pages[0].text, "Second");
        assert_eq!(after_move.pages[1].id, p1);
        assert_eq!(after_move.pages[1].text, "First");

        let after_del = db.delete_page(id, &p5).unwrap();
        assert_eq!(after_del.book.page_count, 4);
        assert_eq!(after_del.pages.len(), 4);
        assert!(db.delete_page(id, &p1).unwrap_err().contains("at least 4"));
    }

    #[test]
    fn updates_book_settings_and_manages_cover_images() {
        let (dir, path) = temp_db();
        let db = Database::open(&path).unwrap();
        let sample = db.list_books().unwrap().remove(0);
        let created = db.create_book(&sample_input()).unwrap();
        let id = &created.book.id;

        // Sample book is read-only for update_book, set_cover_image, remove_cover_image.
        let sample_err = db
            .update_book(&UpdateBookInput {
                id: sample.id.clone(),
                title: "Edited".into(),
                author: "Someone".into(),
                age_band: "4-7".into(),
                trim: TRIM_SQUARE_8X8.into(),
                cover_color: "#2a5c4f".into(),
                cover_alt: "".into(),
            })
            .unwrap_err();
        assert!(sample_err.contains("read-only"));

        let png_path = dir.path().join("cover.png");
        fs::write(&png_path, tiny_png_bytes()).unwrap();
        assert!(db
            .set_cover_image(&sample.id, &png_path)
            .unwrap_err()
            .contains("read-only"));
        assert!(db
            .remove_cover_image(&sample.id)
            .unwrap_err()
            .contains("read-only"));

        // Invalid color and markup rejected.
        assert!(db
            .update_book(&UpdateBookInput {
                id: id.clone(),
                title: "New Title".into(),
                author: "New Author".into(),
                age_band: "8-12".into(),
                trim: TRIM_SQUARE_8X8.into(),
                cover_color: "red".into(),
                cover_alt: "Cover".into(),
            })
            .unwrap_err()
            .contains("#RRGGBB"));
        assert!(db
            .update_book(&UpdateBookInput {
                id: id.clone(),
                title: "New Title".into(),
                author: "New Author".into(),
                age_band: "8-12".into(),
                trim: TRIM_SQUARE_8X8.into(),
                cover_color: "#2A5C4F".into(),
                cover_alt: "<script>alert(1)</script>".into(),
            })
            .is_err());

        // Valid update normalizes color to lowercase and persists trim.
        let updated = db
            .update_book(&UpdateBookInput {
                id: id.clone(),
                title: "  Starlight Boat  ".into(),
                author: "  Jordan  ".into(),
                age_band: "8-12".into(),
                trim: TRIM_PORTRAIT_85X11.into(),
                cover_color: "#2A5C4F".into(),
                cover_alt: "  A boat under stars  ".into(),
            })
            .unwrap();
        assert_eq!(updated.title, "Starlight Boat");
        assert_eq!(updated.author, "Jordan");
        assert_eq!(updated.age_band, "8-12");
        assert_eq!(updated.trim, TRIM_PORTRAIT_85X11);
        assert_eq!(updated.cover_color, "#2a5c4f");
        assert_eq!(updated.cover_alt, "A boat under stars");

        // Cover image SVG rejected, valid PNG accepted, read, and removed.
        let svg_path = dir.path().join("cover.svg");
        fs::write(&svg_path, b"<svg xmlns='http://www.w3.org/2000/svg'></svg>").unwrap();
        assert!(db.set_cover_image(id, &svg_path).is_err());

        let with_cover = db.set_cover_image(id, &png_path).unwrap();
        assert!(with_cover
            .cover_image
            .as_deref()
            .unwrap()
            .starts_with("cover-"));
        assert!(with_cover
            .cover_image
            .as_deref()
            .unwrap()
            .ends_with(".png"));

        let (mime, bytes) = db.read_cover_image_bytes(id).unwrap().unwrap();
        assert_eq!(mime, "image/png");
        assert!(!bytes.is_empty());
        let uri = db.read_cover_image_data_uri(id).unwrap().unwrap();
        assert!(uri.starts_with("data:image/png;base64,"));

        let removed = db.remove_cover_image(id).unwrap();
        assert!(removed.cover_image.is_none());
        assert!(db.read_cover_image_bytes(id).unwrap().is_none());
        assert!(db.read_cover_image_data_uri(id).unwrap().is_none());
    }
}
