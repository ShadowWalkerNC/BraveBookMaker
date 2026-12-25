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
    AGE_BANDS, Book, BookWithPages, DEFAULT_COVER_COLOR, MAX_READER_INK_BYTES, NewBookInput,
    PAGE_COUNT_MAX, PAGE_COUNT_MIN, Page, READER_NOTE_MAX_CHARS, ReaderPageState, SavePageInput,
    TRIM_SQUARE_8X8, UpdateBookInput, validate_caption, validate_cover_color,
    validate_formatting, validate_image_fit, validate_input, validate_layout,
    validate_update_book,
};

pub const DB_FILE_NAME: &str = "pagemaster.db";
pub const CURRENT_SCHEMA_VERSION: i64 = 4;
const META_SAMPLE_SEEDED: &str = "sample_seeded";
pub(crate) const MAX_PAGE_TEXT_BYTES: usize = 32 * 1024;
pub(crate) const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
pub(crate) const MAX_AUDIO_BYTES: u64 = 15 * 1024 * 1024;

const BOOK_SELECT_SQL: &str = "SELECT b.id, b.title, b.author, b.age_band, b.page_count, b.trim,
        b.cover_color, b.cover_image, b.cover_alt, b.dedication, b.credits,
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

pub(crate) fn read_validated_image_file(source_path: &Path) -> Result<(Vec<u8>, &'static str), String> {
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
    pub caption: String,
    pub image_fit: String,
    pub image: Option<(String, Vec<u8>)>,
    pub audio: Option<(String, Vec<u8>)>,
}

pub(crate) struct ArchiveReaderStateImport {
    pub page_key: String,
    pub note_text: String,
    pub ink_json: String,
}

pub(crate) struct ArchiveBundleSidecar {
    pub default_rights: String,
    pub content_notice: String,
    pub page_scene_notes: Vec<String>,
    pub bundle_sha256: String,
    pub commit_token: String,
}

pub(crate) struct ArchiveBookImport {
    pub id: String,
    pub title: String,
    pub author: String,
    pub age_band: String,
    pub trim: String,
    pub cover_color: String,
    pub cover_alt: String,
    pub dedication: String,
    pub credits: String,
    pub created_at: String,
    pub updated_at: String,
    pub cover_image: Option<(String, Vec<u8>)>,
    pub pages: Vec<ArchivePageImport>,
    pub reader_state: Vec<ArchiveReaderStateImport>,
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

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub(crate) struct ArtworkAssignment {
    pub sha256: String,
    pub label: String,
    pub role: String,
    pub source_note: String,
    pub provenance: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub(crate) struct ArtworkTarget {
    pub book_id: String,
    pub page_id: Option<String>,
    pub revision: String,
    pub current_image: Option<String>,
    pub assignment: Option<ArtworkAssignment>,
}

fn review_artwork_schema(tx: &rusqlite::Transaction<'_>) -> Result<(),String>{
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS review_artwork_assignments (
            book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
            target_key TEXT NOT NULL, filename TEXT NOT NULL,
            sha256 TEXT NOT NULL CHECK(length(sha256)=64), label TEXT NOT NULL,
            role TEXT NOT NULL, source_note TEXT NOT NULL,
            provenance TEXT NOT NULL CHECK(provenance='unverified/private'),
            PRIMARY KEY(book_id,target_key)
         );
         CREATE TRIGGER IF NOT EXISTS review_cover_changed AFTER UPDATE OF cover_image ON books
           WHEN OLD.cover_image IS NOT NEW.cover_image BEGIN
             DELETE FROM review_artwork_assignments WHERE book_id=NEW.id AND target_key='cover';
           END;
         CREATE TRIGGER IF NOT EXISTS review_page_art_changed AFTER UPDATE OF image_file ON pages
           WHEN OLD.image_file IS NOT NEW.image_file BEGIN
             DELETE FROM review_artwork_assignments WHERE book_id=NEW.book_id AND target_key=NEW.page_uuid;
           END;
         CREATE TRIGGER IF NOT EXISTS review_page_removed AFTER DELETE ON pages BEGIN
             DELETE FROM review_artwork_assignments WHERE book_id=OLD.book_id AND target_key=OLD.page_uuid;
           END;"
    ).map_err(|_|"Cannot initialize review artwork provenance".into())
}

pub(crate) const SCENE_REFERENCE_ROLES: [&str;4]=["character","avatar","scenery","scene"];

#[derive(Debug,Clone,serde::Serialize,serde::Deserialize,PartialEq)]
pub(crate) struct SceneReference {
    pub asset_id:String,
    pub sha256:String,
    pub role:String,
    pub label:String,
    pub source_note:String,
    pub provenance:String,
}

#[derive(Debug,Clone,serde::Serialize,serde::Deserialize,PartialEq)]
pub(crate) struct SceneReferenceBoard {
    pub target:ArtworkTarget,
    pub revision:String,
    pub slots:Vec<SceneReference>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct NarrationMetaWrite<'a> {
    pub source_kind: &'a str,
    pub voice_name: &'a str,
    pub speech_rate: i32,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct PageNarrationStatus {
    pub page_id: String,
    pub position: i64,
    pub has_audio: bool,
    pub source_kind: String,
    pub voice_name: String,
    pub speech_rate: i32,
    pub is_stale: bool,
    pub freshness: String,
}

fn studio_sidecar_schema(tx: &rusqlite::Transaction<'_>) -> Result<(), String> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS book_studio_config (
            book_id TEXT PRIMARY KEY REFERENCES books(id) ON DELETE CASCADE,
            enabled INTEGER NOT NULL DEFAULT 0,
            provider TEXT NOT NULL DEFAULT 'disabled',
            model TEXT NOT NULL DEFAULT '',
            character_sheet TEXT NOT NULL DEFAULT '',
            default_rights TEXT NOT NULL DEFAULT 'unverified-private',
            content_notice TEXT NOT NULL DEFAULT '',
            updated_at TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS page_scene_prompts (
            book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
            target_key TEXT NOT NULL,
            prompt_text TEXT NOT NULL DEFAULT '',
            updated_at TEXT NOT NULL,
            PRIMARY KEY (book_id, target_key)
         );
         CREATE TRIGGER IF NOT EXISTS studio_prompt_page_removed AFTER DELETE ON pages BEGIN
            DELETE FROM page_scene_prompts WHERE book_id = OLD.book_id AND target_key = 'page:' || OLD.page_uuid;
         END;
         CREATE TABLE IF NOT EXISTS page_narration_meta (
            book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
            page_uuid TEXT NOT NULL,
            audio_file TEXT NOT NULL,
            text_sha256 TEXT NOT NULL,
            source_kind TEXT NOT NULL,
            voice_name TEXT NOT NULL DEFAULT '',
            speech_rate INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            PRIMARY KEY (book_id, page_uuid)
         );
         CREATE TRIGGER IF NOT EXISTS narration_meta_page_removed AFTER DELETE ON pages BEGIN
            DELETE FROM page_narration_meta WHERE book_id = OLD.book_id AND page_uuid = OLD.page_uuid;
         END;
         CREATE TABLE IF NOT EXISTS bundle_import_ledger (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
            bundle_sha256 TEXT NOT NULL,
            commit_token TEXT NOT NULL UNIQUE,
            imported_at TEXT NOT NULL
         );",
    )
    .map_err(|e| format!("Could not initialize studio metadata storage: {e}"))
}

fn table_exists(conn: &Connection, name: &str) -> Result<bool, String> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        params![name],
        |row| row.get(0),
    )
    .map_err(|e| format!("Could not inspect database table {name}: {e}"))
}

fn scene_target_key(page_id:Option<&str>)->String{
    match page_id{Some(id)=>format!("page:{}",id),None=>"cover:".into()}
}

fn review_reference_schema(tx:&rusqlite::Transaction<'_>)->Result<(),String>{
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS review_scene_references(
            book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
            target_key TEXT NOT NULL, role TEXT NOT NULL CHECK(role IN ('character','avatar','scenery','scene')),
            asset_id TEXT NOT NULL CHECK(length(asset_id)=68),
            sha256 TEXT NOT NULL CHECK(length(sha256)=64),
            label TEXT NOT NULL, source_note TEXT NOT NULL,
            provenance TEXT NOT NULL CHECK(provenance='unverified/private'),
            PRIMARY KEY(book_id,target_key,role)
        );
        CREATE TRIGGER IF NOT EXISTS review_scene_page_removed AFTER DELETE ON pages BEGIN
          DELETE FROM review_scene_references WHERE book_id=OLD.book_id AND target_key='page:' || OLD.page_uuid;
        END;"
    ).map_err(|_|"Cannot initialize review scene reference storage".into())
}

impl Database {
    /// Open the database, apply pragmas, run migrations once, and seed the
    /// fictional sample book exactly once (tracked in `meta`).
    pub fn open(path: &Path) -> Result<Self, String> {
        Self::open_with_sample(path,true)
    }
    pub(crate) fn open_empty_review(path: &Path) -> Result<Self,String>{
        Self::open_with_sample(path,false)
    }
    fn open_with_sample(path: &Path, seed: bool) -> Result<Self,String>{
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
        migrate(&mut conn)?;
        if seed { seed_sample_once(&mut conn)?; }
        else {
            conn.execute("INSERT OR IGNORE INTO meta(key,value) VALUES (?1,'1')",params![META_SAMPLE_SEEDED]).map_err(|_|"Could not mark empty review library")?;
        }
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            assets_dir,
        })
    }

    pub(crate) fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, String> {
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
                "SELECT page_uuid, position, text, text_align, font_size, layout, image_file, image_alt, caption, image_fit, audio_file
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

    fn artwork_target_in(conn:&Connection,book_id:&str,page_id:Option<&str>)->Result<ArtworkTarget,String>{
        if !is_safe_id(book_id) || page_id.is_some_and(|id|!is_safe_id(id)){return Err("Choose an existing book or page.".into());}
        let book=Self::fetch_book(conn,book_id)?;
        if book.is_sample {return Err("The sample book is read-only.".into());}
        let page:Option<Page>=match page_id{
            None=>None,
            Some(id)=>Some(conn.query_row(
                "SELECT page_uuid,position,text,text_align,font_size,layout,image_file,image_alt,caption,image_fit,audio_file FROM pages WHERE book_id=?1 AND page_uuid=?2",
                params![book_id,id],row_to_page
            ).optional().map_err(|_|"Cannot read artwork target page")?.ok_or("Page not found in selected book.")?)
        };
        let current_image=match &page{Some(p)=>p.image_file.clone(),None=>book.cover_image.clone()};
        let revision=crate::studio::sha256_hex(&serde_json::to_vec(&(&book,&page)).map_err(|_|"Could not verify artwork target")?);
        let exists:bool=conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='review_artwork_assignments')",[],|row|row.get(0)).map_err(|_|"Cannot inspect artwork provenance")?;
        let assignment=if exists {
            conn.query_row("SELECT sha256,label,role,source_note,provenance FROM review_artwork_assignments WHERE book_id=?1 AND target_key=?2 AND filename=?3",
                params![book_id,page_id.unwrap_or("cover"),current_image],
                |r|Ok(ArtworkAssignment{sha256:r.get(0)?,label:r.get(1)?,role:r.get(2)?,source_note:r.get(3)?,provenance:r.get(4)?})
            ).optional().map_err(|_|"Cannot read artwork provenance")?
        }else{None};
        Ok(ArtworkTarget{book_id:book_id.into(),page_id:page_id.map(str::to_string),revision,current_image,assignment})
    }

    pub(crate) fn review_artwork_target(&self,book_id:&str,page_id:Option<&str>)->Result<ArtworkTarget,String>{
        if page_id==Some("cover"){return Err("This imported page ID is reserved by the legacy gallery assignment. Use safe direct illustration import instead.".into());}
        let conn=self.lock()?;
        Self::artwork_target_in(&conn,book_id,page_id)
    }

    pub(crate) fn assign_review_artwork(&self,expected:&ArtworkTarget,replace:bool,record:&crate::asset_library::AssetRecord,bytes:&[u8])->Result<ArtworkTarget,String>{
        if expected.page_id.as_deref()==Some("cover"){return Err("This imported page ID is reserved by the legacy gallery assignment. Use safe direct illustration import instead.".into());}
        let hash=crate::studio::sha256_hex(bytes);
        if record.sha256!=hash || record.id!=format!("ast_{}",hash) || record.bytes_len!=bytes.len() ||
            record.provenance!="unverified/private" || !crate::asset_library::ASSET_ROLES.contains(&record.role.as_str()) ||
            record.label.trim().is_empty() || record.label.chars().count()>crate::asset_library::LABEL_MAX || record.metadata.len()>crate::asset_library::META_MAX {
            return Err("Artwork identity or provenance is invalid.".into());
        }
        let ext=match crate::asset_library::validate_asset_bytes(bytes)?{"jpeg"=>"jpg",other=>other};
        let mut conn=self.lock()?;
        let tx=conn.transaction().map_err(|_|"Cannot begin artwork assignment")?;
        let current=Self::artwork_target_in(&tx,&expected.book_id,expected.page_id.as_deref())?;
        if current.revision!=expected.revision || current.current_image!=expected.current_image || current.assignment!=expected.assignment {
            return Err("Book or page changed. Refresh the target before assigning artwork.".into());
        }
        if current.current_image.is_some() && !replace {return Err("Confirm replacement of existing artwork first.".into());}
        let book_id=&current.book_id;
        let key=current.page_id.as_deref().unwrap_or("cover");
        let filename=format!("{}-{}.{}",key,uuid::Uuid::new_v4(),ext);
        let dir=self.book_assets_dir(book_id)?;
        crate::reject_reparse_or_file_chain(&dir,"Review artwork destination")?;
        let dest=dir.join(&filename);
        if dest.exists(){return Err("Artwork destination collision".into());}
        review_artwork_schema(&tx)?;
        write_file_atomic(&dest,bytes)?;
        let result=(||->Result<(),String>{
            if let Some(id)=current.page_id.as_deref(){
                let changed=tx.execute("UPDATE pages SET image_file=?1 WHERE book_id=?2 AND page_uuid=?3",params![filename,book_id,id]).map_err(|_|"Cannot assign page artwork")?;
                if changed!=1{return Err("Page disappeared".into());}
                tx.execute("UPDATE books SET updated_at=?1 WHERE id=?2",params![now_unix_secs(),book_id]).map_err(|_|"Cannot update book")?;
            }else{
                let changed=tx.execute("UPDATE books SET cover_image=?1,updated_at=?2 WHERE id=?3",params![filename,now_unix_secs(),book_id]).map_err(|_|"Cannot assign cover artwork")?;
                if changed!=1{return Err("Book disappeared".into());}
            }
            tx.execute("INSERT INTO review_artwork_assignments(book_id,target_key,filename,sha256,label,role,source_note,provenance) VALUES(?1,?2,?3,?4,?5,?6,?7,'unverified/private') ON CONFLICT(book_id,target_key) DO UPDATE SET filename=excluded.filename,sha256=excluded.sha256,label=excluded.label,role=excluded.role,source_note=excluded.source_note,provenance=excluded.provenance",
                params![book_id,key,filename,hash,record.label,record.role,record.metadata]).map_err(|_|"Cannot preserve artwork provenance")?;
            Ok(())
        })();
        if let Err(e)=result{let _=fs::remove_file(&dest);return Err(e);}
        if tx.commit().is_err(){let _=fs::remove_file(&dest);return Err("Could not commit artwork assignment".into());}
        if let Some(old)=current.current_image.as_deref(){self.remove_asset_file_best_effort(book_id,old);}
        Self::artwork_target_in(&conn,book_id,current.page_id.as_deref())
    }

    fn scene_board_in(conn:&Connection,book_id:&str,page_id:Option<&str>)->Result<SceneReferenceBoard,String>{
        let target=Self::artwork_target_in(conn,book_id,page_id)?;
        let exists:bool=conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='review_scene_references')",[],|r|r.get(0)).map_err(|_|"Cannot inspect scene references")?;
        let mut slots=Vec::new();
        if exists{
            let mut stmt=conn.prepare("SELECT asset_id,sha256,role,label,source_note,provenance FROM review_scene_references WHERE book_id=?1 AND target_key=?2 ORDER BY role LIMIT 5").map_err(|_|"Cannot read scene references")?;
            slots=stmt.query_map(params![book_id,scene_target_key(page_id)],|r|Ok(SceneReference{asset_id:r.get(0)?,sha256:r.get(1)?,role:r.get(2)?,label:r.get(3)?,source_note:r.get(4)?,provenance:r.get(5)?}))
                .map_err(|_|"Cannot retrieve scene references")?.collect::<rusqlite::Result<Vec<_>>>().map_err(|_|"Invalid stored scene reference")?;
            if slots.len()>SCENE_REFERENCE_ROLES.len(){return Err("Scene reference count is invalid".into());}
            for slot in &slots{
                if !SCENE_REFERENCE_ROLES.contains(&slot.role.as_str()) || slot.provenance!="unverified/private" ||
                    slot.sha256.len()!=64 || !slot.sha256.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)) ||
                    slot.asset_id!=format!("ast_{}",slot.sha256) || slot.label.trim().is_empty() ||
                    slot.label.chars().count()>crate::asset_library::LABEL_MAX || slot.source_note.len()>crate::asset_library::META_MAX{
                    return Err("Stored scene reference identity is invalid".into());
                }
            }
        }
        let revision=crate::studio::sha256_hex(&serde_json::to_vec(&(&target,&slots)).map_err(|_|"Cannot verify scene reference revision")?);
        Ok(SceneReferenceBoard{target,revision,slots})
    }

    pub(crate) fn review_scene_reference_board(&self,book_id:&str,page_id:Option<&str>)->Result<SceneReferenceBoard,String>{
        let conn=self.lock()?;
        Self::scene_board_in(&conn,book_id,page_id)
    }

    pub(crate) fn save_review_scene_reference(&self,expected:&SceneReferenceBoard,record:&crate::asset_library::AssetRecord,bytes:&[u8],replace:bool)->Result<SceneReferenceBoard,String>{
        if !SCENE_REFERENCE_ROLES.contains(&record.role.as_str()) {return Err("Choose a character, avatar, scenery or scene reference asset.".into());}
        let hash=crate::studio::sha256_hex(bytes);
        if record.id!=format!("ast_{}",hash) || record.sha256!=hash || record.bytes_len!=bytes.len() ||
           record.provenance!="unverified/private" || record.label.trim().is_empty() ||
           record.label.chars().count()>crate::asset_library::LABEL_MAX || record.metadata.len()>crate::asset_library::META_MAX{
            return Err("Invalid scene reference identity or provenance".into());
        }
        crate::asset_library::validate_asset_bytes(bytes)?;
        let mut conn=self.lock()?;
        let tx=conn.transaction().map_err(|_|"Cannot begin scene reference save")?;
        let current=Self::scene_board_in(&tx,&expected.target.book_id,expected.target.page_id.as_deref())?;
        if &current!=expected{return Err("Scene reference target or board changed. Refresh before saving.".into());}
        if let Some(slot)=current.slots.iter().find(|s|s.role==record.role){
            if slot.asset_id==record.id{return Ok(current);}
            if !replace{return Err("Confirm replacement of the existing reference first.".into());}
        }
        review_reference_schema(&tx)?;
        tx.execute(
          "INSERT INTO review_scene_references(book_id,target_key,role,asset_id,sha256,label,source_note,provenance) VALUES(?1,?2,?3,?4,?5,?6,?7,'unverified/private')
           ON CONFLICT(book_id,target_key,role) DO UPDATE SET asset_id=excluded.asset_id,sha256=excluded.sha256,label=excluded.label,source_note=excluded.source_note,provenance=excluded.provenance",
          params![current.target.book_id,scene_target_key(current.target.page_id.as_deref()),record.role,record.id,hash,record.label,record.metadata]
        ).map_err(|_|"Cannot save reference")?;
        tx.commit().map_err(|_|"Cannot commit reference")?;
        Self::scene_board_in(&conn,&current.target.book_id,current.target.page_id.as_deref())
    }

    pub(crate) fn remove_review_scene_reference(&self,expected:&SceneReferenceBoard,role:&str,confirm:bool)->Result<SceneReferenceBoard,String>{
        if !confirm||!SCENE_REFERENCE_ROLES.contains(&role){return Err("Confirm removal of a valid reference role.".into());}
        let mut conn=self.lock()?;
        let tx=conn.transaction().map_err(|_|"Cannot begin reference removal")?;
        let current=Self::scene_board_in(&tx,&expected.target.book_id,expected.target.page_id.as_deref())?;
        if &current!=expected{return Err("Scene reference board changed. Refresh before removing.".into());}
        if !current.slots.iter().any(|slot|slot.role==role){return Err("Scene reference is already absent.".into());}
        let changed=tx.execute("DELETE FROM review_scene_references WHERE book_id=?1 AND target_key=?2 AND role=?3",
          params![current.target.book_id,scene_target_key(current.target.page_id.as_deref()),role]).map_err(|_|"Cannot remove reference")?;
        if changed!=1{return Err("Scene reference changed".into());}
        tx.commit().map_err(|_|"Cannot commit reference removal")?;
        Self::scene_board_in(&conn,&current.target.book_id,current.target.page_id.as_deref())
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
            "INSERT INTO books (id, title, author, age_band, page_count, trim, cover_color, cover_image, cover_alt, dedication, credits, is_sample, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, '', '', '', 0, ?8, ?9)",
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
                "INSERT INTO pages (page_uuid, book_id, position, text, text_align, font_size, layout, image_file, image_alt, caption, image_fit, audio_file)
                 VALUES (?1, ?2, ?3, '', 'left', 'md', 'art-top', NULL, '', '', 'contain', NULL)",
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
                caption: String::new(),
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
            dedication: String::new(),
            credits: String::new(),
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
        let dedication = input.dedication.trim();
        let credits = input.credits.trim();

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
             SET title = ?1, author = ?2, age_band = ?3, trim = ?4, cover_color = ?5, cover_alt = ?6, dedication = ?7, credits = ?8, updated_at = ?9
             WHERE id = ?10",
            params![
                title,
                author,
                input.age_band,
                input.trim,
                normalized_color,
                cover_alt,
                dedication,
                credits,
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
        let caption = input.caption.trim();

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
        validate_caption(caption)?;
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
             SET text = ?1, text_align = ?2, font_size = ?3, layout = ?4, image_alt = ?5, caption = ?6, image_fit = ?7
             WHERE book_id = ?8 AND page_uuid = ?9",
            params![
                text,
                input.text_align,
                input.font_size,
                input.layout,
                image_alt,
                caption,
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
            caption: caption.to_owned(),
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
            caption: String::new(),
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
        let existing: Option<(i64, String, String, String, String, Option<String>, String, String, String, Option<String>)> = tx
            .query_row(
                "SELECT position, text, text_align, font_size, layout, image_file, image_alt, caption, image_fit, audio_file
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
                        row.get(9)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| format!("Could not read page: {e}"))?;
        let (position, text, text_align, font_size, layout, old_image_file, image_alt, caption, image_fit, audio_file) =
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
            caption,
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
        let existing: Option<(i64, String, String, String, String, Option<String>, String, String, String, Option<String>)> = tx
            .query_row(
                "SELECT position, text, text_align, font_size, layout, image_file, image_alt, caption, image_fit, audio_file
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
                        row.get(9)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| format!("Could not read page: {e}"))?;
        let (position, text, text_align, font_size, layout, old_image_file, image_alt, caption, image_fit, audio_file) =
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
            caption,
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

    #[allow(dead_code)]
    pub fn set_page_audio(
        &self,
        book_id: &str,
        page_id: &str,
        source_path: &Path,
    ) -> Result<Page, String> {
        self.set_page_audio_in_mode(book_id, page_id, source_path, false)
    }

    pub fn set_page_audio_in_mode(
        &self,
        book_id: &str,
        page_id: &str,
        source_path: &Path,
        record_review_meta: bool,
    ) -> Result<Page, String> {
        if !is_safe_id(book_id) || !is_safe_id(page_id) {
            return Err("Choose an existing book and page.".into());
        }
        let (bytes, ext) = read_validated_audio_file(source_path)?;
        let meta = if record_review_meta {
            Some(NarrationMetaWrite {
                source_kind: "imported",
                voice_name: "",
                speech_rate: 0,
            })
        } else {
            None
        };
        self.store_page_audio_inner(book_id, page_id, &bytes, ext, None, meta)
    }

    #[allow(dead_code)]
    pub fn set_page_audio_bytes(
        &self,
        book_id: &str,
        page_id: &str,
        bytes: &[u8],
    ) -> Result<Page, String> {
        self.set_page_audio_bytes_in_mode(book_id, page_id, bytes, false)
    }

    pub fn set_page_audio_bytes_in_mode(
        &self,
        book_id: &str,
        page_id: &str,
        bytes: &[u8],
        record_review_meta: bool,
    ) -> Result<Page, String> {
        if !is_safe_id(book_id) || !is_safe_id(page_id) {
            return Err("Choose an existing book and page.".into());
        }
        let (ext, _mime) = validate_audio_bytes(bytes)?;
        let meta = if record_review_meta {
            Some(NarrationMetaWrite {
                source_kind: "recorded",
                voice_name: "",
                speech_rate: 0,
            })
        } else {
            None
        };
        self.store_page_audio_inner(book_id, page_id, bytes, ext, None, meta)
    }

    pub fn attach_page_audio_cas(
        &self,
        book_id: &str,
        page_id: &str,
        source_path: &Path,
        expected_text_sha256: &str,
        expected_prior_audio_file: Option<&str>,
        narration_meta: Option<NarrationMetaWrite<'_>>,
    ) -> Result<Page, String> {
        if !is_safe_id(book_id) || !is_safe_id(page_id) {
            return Err("Choose an existing book and page.".into());
        }
        let (bytes, ext) = read_validated_audio_file(source_path)?;
        self.store_page_audio_inner(
            book_id,
            page_id,
            &bytes,
            ext,
            Some((expected_text_sha256, expected_prior_audio_file)),
            narration_meta,
        )
    }

    #[cfg(test)]
    pub fn attach_page_audio_bytes_cas(
        &self,
        book_id: &str,
        page_id: &str,
        bytes: &[u8],
        expected_text_sha256: &str,
        expected_prior_audio_file: Option<&str>,
        narration_meta: Option<NarrationMetaWrite<'_>>,
    ) -> Result<Page, String> {
        if !is_safe_id(book_id) || !is_safe_id(page_id) {
            return Err("Choose an existing book and page.".into());
        }
        let (ext, _mime) = validate_audio_bytes(bytes)?;
        self.store_page_audio_inner(
            book_id,
            page_id,
            bytes,
            ext,
            Some((expected_text_sha256, expected_prior_audio_file)),
            narration_meta,
        )
    }

    fn store_page_audio_inner(
        &self,
        book_id: &str,
        page_id: &str,
        bytes: &[u8],
        ext: &str,
        expected_cas: Option<(&str, Option<&str>)>,
        narration_meta: Option<NarrationMetaWrite<'_>>,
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
        let existing: Option<(i64, String, String, String, String, Option<String>, String, String, String, Option<String>)> = tx
            .query_row(
                "SELECT position, text, text_align, font_size, layout, image_file, image_alt, caption, image_fit, audio_file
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
                        row.get(9)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| format!("Could not read page: {e}"))?;
        let (position, text, text_align, font_size, layout, image_file, image_alt, caption, image_fit, old_audio_file) =
            existing.ok_or_else(|| "Page not found.".to_string())?;

        let actual_text_hash = crate::studio::sha256_hex(text.as_bytes());
        if let Some((expected_text_sha, expected_prior_audio)) = expected_cas {
            if actual_text_hash != expected_text_sha {
                return Err(
                    "Page text changed while narration was being prepared. Existing audio was kept; regenerate narration for the updated text."
                        .into(),
                );
            }
            if old_audio_file.as_deref() != expected_prior_audio {
                return Err(
                    "Page audio was replaced while narration was being prepared. Existing audio was kept; retry if you still want to replace it."
                        .into(),
                );
            }
        }

        write_file_atomic(&dest, bytes)?;

        let updated_rows = match tx.execute(
            "UPDATE pages SET audio_file = ?1 WHERE book_id = ?2 AND page_uuid = ?3 AND audio_file IS ?4",
            params![new_filename, book_id, page_id, old_audio_file],
        ) {
            Ok(n) => n,
            Err(e) => {
                let _ = fs::remove_file(&dest);
                return Err(format!("Could not link audio to page: {e}"));
            }
        };
        if updated_rows != 1 {
            let _ = fs::remove_file(&dest);
            return Err("Page changed while saving audio. Existing audio was kept.".into());
        }
        let now = now_unix_secs();
        if let Some(meta) = narration_meta {
            if let Err(e) = studio_sidecar_schema(&tx).and_then(|()| {
                tx.execute(
                    "INSERT INTO page_narration_meta (book_id, page_uuid, audio_file, text_sha256, source_kind, voice_name, speech_rate, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT(book_id, page_uuid) DO UPDATE SET
                       audio_file = excluded.audio_file,
                       text_sha256 = excluded.text_sha256,
                       source_kind = excluded.source_kind,
                       voice_name = excluded.voice_name,
                       speech_rate = excluded.speech_rate,
                       created_at = excluded.created_at",
                    params![
                        book_id,
                        page_id,
                        new_filename,
                        actual_text_hash,
                        meta.source_kind,
                        meta.voice_name.trim(),
                        meta.speech_rate,
                        now
                    ],
                )
                .map_err(|e| format!("Could not record narration metadata: {e}"))?;
                Ok(())
            }) {
                let _ = fs::remove_file(&dest);
                return Err(e);
            }
        }
        if let Err(e) = tx.execute(
            "UPDATE books SET updated_at = ?1 WHERE id = ?2",
            params![now, book_id],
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
            caption,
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
        let existing: Option<(i64, String, String, String, String, Option<String>, String, String, String, Option<String>)> = tx
            .query_row(
                "SELECT position, text, text_align, font_size, layout, image_file, image_alt, caption, image_fit, audio_file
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
                        row.get(9)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| format!("Could not read page: {e}"))?;
        let (position, text, text_align, font_size, layout, image_file, image_alt, caption, image_fit, old_audio_file) =
            existing.ok_or_else(|| "Page not found.".to_string())?;

        tx.execute(
            "UPDATE pages SET audio_file = NULL WHERE book_id = ?1 AND page_uuid = ?2",
            params![book_id, page_id],
        )
        .map_err(|e| format!("Could not remove page audio: {e}"))?;
        if table_exists(&tx, "page_narration_meta")? {
            tx.execute(
                "DELETE FROM page_narration_meta WHERE book_id = ?1 AND page_uuid = ?2",
                params![book_id, page_id],
            )
            .map_err(|e| format!("Could not remove narration metadata: {e}"))?;
        }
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
            caption,
            image_fit,
            audio_file: None,
        })
    }

    pub fn get_studio_config(&self, book_id: &str) -> Result<crate::studio::IllustrationSettings, String> {
        if !is_safe_id(book_id) {
            return Err("Book not found.".into());
        }
        let conn = self.lock()?;
        let _ = Self::fetch_book(&conn, book_id)?;
        if !table_exists(&conn, "book_studio_config")? {
            return Ok(crate::studio::IllustrationSettings::default());
        }
        let row: Option<crate::studio::IllustrationSettings> = conn
            .query_row(
                "SELECT enabled != 0, provider, model, character_sheet, default_rights, content_notice, updated_at
                 FROM book_studio_config WHERE book_id = ?1",
                params![book_id],
                |r| {
                    Ok(crate::studio::IllustrationSettings {
                        enabled: r.get(0)?,
                        provider: r.get(1)?,
                        model: r.get(2)?,
                        character_sheet: r.get(3)?,
                        default_rights: r.get(4)?,
                        content_notice: r.get(5)?,
                        updated_at: r.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(|e| format!("Could not read illustration settings: {e}"))?;
        Ok(row.unwrap_or_default())
    }

    pub fn save_studio_config(
        &self,
        input: &crate::studio::SaveIllustrationSettingsInput,
    ) -> Result<crate::studio::IllustrationSettings, String> {
        if !is_safe_id(&input.id) {
            return Err("Book not found.".into());
        }
        crate::studio::validate_illustration_settings(input)?;
        let now = now_unix_secs();
        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin saving illustration settings: {e}"))?;
        let book = Self::fetch_book(&tx, &input.id)?;
        if book.is_sample {
            return Err("The sample book is read-only.".into());
        }
        studio_sidecar_schema(&tx)?;
        tx.execute(
            "INSERT INTO book_studio_config (book_id, enabled, provider, model, character_sheet, default_rights, content_notice, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(book_id) DO UPDATE SET
               enabled = excluded.enabled,
               provider = excluded.provider,
               model = excluded.model,
               character_sheet = excluded.character_sheet,
               default_rights = excluded.default_rights,
               content_notice = excluded.content_notice,
               updated_at = excluded.updated_at",
            params![
                input.id,
                i64::from(input.enabled),
                input.provider,
                input.model.trim(),
                input.character_sheet.trim(),
                input.default_rights,
                input.content_notice.trim(),
                now
            ],
        )
        .map_err(|e| format!("Could not save illustration settings: {e}"))?;
        tx.commit()
            .map_err(|e| format!("Could not finish saving illustration settings: {e}"))?;
        Ok(crate::studio::IllustrationSettings {
            enabled: input.enabled,
            provider: input.provider.clone(),
            model: input.model.trim().to_string(),
            character_sheet: input.character_sheet.trim().to_string(),
            default_rights: input.default_rights.clone(),
            content_notice: input.content_notice.trim().to_string(),
            updated_at: now,
        })
    }

    pub fn list_scene_prompts(&self, book_id: &str) -> Result<Vec<crate::studio::ScenePromptNote>, String> {
        if !is_safe_id(book_id) {
            return Err("Book not found.".into());
        }
        let conn = self.lock()?;
        let _ = Self::fetch_book(&conn, book_id)?;
        if !table_exists(&conn, "page_scene_prompts")? {
            return Ok(Vec::new());
        }
        let mut stmt = conn
            .prepare(
                "SELECT target_key, prompt_text, updated_at FROM page_scene_prompts
                 WHERE book_id = ?1 ORDER BY target_key ASC",
            )
            .map_err(|e| format!("Could not read scene prompt notes: {e}"))?;
        let rows = stmt
            .query_map(params![book_id], |r| {
                Ok(crate::studio::ScenePromptNote {
                    target_key: r.get(0)?,
                    prompt_text: r.get(1)?,
                    updated_at: r.get(2)?,
                })
            })
            .map_err(|e| format!("Could not read scene prompt notes: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Could not read scene prompt notes: {e}"))?;
        Ok(rows)
    }

    pub fn save_scene_prompt(
        &self,
        book_id: &str,
        page_id: Option<&str>,
        prompt_text: &str,
    ) -> Result<crate::studio::ScenePromptNote, String> {
        if !is_safe_id(book_id) || page_id.is_some_and(|p| !is_safe_id(p)) {
            return Err("Choose an existing book and page.".into());
        }
        crate::studio::validate_scene_prompt(prompt_text)?;
        let target_key = scene_target_key(page_id);
        let now = now_unix_secs();
        let trimmed = prompt_text.trim().to_string();
        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin saving scene note: {e}"))?;
        let book = Self::fetch_book(&tx, book_id)?;
        if book.is_sample {
            return Err("The sample book is read-only.".into());
        }
        if let Some(pid) = page_id {
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM pages WHERE book_id = ?1 AND page_uuid = ?2)",
                    params![book_id, pid],
                    |r| r.get(0),
                )
                .map_err(|e| format!("Could not verify page: {e}"))?;
            if !exists {
                return Err("Page not found.".into());
            }
        }
        studio_sidecar_schema(&tx)?;
        if trimmed.is_empty() {
            tx.execute(
                "DELETE FROM page_scene_prompts WHERE book_id = ?1 AND target_key = ?2",
                params![book_id, target_key],
            )
            .map_err(|e| format!("Could not clear scene note: {e}"))?;
        } else {
            tx.execute(
                "INSERT INTO page_scene_prompts (book_id, target_key, prompt_text, updated_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(book_id, target_key) DO UPDATE SET
                   prompt_text = excluded.prompt_text,
                   updated_at = excluded.updated_at",
                params![book_id, target_key, trimmed, now],
            )
            .map_err(|e| format!("Could not save scene note: {e}"))?;
        }
        tx.commit()
            .map_err(|e| format!("Could not finish saving scene note: {e}"))?;
        Ok(crate::studio::ScenePromptNote {
            target_key,
            prompt_text: trimmed,
            updated_at: now,
        })
    }

    pub fn record_page_narration_meta(
        &self,
        book_id: &str,
        page_id: &str,
        audio_file: &str,
        source_kind: &str,
        voice_name: &str,
        speech_rate: i32,
    ) -> Result<(), String> {
        if !is_safe_id(book_id) || !is_safe_id(page_id) {
            return Err("Choose an existing book and page.".into());
        }
        let now = now_unix_secs();
        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin narration metadata update: {e}"))?;
        let text: String = tx
            .query_row(
                "SELECT text FROM pages WHERE book_id = ?1 AND page_uuid = ?2",
                params![book_id, page_id],
                |r| r.get(0),
            )
            .map_err(|e| format!("Could not read page text for narration metadata: {e}"))?;
        let text_hash = crate::studio::sha256_hex(text.as_bytes());
        studio_sidecar_schema(&tx)?;
        tx.execute(
            "INSERT INTO page_narration_meta (book_id, page_uuid, audio_file, text_sha256, source_kind, voice_name, speech_rate, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(book_id, page_uuid) DO UPDATE SET
               audio_file = excluded.audio_file,
               text_sha256 = excluded.text_sha256,
               source_kind = excluded.source_kind,
               voice_name = excluded.voice_name,
               speech_rate = excluded.speech_rate,
               created_at = excluded.created_at",
            params![book_id, page_id, audio_file, text_hash, source_kind, voice_name.trim(), speech_rate, now],
        )
        .map_err(|e| format!("Could not save narration metadata: {e}"))?;
        tx.commit()
            .map_err(|e| format!("Could not commit narration metadata: {e}"))?;
        Ok(())
    }

    pub fn list_page_narration_status(&self, book_id: &str) -> Result<Vec<PageNarrationStatus>, String> {
        if !is_safe_id(book_id) {
            return Err("Book not found.".into());
        }
        let conn = self.lock()?;
        let _ = Self::fetch_book(&conn, book_id)?;
        let has_meta = table_exists(&conn, "page_narration_meta")?;
        let mut meta_map: std::collections::HashMap<String, (String, String, String, String, i32)> =
            std::collections::HashMap::new();
        if has_meta {
            let mut mstmt = conn
                .prepare(
                    "SELECT page_uuid, audio_file, text_sha256, source_kind, voice_name, speech_rate
                     FROM page_narration_meta WHERE book_id = ?1",
                )
                .map_err(|e| format!("Could not read narration metadata: {e}"))?;
            let rows = mstmt
                .query_map(params![book_id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, i32>(5)?,
                    ))
                })
                .map_err(|e| format!("Could not read narration metadata: {e}"))?;
            for row in rows {
                let (pid, af, hash, sk, vn, sr) =
                    row.map_err(|e| format!("Could not decode narration metadata: {e}"))?;
                meta_map.insert(pid, (af, hash, sk, vn, sr));
            }
        }
        let mut stmt = conn
            .prepare(
                "SELECT page_uuid, position, text, audio_file FROM pages
                 WHERE book_id = ?1 ORDER BY position ASC",
            )
            .map_err(|e| format!("Could not read page narration status: {e}"))?;
        let rows = stmt
            .query_map(params![book_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })
            .map_err(|e| format!("Could not read page narration status: {e}"))?;
        let mut out = Vec::new();
        for row in rows {
            let (pid, position, text, audio_file) =
                row.map_err(|e| format!("Could not decode page narration row: {e}"))?;
            let has_audio = audio_file.is_some();
            if let (Some(af), Some((maf, stored_hash, source_kind, voice_name, speech_rate))) =
                (&audio_file, meta_map.get(&pid))
            {
                if maf != af {
                    out.push(PageNarrationStatus {
                        page_id: pid,
                        position,
                        has_audio,
                        source_kind: "unverified".into(),
                        voice_name: String::new(),
                        speech_rate: 0,
                        is_stale: false,
                        freshness: "unverified".into(),
                    });
                } else {
                    let cur_hash = crate::studio::sha256_hex(text.as_bytes());
                    let is_stale = stored_hash != &cur_hash;
                    out.push(PageNarrationStatus {
                        page_id: pid,
                        position,
                        has_audio,
                        source_kind: source_kind.clone(),
                        voice_name: voice_name.clone(),
                        speech_rate: *speech_rate,
                        is_stale,
                        freshness: if is_stale { "stale".into() } else { "current".into() },
                    });
                }
            } else {
                out.push(PageNarrationStatus {
                    page_id: pid,
                    position,
                    has_audio,
                    source_kind: if has_audio { "unverified".into() } else { String::new() },
                    voice_name: String::new(),
                    speech_rate: 0,
                    is_stale: false,
                    freshness: if has_audio { "unverified".into() } else { "none".into() },
                });
            }
        }
        Ok(out)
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

    pub fn move_page(
        &self,
        book_id: &str,
        page_id: &str,
        target_position: i64,
    ) -> Result<BookWithPages, String> {
        if !is_safe_id(book_id) || !is_safe_id(page_id) {
            return Err("Choose an existing book and page.".into());
        }
        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin moving page: {e}"))?;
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
        let mut ordered: Vec<String> = {
            let mut stmt = tx
                .prepare("SELECT page_uuid FROM pages WHERE book_id = ?1 ORDER BY position ASC")
                .map_err(|e| format!("Could not read pages: {e}"))?;
            let rows = stmt
                .query_map(params![book_id], |row| row.get(0))
                .map_err(|e| format!("Could not read pages: {e}"))?;
            let mut ids = Vec::new();
            for row in rows {
                ids.push(row.map_err(|e| format!("Could not read page row: {e}"))?);
            }
            ids
        };
        let total = ordered.len() as i64;
        if target_position < 1 || target_position > total {
            return Err(format!("Target page must be between 1 and {total}."));
        }
        let Some(old_idx) = ordered.iter().position(|id| id == page_id) else {
            return Err("Page not found.".into());
        };
        let new_idx = (target_position - 1) as usize;
        if old_idx == new_idx {
            drop(tx);
            drop(conn);
            return self.get_book(book_id);
        }
        let moving = ordered.remove(old_idx);
        ordered.insert(new_idx, moving);
        // Temporary negative positions keep UNIQUE(book_id, position) valid during reorder.
        for (idx, pid) in ordered.iter().enumerate() {
            let tmp_pos = -((idx + 1) as i64);
            tx.execute(
                "UPDATE pages SET position = ?1 WHERE book_id = ?2 AND page_uuid = ?3",
                params![tmp_pos, book_id, pid],
            )
            .map_err(|e| format!("Could not move page: {e}"))?;
        }
        for (idx, pid) in ordered.iter().enumerate() {
            let pos = (idx + 1) as i64;
            tx.execute(
                "UPDATE pages SET position = ?1 WHERE book_id = ?2 AND page_uuid = ?3",
                params![pos, book_id, pid],
            )
            .map_err(|e| format!("Could not move page: {e}"))?;
        }
        tx.execute(
            "UPDATE books SET updated_at = ?1 WHERE id = ?2",
            params![now_unix_secs(), book_id],
        )
        .map_err(|e| format!("Could not update book: {e}"))?;
        tx.commit()
            .map_err(|e| format!("Could not finish moving page: {e}"))?;
        drop(conn);
        self.get_book(book_id)
    }

    /// Atomically replace/grow a book's pages with verbatim author manuscript chunks.
    /// Rejects the entire batch before mutating SQLite if any page is blank, >32 KiB, or has markup.
    pub fn apply_manuscript_pages(
        &self,
        book_id: &str,
        incoming: &[String],
    ) -> Result<BookWithPages, String> {
        if !is_safe_id(book_id) {
            return Err("Book not found.".into());
        }
        if incoming.is_empty() {
            return Err("Paste or load at least one page of story text.".into());
        }
        let incoming_count = i64::try_from(incoming.len()).unwrap_or(i64::MAX);
        if incoming_count > PAGE_COUNT_MAX {
            return Err(format!(
                "Too many pages ({incoming_count}). Pagemaster supports up to {PAGE_COUNT_MAX} pages per book."
            ));
        }
        for (idx, text) in incoming.iter().enumerate() {
            let num = idx + 1;
            if crate::publication::blank(text) {
                return Err(format!("Page {num} is empty. Remove empty pages before applying."));
            }
            if text.len() > MAX_PAGE_TEXT_BYTES {
                return Err(format!("Page {num} exceeds the 32 KiB limit for one page."));
            }
            if crate::publication::contains_markup(text) {
                return Err(format!(
                    "Page {num} contains markup. Use plain story text without HTML or executable links."
                ));
            }
        }

        let mut conn = self.lock()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Could not begin manuscript import: {e}"))?;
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

        let mut existing_ids: Vec<String> = {
            let mut stmt = tx
                .prepare("SELECT page_uuid FROM pages WHERE book_id = ?1 ORDER BY position ASC")
                .map_err(|e| format!("Could not read existing pages: {e}"))?;
            let rows = stmt
                .query_map(params![book_id], |row| row.get(0))
                .map_err(|e| format!("Could not read existing pages: {e}"))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("Could not read existing pages: {e}"))?
        };

        while existing_ids.len() < incoming.len() {
            let pos = (existing_ids.len() + 1) as i64;
            let new_uuid = uuid::Uuid::new_v4().to_string();
            tx.execute(
                "INSERT INTO pages (page_uuid, book_id, position, text, text_align, font_size, layout, image_file, image_alt, caption, image_fit, audio_file)
                 VALUES (?1, ?2, ?3, '', 'left', 'md', 'art-top', NULL, '', '', 'contain', NULL)",
                params![new_uuid, book_id, pos],
            )
            .map_err(|e| format!("Could not add page {pos}: {e}"))?;
            existing_ids.push(new_uuid);
        }

        for (idx, text) in incoming.iter().enumerate() {
            tx.execute(
                "UPDATE pages SET text = ?1 WHERE book_id = ?2 AND page_uuid = ?3",
                params![text, book_id, existing_ids[idx]],
            )
            .map_err(|e| format!("Could not save Page {}: {e}", idx + 1))?;
        }

        tx.execute(
            "UPDATE books SET page_count = ?1, updated_at = ?2 WHERE id = ?3",
            params![existing_ids.len() as i64, now_unix_secs(), book_id],
        )
        .map_err(|e| format!("Could not update book metadata: {e}"))?;
        tx.commit()
            .map_err(|e| format!("Could not finish manuscript import: {e}"))?;
        drop(conn);
        self.get_book(book_id)
    }

    pub fn list_reader_state(&self, book_id: &str) -> Result<Vec<ReaderPageState>, String> {
        if !is_safe_id(book_id) {
            return Err("Book not found.".into());
        }
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare(
                "SELECT page_key, note_text, ink_json, updated_at
                 FROM reader_page_state WHERE book_id = ?1 ORDER BY page_key ASC",
            )
            .map_err(|e| format!("Could not read private reader notes: {e}"))?;
        let rows = stmt
            .query_map(params![book_id], |row| {
                Ok(ReaderPageState {
                    page_key: row.get(0)?,
                    note_text: row.get(1)?,
                    ink_json: row.get(2)?,
                    updated_at: row.get(3)?,
                })
            })
            .map_err(|e| format!("Could not read private reader notes: {e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Could not read private reader notes: {e}"))
    }

    pub fn save_reader_state(
        &self,
        book_id: &str,
        page_key: &str,
        note_text: &str,
        ink_json: &str,
    ) -> Result<ReaderPageState, String> {
        if !is_safe_id(book_id) {
            return Err("Book not found.".into());
        }
        if page_key != "cover" && !is_safe_id(page_key) {
            return Err("Invalid reader page key.".into());
        }
        if note_text.chars().count() > READER_NOTE_MAX_CHARS {
            return Err(format!(
                "Private reader note must be {READER_NOTE_MAX_CHARS} characters or fewer."
            ));
        }
        if ink_json.len() > MAX_READER_INK_BYTES {
            return Err("Reader ink data exceeds the 256 KiB per-page limit.".into());
        }
        let parsed: serde_json::Value = serde_json::from_str(ink_json)
            .map_err(|_| "Reader ink data must be valid JSON.".to_string())?;
        if !parsed.is_array() {
            return Err("Reader ink data must be a JSON array.".into());
        }
        let now = now_unix_secs();
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO reader_page_state (book_id, page_key, note_text, ink_json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(book_id, page_key) DO UPDATE SET
               note_text = excluded.note_text,
               ink_json = excluded.ink_json,
               updated_at = excluded.updated_at",
            params![book_id, page_key, note_text, ink_json, now],
        )
        .map_err(|e| format!("Could not save private reader state: {e}"))?;
        Ok(ReaderPageState {
            page_key: page_key.to_owned(),
            note_text: note_text.to_owned(),
            ink_json: ink_json.to_owned(),
            updated_at: now,
        })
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
                "INSERT INTO pages (page_uuid, book_id, position, text, text_align, font_size, layout, image_file, image_alt, caption, image_fit, audio_file)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, ?8, ?9, ?10, NULL)",
                params![
                    page_uuid,
                    book_id,
                    (index + 1) as i64,
                    page.text,
                    page.text_align,
                    page.font_size,
                    page.layout,
                    page.image_alt.trim(),
                    page.caption.trim(),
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
        self.import_archive_book_with_sidecar(import, None)
    }

    pub(crate) fn import_archive_book_with_sidecar(
        &self,
        import: &ArchiveBookImport,
        sidecar: Option<&ArchiveBundleSidecar>,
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
            "INSERT INTO books (id, title, author, age_band, page_count, trim, cover_color, cover_image, cover_alt, dedication, credits, is_sample, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0, ?12, ?13)",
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
                import.dedication.trim(),
                import.credits.trim(),
                created_at,
                updated_at,
            ],
        ) {
            cleanup_written(&written_files);
            return Err(format!("Could not import book: {e}"));
        }

        let mut page_id_map: std::collections::HashMap<String, String> =
            std::collections::HashMap::with_capacity(import.pages.len());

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
            page_id_map.insert(page.id.clone(), assigned_page_id.clone());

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
                "INSERT INTO pages (page_uuid, book_id, position, text, text_align, font_size, layout, image_file, image_alt, caption, image_fit, audio_file)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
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
                    page.caption.trim(),
                    page.image_fit,
                    audio_filename,
                ],
            ) {
                cleanup_written(&written_files);
                return Err(format!("Could not import page: {e}"));
            }
        }

        for rs in &import.reader_state {
            let mapped_key = if rs.page_key == "cover" {
                "cover".to_string()
            } else if let Some(mapped) = page_id_map.get(&rs.page_key) {
                mapped.clone()
            } else {
                continue;
            };
            if let Err(e) = tx.execute(
                "INSERT INTO reader_page_state (book_id, page_key, note_text, ink_json, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![assigned_book_id, mapped_key, rs.note_text, rs.ink_json, now],
            ) {
                cleanup_written(&written_files);
                return Err(format!("Could not import private reader state: {e}"));
            }
        }

        if let Some(sc) = sidecar {
            if let Err(e) = studio_sidecar_schema(&tx) {
                cleanup_written(&written_files);
                return Err(e);
            }
            if let Err(e) = tx.execute(
                "INSERT INTO book_studio_config (book_id, enabled, provider, model, character_sheet, default_rights, content_notice, updated_at)
                 VALUES (?1, 0, 'disabled', '', '', ?2, ?3, ?4)",
                params![assigned_book_id, sc.default_rights, sc.content_notice, now],
            ) {
                cleanup_written(&written_files);
                return Err(format!("Could not save imported bundle rights notice: {e}"));
            }
            for (index, page) in import.pages.iter().enumerate() {
                if let Some(note) = sc.page_scene_notes.get(index) {
                    let trimmed = note.trim();
                    if !trimmed.is_empty() {
                        if let Some(assigned_page_id) = page_id_map.get(&page.id) {
                            let target_key = scene_target_key(Some(assigned_page_id));
                            if let Err(e) = tx.execute(
                                "INSERT INTO page_scene_prompts (book_id, target_key, prompt_text, updated_at)
                                 VALUES (?1, ?2, ?3, ?4)",
                                params![assigned_book_id, target_key, trimmed, now],
                            ) {
                                cleanup_written(&written_files);
                                return Err(format!("Could not save imported scene note: {e}"));
                            }
                        }
                    }
                }
            }
            if let Err(e) = tx.execute(
                "INSERT INTO bundle_import_ledger (book_id, bundle_sha256, commit_token, imported_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![assigned_book_id, sc.bundle_sha256, sc.commit_token, now],
            ) {
                cleanup_written(&written_files);
                return Err(format!("Could not record bundle import ledger entry: {e}"));
            }
        }

        if let Err(e) = tx.commit() {
            cleanup_written(&written_files);
            return Err(format!("Could not finish importing archive: {e}"));
        }
        drop(conn);
        self.get_book(&assigned_book_id)
    }

    pub(crate) fn find_books_by_bundle_sha256(&self, sha: &str) -> Result<Vec<String>, String> {
        let conn = self.lock()?;
        if !table_exists(&conn, "bundle_import_ledger")? {
            return Ok(Vec::new());
        }
        let mut stmt = conn
            .prepare(
                "SELECT l.book_id FROM bundle_import_ledger l
                 INNER JOIN books b ON b.id = l.book_id
                 WHERE l.bundle_sha256 = ?1
                 ORDER BY l.id DESC",
            )
            .map_err(|e| format!("Could not query bundle import history: {e}"))?;
        let rows = stmt
            .query_map(params![sha], |r| r.get::<_, String>(0))
            .map_err(|e| format!("Could not read bundle import history: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Could not decode bundle import history: {e}"))?;
        Ok(rows)
    }

    pub(crate) fn find_book_by_commit_token(
        &self,
        token: &str,
        expected_sha: &str,
    ) -> Result<Option<String>, String> {
        let conn = self.lock()?;
        if !table_exists(&conn, "bundle_import_ledger")? {
            return Ok(None);
        }
        conn.query_row(
            "SELECT l.book_id FROM bundle_import_ledger l
             INNER JOIN books b ON b.id = l.book_id
             WHERE l.commit_token = ?1 AND l.bundle_sha256 = ?2",
            params![token, expected_sha],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .map_err(|e| format!("Could not check prior bundle commit: {e}"))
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

fn migrate(conn: &mut Connection) -> Result<(), String> {
    let existing_version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|e| format!("Could not read database schema version: {e}"))?;
    if existing_version > CURRENT_SCHEMA_VERSION {
        return Err(format!(
            "This library database uses a newer schema version ({existing_version}) than this version of Pagemaster supports ({CURRENT_SCHEMA_VERSION}). Update Pagemaster before opening it."
        ));
    }

    let tx = conn
        .transaction()
        .map_err(|e| format!("Could not begin database migration: {e}"))?;

    tx.execute_batch(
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
           dedication TEXT NOT NULL DEFAULT '',
           credits TEXT NOT NULL DEFAULT '',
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
           caption TEXT NOT NULL DEFAULT '',
           image_fit TEXT NOT NULL DEFAULT 'contain',
           audio_file TEXT,
           UNIQUE(book_id, position)
         );
         CREATE TABLE IF NOT EXISTS reader_page_state (
           book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
           page_key TEXT NOT NULL,
           note_text TEXT NOT NULL DEFAULT '',
           ink_json TEXT NOT NULL DEFAULT '[]',
           updated_at TEXT NOT NULL,
           PRIMARY KEY (book_id, page_key)
         );",
    )
    .map_err(|e| format!("Could not set up local database: {e}"))?;

    // Upgrade existing Release 1 databases in place without losing books.
    let book_cols = table_columns(&tx, "books")?;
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
        (
            "dedication",
            "ALTER TABLE books ADD COLUMN dedication TEXT NOT NULL DEFAULT ''",
        ),
        (
            "credits",
            "ALTER TABLE books ADD COLUMN credits TEXT NOT NULL DEFAULT ''",
        ),
    ];
    for (col, ddl) in book_additions {
        if !book_cols.contains(col) {
            tx.execute(ddl, [])
                .map_err(|e| format!("Could not upgrade books.{col}: {e}"))?;
        }
    }

    let page_cols = table_columns(&tx, "pages")?;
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
            "caption",
            "ALTER TABLE pages ADD COLUMN caption TEXT NOT NULL DEFAULT ''",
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
            tx.execute(ddl, [])
                .map_err(|e| format!("Could not upgrade pages.{col}: {e}"))?;
        }
    }

    tx.execute_batch(&format!("PRAGMA user_version = {CURRENT_SCHEMA_VERSION};"))
        .map_err(|e| format!("Could not record schema version: {e}"))?;
    tx.commit()
        .map_err(|e| format!("Could not commit database migration: {e}"))?;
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
        dedication: row.get("dedication")?,
        credits: row.get("credits")?,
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
        caption: row.get("caption")?,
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

    fn review_asset(bytes:&[u8])->crate::asset_library::AssetRecord{
        let sha256=crate::studio::sha256_hex(bytes);
        crate::asset_library::AssetRecord{id:format!("ast_{}",sha256),sha256,role:"cover".into(),label:"Original QA fixture".into(),metadata:"Synthetic unit fixture; no publication rights".into(),provenance:"unverified/private".into(),bytes_len:bytes.len()}
    }

    #[test]
    fn scene_reference_review_cover_and_reserved_page_identity_never_alias(){
        let (_dir,path)=temp_db();let db=Database::open_empty_review(&path).unwrap();
        let book=db.create_book(&sample_input()).unwrap();let id=&book.book.id;
        db.lock().unwrap().execute("UPDATE pages SET page_uuid='cover' WHERE book_id=?1 AND page_uuid=?2",params![id,book.pages[0].id]).unwrap();
        let bytes=tiny_png_bytes();let mut asset=review_asset(&bytes);asset.role="scene".into();
        let cover=db.review_scene_reference_board(id,None).unwrap();
        let cover_saved=db.save_review_scene_reference(&cover,&asset,&bytes,false).unwrap();
        assert!(db.review_scene_reference_board(id,Some("cover")).unwrap().slots.is_empty());
        // Re-read page after cover save, and save two independent typed targets.
        let page=db.review_scene_reference_board(id,Some("cover")).unwrap();
        assert_eq!(page.target.page_id.as_deref(),Some("cover"));
        let page_saved=db.save_review_scene_reference(&page,&asset,&bytes,false).unwrap();
        assert_eq!(page_saved.slots.len(),1);
        assert_eq!(db.review_scene_reference_board(id,None).unwrap(),cover_saved);
        assert!(db.review_artwork_target(id,Some("cover")).is_err());
        assert!(db.assign_review_artwork(&page_saved.target,false,&asset,&bytes).is_err());
        db.delete_page(id,"cover").unwrap();
        assert_eq!(db.review_scene_reference_board(id,None).unwrap().slots.len(),1);
        assert!(db.review_scene_reference_board(id,Some("cover")).is_err());
        let gallery_cover=db.review_artwork_target(id,None).unwrap();
        assert!(db.assign_review_artwork(&gallery_cover,false,&asset,&bytes).is_ok());
    }

    #[test]
    fn scene_reference_review_save_reopen_replace_remove_does_not_touch_story_or_illustration(){
        let (_dir,path)=temp_db();
        let db=Database::open_empty_review(&path).unwrap();
        let book=db.create_book(&sample_input()).unwrap();
        let id=&book.book.id;let page=&book.pages[0].id;
        let bytes=tiny_png_bytes();let mut first=review_asset(&bytes);first.role="character".into();
        let original=db.get_book(id).unwrap();
        let empty=db.review_scene_reference_board(id,Some(page)).unwrap();
        assert!(empty.slots.is_empty());
        let saved=db.save_review_scene_reference(&empty,&first,&bytes,false).unwrap();
        assert_eq!(saved.slots[0].asset_id,first.id);
        assert_eq!(saved.slots[0].source_note,first.metadata);
        assert_eq!(db.get_book(id).unwrap(),original);
        assert!(db.save_review_scene_reference(&empty,&first,&bytes,true).is_err());
        assert_eq!(db.save_review_scene_reference(&saved,&first,&bytes,false).unwrap(),saved);
        let mut out=std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(2,2,image::Rgba([12,34,56,255]))).write_to(&mut out,ImageFormat::Png).unwrap();
        let other=out.into_inner();let mut second=review_asset(&other);second.role="character".into();
        assert!(db.save_review_scene_reference(&saved,&second,&other,false).is_err());
        let replaced=db.save_review_scene_reference(&saved,&second,&other,true).unwrap();
        assert_eq!(replaced.slots[0].asset_id,second.id);
        drop(db);
        let db=Database::open_empty_review(&path).unwrap();
        assert_eq!(db.review_scene_reference_board(id,Some(page)).unwrap(),replaced);
        assert!(db.remove_review_scene_reference(&replaced,"character",false).is_err());
        let removed=db.remove_review_scene_reference(&replaced,"character",true).unwrap();
        assert!(removed.slots.is_empty());
        assert!(db.remove_review_scene_reference(&removed,"character",true).is_err());
        assert_eq!(db.get_book(id).unwrap(),original);
    }

    #[test]
    fn scene_reference_review_denies_foreign_role_bad_bytes_stale_target_and_deleted_page(){
        let (_dir,path)=temp_db();
        let db=Database::open_empty_review(&path).unwrap();
        let one=db.create_book(&sample_input()).unwrap();let two=db.create_book(&sample_input()).unwrap();
        assert!(db.review_scene_reference_board(&one.book.id,Some(&two.pages[0].id)).is_err());
        let id=&one.book.id;let page=&one.pages[0].id;
        let empty=db.review_scene_reference_board(id,Some(page)).unwrap();
        let bytes=tiny_png_bytes();let invalid=review_asset(&bytes);
        assert!(db.save_review_scene_reference(&empty,&invalid,&bytes,false).is_err());
        let mut valid=invalid;valid.role="scenery".into();
        let mut broken=valid.clone();broken.sha256="0".repeat(64);
        assert!(db.save_review_scene_reference(&empty,&broken,&bytes,false).is_err());
        assert!(db.save_review_scene_reference(&empty,&valid,b"not artwork",false).is_err());
        let saved=db.save_review_scene_reference(&empty,&valid,&bytes,false).unwrap();
        assert!(db.remove_review_scene_reference(&empty,"scenery",true).is_err());
        assert_eq!(db.review_scene_reference_board(&two.book.id,Some(&two.pages[0].id)).unwrap().slots.len(),0);
        db.delete_page(id,page).unwrap();
        assert!(db.review_scene_reference_board(id,Some(page)).is_err());
        assert!(db.remove_review_scene_reference(&saved,"scenery",true).is_err());
        let count:i64=db.lock().unwrap().query_row("SELECT count(*) FROM review_scene_references",[],|r|r.get(0)).unwrap();
        assert_eq!(count,0);
    }

    #[test]
    fn review_artwork_empty_new_library_preserves_existing_sample(){
        let (_dir,path)=temp_db();
        let db=Database::open_empty_review(&path).unwrap();
        assert!(db.list_books().unwrap().is_empty());
        drop(db);
        assert!(Database::open(&path).unwrap().list_books().unwrap().is_empty());
        let (_legacy_dir,legacy)=temp_db();
        let old=Database::open(&legacy).unwrap();
        let sample=old.list_books().unwrap(); assert_eq!(sample.len(),1);assert!(sample[0].is_sample);
        drop(old);
        assert_eq!(Database::open_empty_review(&legacy).unwrap().list_books().unwrap(),sample);
    }

    #[test]
    fn review_artwork_assignment_cover_page_reopen_and_removal(){
        let (_dir,path)=temp_db();
        let db=Database::open_empty_review(&path).unwrap();
        let book=db.create_book(&sample_input()).unwrap();
        let book_id=&book.book.id;let page_id=&book.pages[0].id;
        let image=tiny_png_bytes();let record=review_asset(&image);
        let target=db.review_artwork_target(book_id,None).unwrap();
        assert!(target.current_image.is_none());
        let cover=db.assign_review_artwork(&target,false,&record,&image).unwrap();
        assert_eq!(cover.assignment.as_ref().unwrap().sha256,record.sha256);
        assert_eq!(cover.assignment.as_ref().unwrap().source_note,record.metadata);
        assert!(db.assign_review_artwork(&target,true,&record,&image).is_err());
        assert!(db.assign_review_artwork(&cover,false,&record,&image).is_err());
        let replacement=db.assign_review_artwork(&cover,true,&record,&image).unwrap();
        assert_ne!(replacement.current_image,cover.current_image);
        let page=db.review_artwork_target(book_id,Some(page_id)).unwrap();
        let assigned=db.assign_review_artwork(&page,false,&record,&image).unwrap();
        assert!(assigned.current_image.is_some());assert!(assigned.assignment.is_some());
        drop(db);
        let db=Database::open_empty_review(&path).unwrap();
        let saved=db.review_artwork_target(book_id,Some(page_id)).unwrap();
        assert_eq!(saved.assignment.unwrap().provenance,"unverified/private");
        assert_eq!(db.review_artwork_target(book_id,None).unwrap().assignment.unwrap().sha256,record.sha256);
        assert!(db.read_cover_image_data_uri(book_id).unwrap().is_some());
        assert!(db.read_page_image_data_uri(book_id,page_id).unwrap().is_some());
        db.remove_page_image(book_id,page_id).unwrap();
        db.remove_cover_image(book_id).unwrap();
        assert!(db.review_artwork_target(book_id,Some(page_id)).unwrap().assignment.is_none());
        assert!(db.review_artwork_target(book_id,None).unwrap().assignment.is_none());
        let count:i64=db.lock().unwrap().query_row("SELECT count(*) FROM review_artwork_assignments",[],|r|r.get(0)).unwrap();
        assert_eq!(count,0);
    }

    #[test]
    fn review_artwork_assignment_denies_cross_target_bad_hash_and_rolls_back(){
        let (_dir,path)=temp_db();
        let db=Database::open_empty_review(&path).unwrap();
        let first=db.create_book(&sample_input()).unwrap();let second=db.create_book(&sample_input()).unwrap();
        assert!(db.review_artwork_target(&first.book.id,Some(&second.pages[0].id)).is_err());
        assert!(db.review_artwork_target("missing",None).is_err());
        let record_bytes=tiny_png_bytes();let record=review_asset(&record_bytes);
        let target=db.review_artwork_target(&first.book.id,None).unwrap();
        let mut bad=record.clone();bad.sha256="0".repeat(64);
        assert!(db.assign_review_artwork(&target,false,&bad,&record_bytes).is_err());
        let bad_bytes=b"fake image";let bad_record=review_asset(bad_bytes);
        assert!(db.assign_review_artwork(&target,false,&bad_record,bad_bytes).is_err());
        let prior=db.assign_review_artwork(&target,false,&record,&record_bytes).unwrap();
        let dest=db.book_assets_dir(&first.book.id).unwrap();
        let before=fs::read_dir(&dest).unwrap().count();
        {
            let conn=db.lock().unwrap();
            conn.execute_batch("CREATE TRIGGER review_test_fail BEFORE INSERT ON review_artwork_assignments BEGIN SELECT RAISE(ABORT,'fixture fail'); END;").unwrap();
        }
        assert!(db.assign_review_artwork(&prior,true,&record,&record_bytes).is_err());
        assert_eq!(db.review_artwork_target(&first.book.id,None).unwrap(),prior);
        assert_eq!(fs::read_dir(&dest).unwrap().count(),before);
        let (_seed_dir,seed)=temp_db();
        let sample_db=Database::open(&seed).unwrap();
        let sample=sample_db.list_books().unwrap();
        assert!(sample_db.review_artwork_target(&sample[0].id,None).is_err());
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
        assert_eq!(user_version, CURRENT_SCHEMA_VERSION);
        let book = db.get_book("b1").expect("old book preserved");
        assert_eq!(book.book.written_pages, 1);
        assert_eq!(book.book.cover_color, DEFAULT_COVER_COLOR);
        assert_eq!(book.book.cover_image, None);
        assert_eq!(book.book.cover_alt, "");
        assert_eq!(book.book.dedication, "");
        assert_eq!(book.book.credits, "");
        assert_eq!(book.pages[0].text, "Hello");
        assert_eq!(book.pages[0].text_align, "left");
        assert_eq!(book.pages[0].font_size, "md");
        assert_eq!(book.pages[0].layout, "art-top");
        assert_eq!(book.pages[0].image_file, None);
        assert_eq!(book.pages[0].image_alt, "");
        assert_eq!(book.pages[0].caption, "");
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
        assert_eq!(user_version, CURRENT_SCHEMA_VERSION);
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
        assert_eq!(uv, CURRENT_SCHEMA_VERSION);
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
                caption: String::new(),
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
                dedication: "".into(),
                credits: "".into(),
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
                dedication: "".into(),
                credits: "".into(),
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
                dedication: "".into(),
                credits: "".into(),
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
                dedication: "".into(),
                credits: "".into(),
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

    #[test]
    fn move_page_reorders_preserving_uuids_and_assets_and_blocks_sample() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db_path(dir.path())).unwrap();
        let sample_id = db
            .list_books()
            .unwrap()
            .into_iter()
            .find(|b| b.is_sample)
            .unwrap()
            .id;
        let sample_pages = db.get_book(&sample_id).unwrap().pages;
        assert!(db.move_page(&sample_id, &sample_pages[0].id, 2).is_err());

        let created = db
            .create_book(&NewBookInput {
                title: "Reorder Fixture".into(),
                author: "Jordan".into(),
                age_band: "4-7".into(),
                page_count: 4,
                trim: TRIM_SQUARE_8X8.into(),
            })
            .unwrap();
        let bid = &created.book.id;
        let ids: Vec<String> = created.pages.iter().map(|p| p.id.clone()).collect();
        let png_path = dir.path().join("p1.png");
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([20, 120, 200, 255]));
        let mut cursor = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cursor, image::ImageFormat::Png)
            .unwrap();
        fs::write(&png_path, cursor.into_inner()).unwrap();
        db.set_page_image(bid, &ids[0], &png_path).unwrap();

        let moved_fwd = db.move_page(bid, &ids[0], 4).unwrap();
        let fwd_ids: Vec<&str> = moved_fwd.pages.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(fwd_ids, vec![ids[1].as_str(), ids[2].as_str(), ids[3].as_str(), ids[0].as_str()]);
        assert!(moved_fwd.pages[3].image_file.is_some());

        let moved_back = db.move_page(bid, &ids[0], 2).unwrap();
        let back_ids: Vec<&str> = moved_back.pages.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(back_ids, vec![ids[1].as_str(), ids[0].as_str(), ids[2].as_str(), ids[3].as_str()]);
        assert!(moved_back.pages[1].image_file.is_some());

        assert!(db.move_page(bid, &ids[0], 0).is_err());
        assert!(db.move_page(bid, &ids[0], 5).is_err());
    }

    #[test]
    fn apply_manuscript_pages_is_atomic_on_error_and_blocks_sample() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db_path(dir.path())).unwrap();
        let sample_id = db
            .list_books()
            .unwrap()
            .into_iter()
            .find(|b| b.is_sample)
            .unwrap()
            .id;
        assert!(
            db.apply_manuscript_pages(&sample_id, &["Blocked.".into()])
                .unwrap_err()
                .contains("read-only")
        );

        let created = db.create_book(&sample_input()).unwrap();
        let bid = &created.book.id;
        let orig_ids: Vec<String> = created.pages.iter().map(|p| p.id.clone()).collect();
        db.save_page_text(bid, &orig_ids[0], "", "Original page 1").unwrap();

        // Invalid page 3 rejects the whole batch with zero partial writes.
        let bad = vec![
            "New page 1".into(),
            "New page 2".into(),
            "<script>bad()</script>".into(),
        ];
        assert!(db.apply_manuscript_pages(bid, &bad).is_err());
        let unchanged = db.get_book(bid).unwrap();
        assert_eq!(unchanged.pages.len(), 6);
        assert_eq!(unchanged.pages[0].text, "Original page 1");
        assert_eq!(unchanged.pages[1].text, "");

        // Valid 8-page batch grows atomically while preserving existing 6 page UUIDs.
        let good: Vec<String> = (1..=8).map(|n| format!("Verbatim page {n}.")).collect();
        let grown = db.apply_manuscript_pages(bid, &good).unwrap();
        assert_eq!(grown.book.page_count, 8);
        assert_eq!(grown.pages.len(), 8);
        assert_eq!(&grown.pages[0..6].iter().map(|p| p.id.clone()).collect::<Vec<_>>(), &orig_ids);
        assert_eq!(grown.pages[7].text, "Verbatim page 8.");
    }

    #[test]
    fn migrates_v3_schema_to_v4_preserving_books_and_persists_reader_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = db_path(dir.path());
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 INSERT INTO meta VALUES ('sample_seeded', '1');
                 CREATE TABLE books (
                   id TEXT PRIMARY KEY, title TEXT NOT NULL, author TEXT NOT NULL,
                   age_band TEXT NOT NULL, page_count INTEGER NOT NULL, trim TEXT NOT NULL,
                   cover_color TEXT NOT NULL DEFAULT '#8c3f1d', cover_image TEXT,
                   cover_alt TEXT NOT NULL DEFAULT '', is_sample INTEGER NOT NULL DEFAULT 0,
                   created_at TEXT NOT NULL, updated_at TEXT NOT NULL
                 );
                 CREATE TABLE pages (
                   page_uuid TEXT PRIMARY KEY,
                   book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
                   position INTEGER NOT NULL, text TEXT NOT NULL,
                   text_align TEXT NOT NULL DEFAULT 'left', font_size TEXT NOT NULL DEFAULT 'md',
                   layout TEXT NOT NULL DEFAULT 'art-top', image_file TEXT,
                   image_alt TEXT NOT NULL DEFAULT '', image_fit TEXT NOT NULL DEFAULT 'contain',
                   audio_file TEXT, UNIQUE(book_id, position)
                 );
                 INSERT INTO books VALUES ('v3b', 'Old Book', 'Author', '7-9', 4, 'square-8x8', '#8c3f1d', NULL, '', 0, '1', '1');
                 INSERT INTO pages VALUES ('v3p1', 'v3b', 1, 'Author exact text.', 'left', 'md', 'art-top', NULL, 'alt only', 'contain', NULL);
                 INSERT INTO pages VALUES ('v3p2', 'v3b', 2, 'Two.', 'left', 'md', 'art-top', NULL, '', 'contain', NULL);
                 INSERT INTO pages VALUES ('v3p3', 'v3b', 3, 'Three.', 'left', 'md', 'art-top', NULL, '', 'contain', NULL);
                 INSERT INTO pages VALUES ('v3p4', 'v3b', 4, 'Four.', 'left', 'md', 'art-top', NULL, '', 'contain', NULL);
                 PRAGMA user_version = 3;",
            )
            .unwrap();
        }

        let db = Database::open(&path).unwrap();
        let ver: i64 = db
            .lock()
            .unwrap()
            .query_row("PRAGMA user_version;", [], |row| row.get(0))
            .unwrap();
        assert_eq!(ver, 4);

        let book = db.get_book("v3b").unwrap();
        assert_eq!(book.book.dedication, "");
        assert_eq!(book.book.credits, "");
        assert_eq!(book.pages[0].text, "Author exact text.");
        assert_eq!(book.pages[0].image_alt, "alt only");
        assert_eq!(book.pages[0].caption, "");

        db.save_reader_state("v3b", "cover", "Cover private note", r#"[{"points":[{"x":0.1,"y":0.2}]}]"#)
            .unwrap();
        db.save_reader_state("v3b", "v3p1", "Page 1 private note", "[]")
            .unwrap();
        drop(db);

        let reopened = Database::open(&path).unwrap();
        let states = reopened.list_reader_state("v3b").unwrap();
        assert_eq!(states.len(), 2);
        assert_eq!(states[0].page_key, "cover");
        assert_eq!(states[0].note_text, "Cover private note");
        assert_eq!(states[1].page_key, "v3p1");
        assert_eq!(states[1].note_text, "Page 1 private note");
    }

    #[test]
    fn rejects_future_schema_version_without_downgrading() {
        let (_dir, path) = temp_db();
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA user_version = 99;").unwrap();
        }
        let err = match Database::open(&path) {
            Ok(_) => panic!("expected future schema version to be rejected"),
            Err(e) => e,
        };
        assert!(
            err.contains("newer schema version"),
            "unexpected error: {err}"
        );
        let conn = Connection::open(&path).unwrap();
        let ver: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 99);
    }

    #[test]
    fn studio_config_defaults_off_validates_and_persists_scene_prompts_without_touching_story_text() {
        let (_dir, path) = temp_db();
        let db = Database::open(&path).expect("open");
        let created = db.create_book(&sample_input()).expect("create");
        let bid = &created.book.id;
        let p1 = &created.pages[0].id;
        db.save_page_text(bid, p1, "", "Exact author sentence.").unwrap();

        let defaults = db.get_studio_config(bid).unwrap();
        assert!(!defaults.enabled);
        assert_eq!(defaults.provider, crate::studio::PROVIDER_DISABLED);

        assert!(db
            .save_studio_config(&crate::studio::SaveIllustrationSettingsInput {
                id: bid.clone(),
                enabled: true,
                provider: crate::studio::PROVIDER_DISABLED.into(),
                model: String::new(),
                character_sheet: String::new(),
                default_rights: "author-original".into(),
                content_notice: String::new(),
            })
            .is_err());

        let saved = db
            .save_studio_config(&crate::studio::SaveIllustrationSettingsInput {
                id: bid.clone(),
                enabled: true,
                provider: crate::studio::PROVIDER_LOCAL_PREVIEW.into(),
                model: "deterministic-preview-v1".into(),
                character_sheet: "Red scarf, round glasses".into(),
                default_rights: "synthetic-preview-not-for-publication".into(),
                content_notice: "Private QA draft".into(),
            })
            .unwrap();
        assert!(saved.enabled);
        assert_eq!(saved.model, "deterministic-preview-v1");

        db.save_scene_prompt(bid, None, "Cover composition note").unwrap();
        db.save_scene_prompt(bid, Some(p1), "Page 1 lighting note").unwrap();
        assert_eq!(db.list_scene_prompts(bid).unwrap().len(), 2);
        assert_eq!(db.get_book(bid).unwrap().pages[0].text, "Exact author sentence.");

        db.delete_page(bid, p1).unwrap();
        let remaining = db.list_scene_prompts(bid).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].target_key, "cover:");
        assert_eq!(remaining[0].prompt_text, "Cover composition note");
    }

    #[test]
    fn narration_meta_flags_stale_audio_after_text_edit_and_survives_reorder() {
        let (_dir, path) = temp_db();
        let db = Database::open(&path).expect("open");
        let created = db.create_book(&sample_input()).expect("create");
        let bid = &created.book.id;
        let p1 = &created.pages[0].id;
        db.save_page_text(bid, p1, "", "Initial line.").unwrap();

        let wav = b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00".to_vec();
        db.set_page_audio_bytes_in_mode(bid, p1, &wav, true).unwrap();

        let status = db.list_page_narration_status(bid).unwrap();
        let s1 = status.iter().find(|s| s.page_id == *p1).unwrap();
        assert!(s1.has_audio);
        assert_eq!(s1.source_kind, "recorded");
        assert!(!s1.is_stale);
        assert_eq!(s1.freshness, "current");

        db.move_page(bid, p1, 3).unwrap();
        let moved_status = db.list_page_narration_status(bid).unwrap();
        let sm = moved_status.iter().find(|s| s.page_id == *p1).unwrap();
        assert_eq!(sm.position, 3);
        assert!(sm.has_audio);
        assert!(!sm.is_stale);
        assert_eq!(sm.freshness, "current");

        db.save_page_text(bid, p1, "Initial line.", "Updated line.").unwrap();
        let stale_status = db.list_page_narration_status(bid).unwrap();
        let ss = stale_status.iter().find(|s| s.page_id == *p1).unwrap();
        assert!(ss.has_audio);
        assert!(ss.is_stale);
        assert_eq!(ss.freshness, "stale");

        db.set_page_audio_bytes_in_mode(bid, p1, &wav, true).unwrap();
        let fresh_status = db.list_page_narration_status(bid).unwrap();
        let sf = fresh_status.iter().find(|s| s.page_id == *p1).unwrap();
        assert!(!sf.is_stale);
        assert_eq!(sf.freshness, "current");
    }

    #[test]
    fn fail_first_mismatched_narration_pointer_and_normal_mode_sidecar_mutation() {
        let (_dir, path) = temp_db();
        let db = Database::open(&path).expect("open");
        let created = db.create_book(&sample_input()).expect("create");
        let bid = &created.book.id;
        let p1 = &created.pages[0].id;
        db.save_page_text(bid, p1, "", "Initial line.").unwrap();
        let wav = b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00".to_vec();
        let saved = db.set_page_audio_bytes(bid, p1, &wav).unwrap();
        let af = saved.audio_file.clone().unwrap();
        db.record_page_narration_meta(bid, p1, "other-stale-audio.wav", "windows-offline-tts", "Microsoft David", 1)
            .unwrap();
        db.save_page_text(bid, p1, "Initial line.", "Edited after audio.").unwrap();
        let status = db.list_page_narration_status(bid).unwrap();
        let s1 = status.iter().find(|s| s.page_id == *p1).unwrap();
        assert_eq!(s1.source_kind, "unverified", "mismatched pointer {af} leaked prior source_kind: {:?}", s1);
        assert_eq!(s1.voice_name, "", "mismatched pointer leaked prior voice_name");

        let (_dir2, path2) = temp_db();
        let db2 = Database::open(&path2).expect("open2");
        let c2 = db2.create_book(&sample_input()).expect("create2");
        db2.set_page_audio_bytes(&c2.book.id, &c2.pages[0].id, &wav).unwrap();
        let conn = db2.lock().unwrap();
        let has_meta: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='page_narration_meta')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!has_meta, "normal mode audio attach lazily created page_narration_meta sidecar table");
    }

    #[test]
    fn narration_cas_rejects_text_edit_replacement_delete_rollback_and_commits_valid() {
        let (_dir, path) = temp_db();
        let db = Database::open(&path).expect("open");
        let created = db.create_book(&sample_input()).expect("create");
        let bid = &created.book.id;
        let p1 = &created.pages[0].id;
        let p2 = &created.pages[1].id;
        let wav_old = b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00OLD1".to_vec();
        let wav_new = b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00NEW2".to_vec();
        let wav_third = b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00NEW3".to_vec();

        db.save_page_text(bid, p1, "", "Original sentence.").unwrap();
        let orig_sha = crate::studio::sha256_hex(b"Original sentence.");

        // 1. Valid initial atomic CAS commit writes both audio_file and page_narration_meta.
        let initial = db
            .attach_page_audio_bytes_cas(
                bid,
                p1,
                &wav_old,
                &orig_sha,
                None,
                Some(NarrationMetaWrite {
                    source_kind: "windows-offline-tts",
                    voice_name: "VoiceA",
                    speech_rate: 1,
                }),
            )
            .expect("valid initial CAS commit");
        let old_af = initial.audio_file.clone().unwrap();
        let assets_dir = db.book_assets_dir(bid).unwrap();
        assert!(assets_dir.join(&old_af).is_file());
        let st0 = db.list_page_narration_status(bid).unwrap();
        let s0 = st0.iter().find(|s| s.page_id == *p1).unwrap();
        assert_eq!(s0.freshness, "current");
        assert_eq!(s0.voice_name, "VoiceA");

        // 2. Concurrent text edit must reject CAS, preserve old audio + meta, and leave no orphan staged file.
        db.save_page_text(bid, p1, "Original sentence.", "Edited sentence.").unwrap();
        let count_before = std::fs::read_dir(&assets_dir).unwrap().count();
        let err_edit = db
            .attach_page_audio_bytes_cas(
                bid,
                p1,
                &wav_new,
                &orig_sha,
                Some(&old_af),
                Some(NarrationMetaWrite {
                    source_kind: "windows-offline-tts",
                    voice_name: "VoiceB",
                    speech_rate: 2,
                }),
            )
            .unwrap_err();
        assert!(err_edit.contains("text changed"));
        assert_eq!(db.get_book(bid).unwrap().pages[0].audio_file.as_deref(), Some(old_af.as_str()));
        assert!(assets_dir.join(&old_af).is_file());
        assert_eq!(std::fs::read_dir(&assets_dir).unwrap().count(), count_before);

        // 3. Concurrent audio replacement must reject stale prior pointer and preserve current audio + meta.
        let edited_sha = crate::studio::sha256_hex(b"Edited sentence.");
        let replaced = db.set_page_audio_bytes_in_mode(bid, p1, &wav_new, true).unwrap();
        let cur_af = replaced.audio_file.clone().unwrap();
        let count_before_rep = std::fs::read_dir(&assets_dir).unwrap().count();
        let err_rep = db
            .attach_page_audio_bytes_cas(
                bid,
                p1,
                &wav_third,
                &edited_sha,
                Some(&old_af),
                Some(NarrationMetaWrite {
                    source_kind: "windows-offline-tts",
                    voice_name: "VoiceC",
                    speech_rate: 0,
                }),
            )
            .unwrap_err();
        assert!(err_rep.contains("replaced"));
        assert_eq!(db.get_book(bid).unwrap().pages[0].audio_file.as_deref(), Some(cur_af.as_str()));
        assert_eq!(std::fs::read_dir(&assets_dir).unwrap().count(), count_before_rep);

        // 4. Metadata write failure must roll back pages.audio_file, keep prior file/meta, and clean ONLY staged file.
        {
            let conn = db.lock().unwrap();
            conn.execute_batch(
                "CREATE TRIGGER test_fail_narration_meta
                 BEFORE UPDATE ON page_narration_meta
                 BEGIN
                   SELECT RAISE(ABORT, 'simulated meta failure');
                 END;",
            )
            .unwrap();
        }
        let count_before_rb = std::fs::read_dir(&assets_dir).unwrap().count();
        let err_rb = db
            .attach_page_audio_bytes_cas(
                bid,
                p1,
                &wav_third,
                &edited_sha,
                Some(&cur_af),
                Some(NarrationMetaWrite {
                    source_kind: "windows-offline-tts",
                    voice_name: "VoiceFail",
                    speech_rate: 3,
                }),
            )
            .unwrap_err();
        assert!(err_rb.contains("simulated meta failure"), "unexpected error: {err_rb}");
        assert_eq!(db.get_book(bid).unwrap().pages[0].audio_file.as_deref(), Some(cur_af.as_str()));
        assert!(assets_dir.join(&cur_af).is_file());
        assert_eq!(std::fs::read_dir(&assets_dir).unwrap().count(), count_before_rb);
        let st_rb = db.list_page_narration_status(bid).unwrap();
        let s_rb = st_rb.iter().find(|s| s.page_id == *p1).unwrap();
        assert_eq!(s_rb.source_kind, "recorded");
        assert_eq!(s_rb.voice_name, "");

        // 5. Deleted page must reject CAS and leave no orphan file.
        db.delete_page(bid, p2).unwrap();
        let count_before_del = std::fs::read_dir(&assets_dir).unwrap().count();
        let empty_sha = crate::studio::sha256_hex(b"");
        let err_del = db
            .attach_page_audio_bytes_cas(
                bid,
                p2,
                &wav_third,
                &empty_sha,
                None,
                Some(NarrationMetaWrite {
                    source_kind: "windows-offline-tts",
                    voice_name: "VoiceD",
                    speech_rate: 0,
                }),
            )
            .unwrap_err();
        assert!(err_del.contains("not found"));
        assert_eq!(std::fs::read_dir(&assets_dir).unwrap().count(), count_before_del);
    }

    #[test]
    fn narration_status_marks_missing_meta_as_unverified_and_none_when_empty() {
        let (_dir, path) = temp_db();
        let db = Database::open(&path).expect("open");
        let created = db.create_book(&sample_input()).expect("create");
        let bid = &created.book.id;
        let p1 = &created.pages[0].id;
        let p2 = &created.pages[1].id;
        let wav = b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00".to_vec();
        db.set_page_audio_bytes(bid, p1, &wav).unwrap();
        let status = db.list_page_narration_status(bid).unwrap();
        let s1 = status.iter().find(|s| s.page_id == *p1).unwrap();
        let s2 = status.iter().find(|s| s.page_id == *p2).unwrap();
        assert_eq!(s1.freshness, "unverified");
        assert_eq!(s1.source_kind, "unverified");
        assert!(!s1.is_stale);
        assert_eq!(s2.freshness, "none");
        assert!(!s2.has_audio);
    }

    #[test]
    fn normal_mode_audio_attach_and_remove_creates_zero_sidecar_tables() {
        let (_dir, path) = temp_db();
        let db = Database::open(&path).expect("open");
        let created = db.create_book(&sample_input()).expect("create");
        let bid = &created.book.id;
        let p1 = &created.pages[0].id;
        let wav = b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00".to_vec();
        db.set_page_audio_bytes(bid, p1, &wav).unwrap();
        db.remove_page_audio(bid, p1).unwrap();
        let conn = db.lock().unwrap();
        for tbl in ["page_narration_meta", "book_studio_config", "page_scene_prompts"] {
            let exists: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
                    params![tbl],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(!exists, "normal mode created sidecar table {tbl}");
        }
        let ver: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(ver, 4);
    }
}
