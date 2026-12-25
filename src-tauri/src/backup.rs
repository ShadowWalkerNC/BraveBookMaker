//! `.pagemaster` v2 ZIP archive backup & restore (zero network).
//!
//! Includes book metadata, pages, cover/page images, audio, and private reader
//! notes/ink. Excludes review sidecar tables (artwork catalog provenance, scene
//! reference boards, studio provider config, scene prompt notes, and narration
//! revision metadata) until a versioned sidecar backup format is introduced.
//!
//! Archive layout:
//! - `manifest.json` (`Deflated`, max 4 MiB)
//! - `assets/cover.<ext>` (`Stored`, optional, max 10 MiB)
//! - `assets/<page_uuid>.<ext>` (`Stored`, optional per page, max 10 MiB)
//!
//! Import auto-detects `.pagemaster` ZIP vs legacy v1 `.json` publications and
//! enforces strict security limits before touching disk or SQLite.

use crate::db::{
    ArchiveBookImport, ArchivePageImport, ArchiveReaderStateImport, Database, MAX_AUDIO_BYTES,
    MAX_IMAGE_BYTES, MAX_PAGE_TEXT_BYTES, audio_ext_for_mime, ext_for_mime,
    is_safe_asset_filename, validate_audio_bytes, validate_image_bytes, write_file_atomic,
};
use crate::models::{
    AGE_BANDS, AUTHOR_MAX_CHARS, BookWithPages, MAX_READER_INK_BYTES, PAGE_COUNT_MAX,
    PAGE_COUNT_MIN, READER_NOTE_MAX_CHARS, TITLE_MAX_CHARS, validate_caption, validate_cover_alt,
    validate_cover_color, validate_credits, validate_dedication, validate_formatting,
    validate_image_fit, validate_layout, validate_trim,
};
use crate::publication::{
    self, MAX_PACKAGE_BYTES, MAX_TIMESTAMP_LEN, blank, contains_markup, valid_identifier,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub(crate) const ARCHIVE_FORMAT_ID: &str = "pagemaster-archive";
pub(crate) const ARCHIVE_FORMAT_VERSION: u8 = 2;
pub(crate) const MAX_ARCHIVE_BYTES: usize = 150 * 1024 * 1024;
pub(crate) const MAX_ZIP_ENTRIES: usize = 196;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ArchiveReaderState {
    page_key: String,
    #[serde(default)]
    note_text: String,
    #[serde(default = "default_ink_json")]
    ink_json: String,
}

fn default_ink_json() -> String {
    "[]".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ArchiveManifest {
    format: String,
    version: u8,
    book: ArchiveBookMeta,
    pages: Vec<ArchivePageMeta>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    reader_state: Vec<ArchiveReaderState>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ArchiveBookMeta {
    id: String,
    title: String,
    author: String,
    age_band: String,
    trim: String,
    cover_color: String,
    cover_image: Option<String>,
    cover_alt: String,
    #[serde(default)]
    dedication: String,
    #[serde(default)]
    credits: String,
    created_at: String,
    updated_at: String,
}

fn default_image_fit() -> String {
    "contain".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ArchivePageMeta {
    id: String,
    text: String,
    text_align: String,
    font_size: String,
    layout: String,
    image: Option<String>,
    image_alt: String,
    #[serde(default)]
    caption: String,
    #[serde(default = "default_image_fit")]
    image_fit: String,
    #[serde(default)]
    audio: Option<String>,
}

fn is_safe_archive_asset_path(path: &str) -> bool {
    if path.starts_with('/')
        || path.contains('\\')
        || path.contains("..")
        || path.contains(':')
    {
        return false;
    }
    let Some(filename) = path.strip_prefix("assets/") else {
        return false;
    };
    is_safe_asset_filename(filename)
}

pub(crate) fn encode_backup(db: &Database, source: &BookWithPages) -> Result<Vec<u8>, String> {
    // Enforce complete book/page validation before building the archive.
    let _ = publication::from_book(source)?;

    let book = &source.book;
    let mut ordered: Vec<_> = source.pages.iter().collect();
    ordered.sort_unstable_by_key(|p| p.position);

    let mut asset_entries: Vec<(String, Vec<u8>)> = Vec::new();

    let cover_image_rel = if let Some((mime, bytes)) = db.read_cover_image_bytes(&book.id)? {
        if bytes.len() as u64 > MAX_IMAGE_BYTES {
            return Err("Cover image exceeds the 10 MiB limit.".into());
        }
        let ext = ext_for_mime(&mime)
            .ok_or_else(|| "Unsupported cover image format for backup.".to_string())?;
        let rel = format!("assets/cover.{ext}");
        asset_entries.push((rel.clone(), bytes));
        Some(rel)
    } else {
        None
    };

    let mut page_metas = Vec::with_capacity(ordered.len());
    for page in ordered {
        let page_image_rel =
            if let Some((mime, bytes)) = db.read_page_image_bytes(&book.id, &page.id)? {
                if bytes.len() as u64 > MAX_IMAGE_BYTES {
                    return Err(format!(
                        "Page {} image exceeds the 10 MiB limit.",
                        page.position
                    ));
                }
                let ext = ext_for_mime(&mime)
                    .ok_or_else(|| "Unsupported page image format for backup.".to_string())?;
                let rel = format!("assets/{}.{ext}", page.id);
                asset_entries.push((rel.clone(), bytes));
                Some(rel)
            } else {
                None
            };

        let page_audio_rel =
            if let Some((mime, bytes)) = db.read_page_audio_bytes(&book.id, &page.id)? {
                if bytes.len() as u64 > MAX_AUDIO_BYTES {
                    return Err(format!(
                        "Page {} audio exceeds the 15 MiB limit.",
                        page.position
                    ));
                }
                let ext = audio_ext_for_mime(&mime)
                    .ok_or_else(|| "Unsupported page audio format for backup.".to_string())?;
                let rel = format!("assets/{}-audio.{ext}", page.id);
                asset_entries.push((rel.clone(), bytes));
                Some(rel)
            } else {
                None
            };

        page_metas.push(ArchivePageMeta {
            id: page.id.clone(),
            text: page.text.clone(),
            text_align: page.text_align.clone(),
            font_size: page.font_size.clone(),
            layout: page.layout.clone(),
            image: page_image_rel,
            image_alt: page.image_alt.clone(),
            caption: page.caption.clone(),
            image_fit: page.image_fit.clone(),
            audio: page_audio_rel,
        });
    }

    let reader_state = db
        .list_reader_state(&book.id)?
        .into_iter()
        .map(|s| ArchiveReaderState {
            page_key: s.page_key,
            note_text: s.note_text,
            ink_json: s.ink_json,
        })
        .collect();

    let manifest = ArchiveManifest {
        format: ARCHIVE_FORMAT_ID.to_string(),
        version: ARCHIVE_FORMAT_VERSION,
        book: ArchiveBookMeta {
            id: book.id.clone(),
            title: book.title.clone(),
            author: book.author.clone(),
            age_band: book.age_band.clone(),
            trim: book.trim.clone(),
            cover_color: book.cover_color.clone(),
            cover_image: cover_image_rel,
            cover_alt: book.cover_alt.clone(),
            dedication: book.dedication.clone(),
            credits: book.credits.clone(),
            created_at: book.created_at.clone(),
            updated_at: book.updated_at.clone(),
        },
        pages: page_metas,
        reader_state,
    };

    let mut manifest_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| format!("Could not encode backup manifest: {e}"))?;
    manifest_bytes.push(b'\n');
    if manifest_bytes.len() > MAX_PACKAGE_BYTES {
        return Err("Backup manifest exceeds the 4 MiB limit.".into());
    }

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);

        zip.start_file("manifest.json", deflated)
            .map_err(|e| format!("Could not write backup manifest: {e}"))?;
        zip.write_all(&manifest_bytes)
            .map_err(|e| format!("Could not write backup manifest: {e}"))?;

        for (rel_path, bytes) in asset_entries {
            zip.start_file(&rel_path, stored)
                .map_err(|e| format!("Could not write backup asset {rel_path}: {e}"))?;
            zip.write_all(&bytes)
                .map_err(|e| format!("Could not write backup asset {rel_path}: {e}"))?;
        }

        zip.finish()
            .map_err(|e| format!("Could not finalize backup archive: {e}"))?;
    }

    let out = cursor.into_inner();
    if out.len() > MAX_ARCHIVE_BYTES {
        return Err("Backup archive exceeds the 150 MiB limit.".into());
    }
    Ok(out)
}

pub(crate) fn save_backup_to_path(
    db: &Database,
    source: &BookWithPages,
    path: &Path,
) -> Result<(), String> {
    let bytes = encode_backup(db, source)?;
    write_file_atomic(path, &bytes)
}

pub(crate) fn import_backup_from_bytes(
    db: &Database,
    bytes: &[u8],
) -> Result<BookWithPages, String> {
    if bytes.len() > MAX_ARCHIVE_BYTES {
        return Err("Backup file exceeds the 150 MiB limit.".into());
    }
    // Auto-detect ZIP archive (.pagemaster) vs legacy v1 JSON.
    if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
        import_zip_archive(db, bytes)
    } else {
        let pub_data = publication::decode(bytes)?;
        db.import_publication(&pub_data)
    }
}

pub(crate) fn import_backup_from_path(
    db: &Database,
    path: &Path,
) -> Result<BookWithPages, String> {
    let file = File::open(path).map_err(|e| format!("Could not open backup file: {e}"))?;
    let mut bytes = Vec::new();
    file.take((MAX_ARCHIVE_BYTES as u64) + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Could not read backup file: {e}"))?;
    if bytes.len() > MAX_ARCHIVE_BYTES {
        return Err("Backup file exceeds the 150 MiB limit.".into());
    }
    import_backup_from_bytes(db, &bytes)
}

fn read_u16_le(buf: &[u8], offset: usize) -> Option<u16> {
    buf.get(offset..offset + 2)
        .and_then(|s| s.try_into().ok())
        .map(u16::from_le_bytes)
}

fn read_u32_le(buf: &[u8], offset: usize) -> Option<u32> {
    buf.get(offset..offset + 4)
        .and_then(|s| s.try_into().ok())
        .map(u32::from_le_bytes)
}

fn read_u64_le(buf: &[u8], offset: usize) -> Option<u64> {
    buf.get(offset..offset + 8)
        .and_then(|s| s.try_into().ok())
        .map(u64::from_le_bytes)
}

/// Walk the raw ZIP Central Directory before `ZipArchive::new` (whose internal
/// `IndexMap` silently overwrites duplicate entry names).
fn validate_zip_central_directory(zip_bytes: &[u8]) -> Result<(), String> {
    let max_start = zip_bytes
        .len()
        .checked_sub(22)
        .ok_or_else(|| "Could not open backup archive: truncated ZIP file.".to_string())?;
    let min_start = zip_bytes.len().saturating_sub(22 + 65_535);

    let mut eocd_pos = None;
    for pos in (min_start..=max_start).rev() {
        if &zip_bytes[pos..pos + 4] == b"PK\x05\x06" {
            let comment_len = read_u16_le(zip_bytes, pos + 20).unwrap_or(0) as usize;
            if pos + 22 + comment_len == zip_bytes.len() {
                eocd_pos = Some(pos);
                break;
            }
        }
    }
    let eocd_pos = eocd_pos
        .ok_or_else(|| "Could not open backup archive: missing end of central directory.".to_string())?;

    let disk_num = read_u16_le(zip_bytes, eocd_pos + 4).unwrap_or(u16::MAX);
    let cd_disk = read_u16_le(zip_bytes, eocd_pos + 6).unwrap_or(u16::MAX);
    if disk_num != 0 || cd_disk != 0 {
        return Err("Multi-disk ZIP backups are not supported.".into());
    }

    let entries_on_disk16 = read_u16_le(zip_bytes, eocd_pos + 8).unwrap_or(0);
    let entries_total16 = read_u16_le(zip_bytes, eocd_pos + 10).unwrap_or(0);
    let cd_size32 = read_u32_le(zip_bytes, eocd_pos + 12).unwrap_or(0);
    let cd_offset32 = read_u32_le(zip_bytes, eocd_pos + 16).unwrap_or(0);

    let (entries_on_disk, entries_total, cd_size, cd_offset, cd_limit) =
        if entries_on_disk16 == u16::MAX
            || entries_total16 == u16::MAX
            || cd_size32 == u32::MAX
            || cd_offset32 == u32::MAX
        {
            if eocd_pos < 20 || &zip_bytes[eocd_pos - 20..eocd_pos - 16] != b"PK\x06\x07" {
                return Err("Could not open backup archive: missing ZIP64 locator.".into());
            }
            let z64_offset = read_u64_le(zip_bytes, eocd_pos - 12)
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| "Invalid ZIP64 end of central directory offset.".to_string())?;
            if z64_offset
                .checked_add(56)
                .is_none_or(|end| end > eocd_pos - 20)
                || &zip_bytes[z64_offset..z64_offset + 4] != b"PK\x06\x06"
            {
                return Err("Invalid ZIP64 end of central directory.".into());
            }
            let z64_disk_num = read_u32_le(zip_bytes, z64_offset + 16).unwrap_or(u32::MAX);
            let z64_cd_disk = read_u32_le(zip_bytes, z64_offset + 20).unwrap_or(u32::MAX);
            if z64_disk_num != 0 || z64_cd_disk != 0 {
                return Err("Multi-disk ZIP backups are not supported.".into());
            }
            let z64_entries_disk = read_u64_le(zip_bytes, z64_offset + 24).unwrap_or(0);
            let z64_entries_total = read_u64_le(zip_bytes, z64_offset + 32).unwrap_or(0);
            let z64_cd_size = read_u64_le(zip_bytes, z64_offset + 40).unwrap_or(0);
            let z64_cd_offset = read_u64_le(zip_bytes, z64_offset + 48).unwrap_or(0);
            (
                z64_entries_disk,
                z64_entries_total,
                z64_cd_size,
                z64_cd_offset,
                z64_offset,
            )
        } else {
            (
                entries_on_disk16 as u64,
                entries_total16 as u64,
                cd_size32 as u64,
                cd_offset32 as u64,
                eocd_pos,
            )
        };

    if entries_on_disk != entries_total {
        return Err("Malformed ZIP central directory entry count.".into());
    }
    if entries_total > MAX_ZIP_ENTRIES as u64 {
        return Err(format!(
            "Backup archive contains too many entries (max {MAX_ZIP_ENTRIES})."
        ));
    }

    let cd_start = usize::try_from(cd_offset)
        .map_err(|_| "Invalid ZIP central directory offset.".to_string())?;
    let cd_len = usize::try_from(cd_size)
        .map_err(|_| "Invalid ZIP central directory size.".to_string())?;
    let cd_end = cd_start
        .checked_add(cd_len)
        .ok_or_else(|| "Invalid ZIP central directory bounds.".to_string())?;
    if cd_end > cd_limit {
        return Err("Malformed ZIP central directory bounds.".into());
    }

    let mut pos = cd_start;
    let mut seen_names: HashSet<&str> = HashSet::with_capacity(entries_total as usize);
    for _ in 0..entries_total {
        if pos.checked_add(46).is_none_or(|end| end > cd_end)
            || &zip_bytes[pos..pos + 4] != b"PK\x01\x02"
        {
            return Err("Malformed ZIP central directory header.".into());
        }
        let fname_len = read_u16_le(zip_bytes, pos + 28).unwrap_or(0) as usize;
        let extra_len = read_u16_le(zip_bytes, pos + 30).unwrap_or(0) as usize;
        let comment_len = read_u16_le(zip_bytes, pos + 32).unwrap_or(0) as usize;
        let fname_start = pos + 46;
        let fname_end = fname_start
            .checked_add(fname_len)
            .ok_or_else(|| "Malformed ZIP entry name length.".to_string())?;
        let next_pos = fname_end
            .checked_add(extra_len)
            .and_then(|v| v.checked_add(comment_len))
            .ok_or_else(|| "Malformed ZIP central directory entry length.".to_string())?;
        if next_pos > cd_end {
            return Err("Malformed ZIP central directory entry bounds.".into());
        }
        let name = std::str::from_utf8(&zip_bytes[fname_start..fname_end])
            .map_err(|_| "Backup archive entry name is not valid UTF-8.".to_string())?;
        if !seen_names.insert(name) {
            return Err(format!("Archive contains duplicate entry: {name}"));
        }
        pos = next_pos;
    }
    if pos != cd_end {
        return Err("Malformed ZIP central directory trailing bytes.".into());
    }
    Ok(())
}

fn import_zip_archive(db: &Database, zip_bytes: &[u8]) -> Result<BookWithPages, String> {
    db.import_archive_book(&decode_zip_archive(zip_bytes)?.0)
}

pub(crate) fn decode_zip_archive(zip_bytes: &[u8]) -> Result<(ArchiveBookImport, u64), String> {
    if zip_bytes.len() > MAX_ARCHIVE_BYTES { return Err("Backup file exceeds the 150 MiB limit.".into()); }
    validate_zip_central_directory(zip_bytes)?;
    let mut archive = ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|e| format!("Could not open backup archive: {e}"))?;
    if archive.len() > MAX_ZIP_ENTRIES {
        return Err(format!(
            "Backup archive contains too many entries (max {MAX_ZIP_ENTRIES})."
        ));
    }

    let mut seen_names: HashSet<String> = HashSet::with_capacity(archive.len());
    let mut manifest_bytes: Option<Vec<u8>> = None;
    let mut assets: HashMap<String, Vec<u8>> = HashMap::new();
    let mut cumulative_decompressed: u64 = 0;

    for idx in 0..archive.len() {
        let entry = archive
            .by_index(idx)
            .map_err(|e| format!("Could not read backup entry: {e}"))?;
        let name = entry.name().to_string();

        if entry.is_dir() {
            return Err("Backup archive contains unexpected directory entries.".into());
        }
        if !seen_names.insert(name.clone()) {
            return Err(format!("Backup archive contains duplicate entry: {name}"));
        }

        if name == "manifest.json" {
            let mut buf = Vec::new();
            entry
                .take((MAX_PACKAGE_BYTES as u64) + 1)
                .read_to_end(&mut buf)
                .map_err(|e| format!("Could not read backup manifest: {e}"))?;
            if buf.len() > MAX_PACKAGE_BYTES {
                return Err("Backup manifest exceeds the 4 MiB limit.".into());
            }
            cumulative_decompressed += buf.len() as u64;
            if cumulative_decompressed > MAX_ARCHIVE_BYTES as u64 {
                return Err("Backup archive exceeds the 150 MiB decompressed size limit.".into());
            }
            manifest_bytes = Some(buf);
        } else if is_safe_archive_asset_path(&name) {
            let mut buf = Vec::new();
            entry
                .take(MAX_IMAGE_BYTES + 1)
                .read_to_end(&mut buf)
                .map_err(|e| format!("Could not read backup asset {name}: {e}"))?;
            if buf.len() as u64 > MAX_IMAGE_BYTES {
                return Err(format!("Backup asset {name} exceeds the 10 MiB limit."));
            }
            cumulative_decompressed += buf.len() as u64;
            if cumulative_decompressed > MAX_ARCHIVE_BYTES as u64 {
                return Err("Backup archive exceeds the 150 MiB decompressed size limit.".into());
            }
            assets.insert(name, buf);
        } else {
            return Err(format!(
                "Backup archive contains unsafe or unexpected entry path: {name}"
            ));
        }
    }

    let manifest_bytes =
        manifest_bytes.ok_or_else(|| "Backup archive is missing manifest.json.".to_string())?;
    let manifest: ArchiveManifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| format!("Could not read backup manifest JSON: {e}"))?;

    // Validate all manifest fields before touching disk or SQLite.
    if manifest.format != ARCHIVE_FORMAT_ID {
        return Err("This file is not a Pagemaster archive backup.".into());
    }
    if manifest.version != ARCHIVE_FORMAT_VERSION {
        return Err(format!(
            "Unsupported Pagemaster archive version: {}.",
            manifest.version
        ));
    }
    if !valid_identifier(&manifest.book.id) {
        return Err("Backup manifest has an invalid book ID.".into());
    }
    if manifest.book.created_at.len() > MAX_TIMESTAMP_LEN
        || manifest.book.updated_at.len() > MAX_TIMESTAMP_LEN
    {
        return Err("Book timestamps are too long.".into());
    }
    let title = manifest.book.title.trim();
    if title.is_empty() || title.chars().count() > TITLE_MAX_CHARS || contains_markup(title) {
        return Err("Book title must be plain text (1–120 characters).".into());
    }
    let author = manifest.book.author.trim();
    if author.is_empty() || author.chars().count() > AUTHOR_MAX_CHARS || contains_markup(author) {
        return Err("Author must be plain text (1–120 characters).".into());
    }
    if !AGE_BANDS.contains(&manifest.book.age_band.as_str()) {
        return Err(format!("Age band must be one of {}.", AGE_BANDS.join(", ")));
    }
    validate_trim(&manifest.book.trim)?;
    let normalized_color = validate_cover_color(&manifest.book.cover_color)?;
    validate_cover_alt(&manifest.book.cover_alt)?;
    validate_dedication(&manifest.book.dedication)?;
    validate_credits(&manifest.book.credits)?;

    let page_count = i64::try_from(manifest.pages.len()).unwrap_or(i64::MAX);
    if !(PAGE_COUNT_MIN..=PAGE_COUNT_MAX).contains(&page_count) {
        return Err(format!(
            "Book must contain between {PAGE_COUNT_MIN} and {PAGE_COUNT_MAX} pages."
        ));
    }

    let mut referenced_assets: HashSet<String> = HashSet::new();

    let cover_image_data = if let Some(ref cover_path) = manifest.book.cover_image {
        if !is_safe_archive_asset_path(cover_path) {
            return Err(format!("Invalid cover asset path: {cover_path}"));
        }
        referenced_assets.insert(cover_path.clone());
        let raw = assets
            .get(cover_path)
            .ok_or_else(|| format!("Backup archive is missing cover asset: {cover_path}"))?;
        let ext = validate_image_bytes(raw)?;
        Some((ext.to_string(), raw.clone()))
    } else {
        None
    };

    let mut seen_page_ids = HashSet::with_capacity(manifest.pages.len());
    let mut imported_pages = Vec::with_capacity(manifest.pages.len());

    for (index, page) in manifest.pages.iter().enumerate() {
        let number = index + 1;
        if !valid_identifier(&page.id) {
            return Err(format!("Page {number} is missing a valid stable ID."));
        }
        if !seen_page_ids.insert(page.id.as_str()) {
            return Err(format!("Page {number} has a duplicate page ID."));
        }
        if blank(&page.text) {
            return Err(format!("Page {number} is missing story text."));
        }
        if page.text.len() > MAX_PAGE_TEXT_BYTES {
            return Err(format!("Page {number} exceeds the 32 KiB text limit."));
        }
        if contains_markup(&page.text) {
            return Err(format!(
                "Page {number} contains markup. Import accepts plain story text only."
            ));
        }
        validate_formatting(&page.text_align, &page.font_size, &page.image_alt)
            .map_err(|e| format!("Page {number}: {e}"))?;
        validate_caption(&page.caption).map_err(|e| format!("Page {number}: {e}"))?;
        validate_layout(&page.layout).map_err(|e| format!("Page {number}: {e}"))?;
        validate_image_fit(&page.image_fit).map_err(|e| format!("Page {number}: {e}"))?;

        let page_image_data = if let Some(ref img_path) = page.image {
            if !is_safe_archive_asset_path(img_path) {
                return Err(format!("Page {number} has invalid asset path: {img_path}"));
            }
            if !referenced_assets.insert(img_path.clone()) {
                return Err(format!(
                    "Page {number} references duplicate asset path: {img_path}"
                ));
            }
            let raw = assets
                .get(img_path)
                .ok_or_else(|| format!("Backup archive is missing asset: {img_path}"))?;
            let ext = validate_image_bytes(raw)?;
            Some((ext.to_string(), raw.clone()))
        } else {
            None
        };

        let page_audio_data = if let Some(ref audio_path) = page.audio {
            if !is_safe_archive_asset_path(audio_path) {
                return Err(format!("Page {number} has invalid audio path: {audio_path}"));
            }
            if !referenced_assets.insert(audio_path.clone()) {
                return Err(format!(
                    "Page {number} references duplicate audio path: {audio_path}"
                ));
            }
            let raw = assets
                .get(audio_path)
                .ok_or_else(|| format!("Backup archive is missing audio asset: {audio_path}"))?;
            let (ext, _mime) = validate_audio_bytes(raw)?;
            Some((ext.to_string(), raw.clone()))
        } else {
            None
        };

        imported_pages.push(ArchivePageImport {
            id: page.id.clone(),
            text: page.text.clone(),
            text_align: page.text_align.clone(),
            font_size: page.font_size.clone(),
            layout: page.layout.clone(),
            image_alt: page.image_alt.clone(),
            caption: page.caption.clone(),
            image_fit: page.image_fit.clone(),
            image: page_image_data,
            audio: page_audio_data,
        });
    }

    for extra_asset in assets.keys() {
        if !referenced_assets.contains(extra_asset) {
            return Err(format!(
                "Backup archive contains unreferenced asset: {extra_asset}"
            ));
        }
    }

    let mut imported_reader_state = Vec::with_capacity(manifest.reader_state.len());
    for rs in manifest.reader_state {
        if rs.page_key != "cover" && !seen_page_ids.contains(rs.page_key.as_str()) {
            continue;
        }
        if rs.note_text.chars().count() > READER_NOTE_MAX_CHARS {
            return Err("Backup private reader note exceeds the 4000-character limit.".into());
        }
        if rs.ink_json.len() > MAX_READER_INK_BYTES {
            return Err("Backup private reader ink exceeds the 256 KiB per-page limit.".into());
        }
        let parsed: serde_json::Value = serde_json::from_str(&rs.ink_json)
            .map_err(|_| "Backup private reader ink must be valid JSON.".to_string())?;
        if !parsed.is_array() {
            return Err("Backup private reader ink must be a JSON array.".into());
        }
        imported_reader_state.push(ArchiveReaderStateImport {
            page_key: rs.page_key,
            note_text: rs.note_text,
            ink_json: rs.ink_json,
        });
    }

    let import = ArchiveBookImport {
        id: manifest.book.id,
        title: manifest.book.title,
        author: manifest.book.author,
        age_band: manifest.book.age_band,
        trim: manifest.book.trim,
        cover_color: normalized_color,
        cover_alt: manifest.book.cover_alt,
        dedication: manifest.book.dedication,
        credits: manifest.book.credits,
        created_at: manifest.book.created_at,
        updated_at: manifest.book.updated_at,
        cover_image: cover_image_data,
        pages: imported_pages,
        reader_state: imported_reader_state,
    };

    Ok((import, cumulative_decompressed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{self, Database};
    use crate::models::{
        NewBookInput, PAGE_LAYOUTS, SavePageInput, TRIM_PORTRAIT_85X11, TRIM_SQUARE_8X8,
        TRIM_TRADE_6X9, UpdateBookInput,
    };
    use std::fs;

    fn tiny_png(rgba: [u8; 4]) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba(rgba));
        let mut cursor = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cursor, image::ImageFormat::Png)
            .unwrap();
        cursor.into_inner()
    }

    fn tiny_jpg() -> Vec<u8> {
        let img = image::RgbImage::from_pixel(4, 4, image::Rgb([30, 140, 90]));
        let mut cursor = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut cursor, image::ImageFormat::Jpeg)
            .unwrap();
        cursor.into_inner()
    }

    fn build_custom_zip(entries: Vec<(&str, Vec<u8>)>) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zip = ZipWriter::new(&mut cursor);
            let deflated =
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            for (name, data) in entries {
                zip.start_file(name, deflated).unwrap();
                zip.write_all(&data).unwrap();
            }
            zip.finish().unwrap();
        }
        cursor.into_inner()
    }

    fn valid_manifest_json(book_id: &str, cover_image: Option<&str>, p1_image: Option<&str>) -> Vec<u8> {
        let m = ArchiveManifest {
            format: ARCHIVE_FORMAT_ID.into(),
            version: ARCHIVE_FORMAT_VERSION,
            book: ArchiveBookMeta {
                id: book_id.into(),
                title: "Safe Archive".into(),
                author: "Jordan".into(),
                age_band: "4-7".into(),
                trim: TRIM_SQUARE_8X8.into(),
                cover_color: "#2a5c4f".into(),
                cover_image: cover_image.map(str::to_string),
                cover_alt: "Cover art".into(),
                dedication: String::new(),
                credits: String::new(),
                created_at: "100".into(),
                updated_at: "200".into(),
            },
            pages: vec![
                ArchivePageMeta {
                    id: "p1".into(),
                    text: "One".into(),
                    text_align: "left".into(),
                    font_size: "md".into(),
                    layout: "art-top".into(),
                    image: p1_image.map(str::to_string),
                    image_alt: "Art 1".into(),
                    caption: String::new(),
                    image_fit: "contain".into(),
                    audio: None,
                },
                ArchivePageMeta {
                    id: "p2".into(),
                    text: "Two".into(),
                    text_align: "center".into(),
                    font_size: "lg".into(),
                    layout: "side-by-side".into(),
                    image: None,
                    image_alt: "".into(),
                    caption: String::new(),
                    image_fit: "contain".into(),
                    audio: None,
                },
                ArchivePageMeta {
                    id: "p3".into(),
                    text: "Three".into(),
                    text_align: "right".into(),
                    font_size: "sm".into(),
                    layout: "full-bleed".into(),
                    image: None,
                    image_alt: "".into(),
                    caption: String::new(),
                    image_fit: "contain".into(),
                    audio: None,
                },
                ArchivePageMeta {
                    id: "p4".into(),
                    text: "Four".into(),
                    text_align: "left".into(),
                    font_size: "md".into(),
                    layout: "text-only".into(),
                    image: None,
                    image_alt: "".into(),
                    caption: String::new(),
                    image_fit: "contain".into(),
                    audio: None,
                },
            ],
            reader_state: Vec::new(),
        };
        serde_json::to_vec(&m).unwrap()
    }

    #[test]
    fn lossless_pagemaster_zip_round_trip_and_collision_safe_reimport() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();
        let created = db
            .create_book(&NewBookInput {
                title: "Lantern Fox".into(),
                author: "Jordan".into(),
                age_band: "4-7".into(),
                page_count: 4,
                trim: TRIM_PORTRAIT_85X11.into(),
            })
            .unwrap();
        let book_id = created.book.id.clone();

        db.update_book(&UpdateBookInput {
            id: book_id.clone(),
            title: "Lantern Fox".into(),
            author: "Jordan".into(),
            age_band: "4-7".into(),
            trim: TRIM_TRADE_6X9.into(),
            cover_color: "#334b76".into(),
            cover_alt: "A fox holding a glowing lantern".into(),
            dedication: "".into(),
            credits: "".into(),
        })
        .unwrap();

        let cover_bytes = tiny_png([180, 90, 40, 255]);
        let cover_src = dir.path().join("cover.png");
        fs::write(&cover_src, &cover_bytes).unwrap();
        db.set_cover_image(&book_id, &cover_src).unwrap();

        let page1_bytes = tiny_png([20, 120, 200, 255]);
        let page1_src = dir.path().join("p1.png");
        fs::write(&page1_src, &page1_bytes).unwrap();
        db.set_page_image(&book_id, &created.pages[0].id, &page1_src)
            .unwrap();

        let page2_bytes = tiny_jpg();
        let page2_src = dir.path().join("p2.jpg");
        fs::write(&page2_src, &page2_bytes).unwrap();
        db.set_page_image(&book_id, &created.pages[1].id, &page2_src)
            .unwrap();

        let audio_bytes = b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00data\x00\x00\x00\x00".to_vec();
        db.set_page_audio_bytes(&book_id, &created.pages[0].id, &audio_bytes)
            .unwrap();

        for (i, p) in created.pages.iter().enumerate() {
            db.save_page(&SavePageInput {
                id: book_id.clone(),
                page_id: p.id.clone(),
                original_text: p.text.clone(),
                text: format!("# Scene {}\n**Bold** and *italic*.", i + 1),
                text_align: if i % 2 == 0 { "center" } else { "left" }.into(),
                font_size: if i == 2 { "lg" } else { "md" }.into(),
                layout: PAGE_LAYOUTS[i].into(),
                image_alt: format!("Alt {}", i + 1),
                caption: "".into(),
                image_fit: if i == 1 { "cover" } else { "contain" }.into(),
            })
            .unwrap();
        }

        let full = db.get_book(&book_id).unwrap();
        let archive_path = dir.path().join("lantern-fox.pagemaster");
        save_backup_to_path(&db, &full, &archive_path).unwrap();

        // Delete original and restore cleanly with exact IDs and binary assets.
        db.delete_book(&book_id).unwrap();
        let restored = import_backup_from_path(&db, &archive_path).unwrap();
        assert_eq!(restored.book.id, book_id);
        assert_eq!(restored.book.trim, TRIM_TRADE_6X9);
        assert_eq!(restored.book.cover_color, "#334b76");
        assert_eq!(restored.book.cover_alt, "A fox holding a glowing lantern");
        assert!(restored.book.cover_image.is_some());
        for i in 0..4 {
            assert_eq!(restored.pages[i].id, created.pages[i].id);
            assert_eq!(restored.pages[i].layout, PAGE_LAYOUTS[i]);
            assert_eq!(
                restored.pages[i].image_fit,
                if i == 1 { "cover" } else { "contain" }
            );
        }
        let (_, restored_cover) = db.read_cover_image_bytes(&restored.book.id).unwrap().unwrap();
        assert_eq!(restored_cover, cover_bytes);
        let (_, restored_p1) = db
            .read_page_image_bytes(&restored.book.id, &restored.pages[0].id)
            .unwrap()
            .unwrap();
        assert_eq!(restored_p1, page1_bytes);
        let (p2_mime, restored_p2) = db
            .read_page_image_bytes(&restored.book.id, &restored.pages[1].id)
            .unwrap()
            .unwrap();
        assert_eq!(p2_mime, "image/jpeg");
        assert_eq!(restored_p2, page2_bytes);
        let (aud_mime, restored_aud) = db
            .read_page_audio_bytes(&restored.book.id, &restored.pages[0].id)
            .unwrap()
            .unwrap();
        assert_eq!(aud_mime, "audio/wav");
        assert_eq!(restored_aud, audio_bytes);

        // Second import while original exists must mint fresh IDs without touching the first book.
        let copy = import_backup_from_path(&db, &archive_path).unwrap();
        assert_ne!(copy.book.id, restored.book.id);
        assert_ne!(copy.pages[0].id, restored.pages[0].id);
        let (_, copy_cover) = db.read_cover_image_bytes(&copy.book.id).unwrap().unwrap();
        assert_eq!(copy_cover, cover_bytes);
        let (_, copy_aud) = db
            .read_page_audio_bytes(&copy.book.id, &copy.pages[0].id)
            .unwrap()
            .unwrap();
        assert_eq!(copy_aud, audio_bytes);
        // First book assets are intact even if copy is deleted.
        db.delete_book(&copy.book.id).unwrap();
        assert!(db.read_cover_image_bytes(&restored.book.id).unwrap().is_some());
    }

    #[test]
    fn auto_detects_legacy_json_backup_on_import() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();
        let json_path = dir.path().join("legacy.json");
        fs::write(
            &json_path,
            br#"{
                "format": "pagemaster-publication",
                "version": 1,
                "id": "legacy-json-1",
                "title": "Legacy Book",
                "author": "Author",
                "age_band": "0-3",
                "trim": "square-8x8",
                "created_at": "1",
                "updated_at": "1",
                "pages": [
                    {"id": "lp1", "text": "A"},
                    {"id": "lp2", "text": "B"},
                    {"id": "lp3", "text": "C"},
                    {"id": "lp4", "text": "D"}
                ],
                "assets": []
            }"#,
        )
        .unwrap();

        let imported = import_backup_from_path(&db, &json_path).unwrap();
        assert_eq!(imported.book.id, "legacy-json-1");
        assert_eq!(imported.book.cover_image, None);
        assert_eq!(imported.pages[0].layout, "art-top");
    }

    #[test]
    fn rejects_traversal_duplicates_unreferenced_assets_and_fake_images() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();
        let png = tiny_png([10, 20, 30, 255]);

        // 1. Path traversal entry
        let traversal = build_custom_zip(vec![
            ("manifest.json", valid_manifest_json("b1", None, None)),
            ("assets/../evil.png", png.clone()),
        ]);
        assert!(import_backup_from_bytes(&db, &traversal).is_err());

        // 2. Duplicate ZIP entry (patch a 13-byte asset name in a valid ZIP to "manifest.json")
        let mut dup = build_custom_zip(vec![
            ("manifest.json", valid_manifest_json("b1", None, None)),
            ("assets/01.png", png.clone()),
        ]);
        let needle = b"assets/01.png";
        let repl = b"manifest.json";
        for i in 0..=dup.len().saturating_sub(needle.len()) {
            if &dup[i..i + needle.len()] == needle {
                dup[i..i + needle.len()].copy_from_slice(repl);
            }
        }
        assert!(import_backup_from_bytes(&db, &dup).is_err());

        // 3. Unreferenced asset in ZIP
        let extra = build_custom_zip(vec![
            ("manifest.json", valid_manifest_json("b1", None, None)),
            ("assets/orphan.png", png.clone()),
        ]);
        assert!(import_backup_from_bytes(&db, &extra)
            .unwrap_err()
            .contains("unreferenced"));

        // 4. SVG disguised as PNG
        let fake_img = build_custom_zip(vec![
            (
                "manifest.json",
                valid_manifest_json("b1", Some("assets/cover.png"), None),
            ),
            ("assets/cover.png", b"<svg></svg>".to_vec()),
        ]);
        assert!(import_backup_from_bytes(&db, &fake_img).is_err());

        // 5. Too many ZIP entries (> 196)
        let mut many: Vec<(&str, Vec<u8>)> = vec![("manifest.json", valid_manifest_json("b1", None, None))];
        let names: Vec<String> = (0..198).map(|i| format!("assets/f{i}.png")).collect();
        for n in &names {
            many.push((n.as_str(), png.clone()));
        }
        let too_many_zip = build_custom_zip(many);
        assert!(import_backup_from_bytes(&db, &too_many_zip)
            .unwrap_err()
            .contains("too many entries"));

        // Verify nothing partial was inserted into DB or assets folder.
        assert_eq!(db.list_books().unwrap().len(), 1); // Only sample book
        assert!(db.get_book("b1").is_err());
    }

    #[test]
    fn rejects_duplicate_asset_entries_with_valid_png_payloads() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();
        let png1 = tiny_png([10, 20, 30, 255]);
        let png2 = tiny_png([40, 50, 60, 255]);

        // Build a valid ZIP with manifest.json + two valid PNGs, then patch the second
        // 16-byte entry name ("assets/cov02.png") to match "assets/cover.png" in both
        // its Local File Header and Central Directory Header.
        let mut dup_cover = build_custom_zip(vec![
            (
                "manifest.json",
                valid_manifest_json("dup-cover-1", Some("assets/cover.png"), None),
            ),
            ("assets/cover.png", png1),
            ("assets/cov02.png", png2),
        ]);
        let needle = b"assets/cov02.png";
        let repl = b"assets/cover.png";
        let mut patched = 0;
        for i in 0..=dup_cover.len().saturating_sub(needle.len()) {
            if &dup_cover[i..i + needle.len()] == needle {
                dup_cover[i..i + needle.len()].copy_from_slice(repl);
                patched += 1;
            }
        }
        assert_eq!(patched, 2, "expected LFH + CD occurrences");

        let err = import_backup_from_bytes(&db, &dup_cover).unwrap_err();
        assert!(err.contains("duplicate entry"), "unexpected error: {err}");
        assert!(db.get_book("dup-cover-1").is_err());
    }

    #[test]
    fn rejects_zip_bomb_exceeding_cumulative_decompressed_limit() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();

        // 17 entries of 9.5 MB each = 161.5 MB decompressed (> 150 MiB = 157,286,400 bytes),
        // even though each individual entry is under 10 MiB and compresses tiny in the ZIP!
        let chunk = vec![0u8; 9_500_000];
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zip = ZipWriter::new(&mut cursor);
            let deflated =
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            zip.start_file("manifest.json", deflated).unwrap();
            zip.write_all(&valid_manifest_json("bomb1", Some("assets/cover.png"), None))
                .unwrap();
            for i in 0..17 {
                zip.start_file(format!("assets/bomb_{i}.png"), deflated)
                    .unwrap();
                zip.write_all(&chunk).unwrap();
            }
            zip.finish().unwrap();
        }
        let bomb_bytes = cursor.into_inner();
        assert!(bomb_bytes.len() < 1024 * 1024); // Very small compressed file!
        let err = import_backup_from_bytes(&db, &bomb_bytes).unwrap_err();
        assert!(err.contains("150 MiB"));
    }

    #[test]
    fn rejects_zip64_eocd_offset_overflow_and_multidisk_without_panicking() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();

        // 1. Crafted ZIP with ZIP64 EOCD Locator pointing to z64_offset = u64::MAX
        let mut overflow_zip = Vec::new();
        overflow_zip.extend_from_slice(b"PK\x03\x04");
        overflow_zip.extend_from_slice(&[0u8; 26]);
        // ZIP64 EOCD Locator (20 bytes)
        overflow_zip.extend_from_slice(b"PK\x06\x07");
        overflow_zip.extend_from_slice(&0u32.to_le_bytes()); // disk_with_z64_eocd
        overflow_zip.extend_from_slice(&u64::MAX.to_le_bytes()); // z64_offset = u64::MAX
        overflow_zip.extend_from_slice(&1u32.to_le_bytes()); // total_disks
        // EOCD (22 bytes) with 0xFFFF sentinel
        overflow_zip.extend_from_slice(b"PK\x05\x06");
        overflow_zip.extend_from_slice(&0u16.to_le_bytes()); // disk_num
        overflow_zip.extend_from_slice(&0u16.to_le_bytes()); // cd_disk
        overflow_zip.extend_from_slice(&u16::MAX.to_le_bytes()); // entries_on_disk
        overflow_zip.extend_from_slice(&u16::MAX.to_le_bytes()); // entries_total
        overflow_zip.extend_from_slice(&u32::MAX.to_le_bytes()); // cd_size
        overflow_zip.extend_from_slice(&u32::MAX.to_le_bytes()); // cd_offset
        overflow_zip.extend_from_slice(&0u16.to_le_bytes()); // comment_len

        let err = import_backup_from_bytes(&db, &overflow_zip).unwrap_err();
        assert!(err.contains("ZIP64"), "unexpected error: {err}");

        // 2. Crafted ZIP64 EOCD with non-zero disk_num / cd_disk
        let mut multidisk_z64 = Vec::new();
        multidisk_z64.extend_from_slice(b"PK\x03\x04");
        multidisk_z64.extend_from_slice(&[0u8; 26]);
        let z64_eocd_offset = multidisk_z64.len() as u64;
        // ZIP64 EOCD (56 bytes)
        multidisk_z64.extend_from_slice(b"PK\x06\x06");
        multidisk_z64.extend_from_slice(&44u64.to_le_bytes()); // remaining size
        multidisk_z64.extend_from_slice(&45u16.to_le_bytes()); // version made by
        multidisk_z64.extend_from_slice(&45u16.to_le_bytes()); // version needed
        multidisk_z64.extend_from_slice(&1u32.to_le_bytes()); // disk_num != 0
        multidisk_z64.extend_from_slice(&0u32.to_le_bytes()); // cd_disk
        multidisk_z64.extend_from_slice(&0u64.to_le_bytes()); // entries_disk
        multidisk_z64.extend_from_slice(&0u64.to_le_bytes()); // entries_total
        multidisk_z64.extend_from_slice(&0u64.to_le_bytes()); // cd_size
        multidisk_z64.extend_from_slice(&0u64.to_le_bytes()); // cd_offset
        // ZIP64 EOCD Locator (20 bytes)
        multidisk_z64.extend_from_slice(b"PK\x06\x07");
        multidisk_z64.extend_from_slice(&0u32.to_le_bytes());
        multidisk_z64.extend_from_slice(&z64_eocd_offset.to_le_bytes());
        multidisk_z64.extend_from_slice(&2u32.to_le_bytes());
        // EOCD (22 bytes)
        multidisk_z64.extend_from_slice(b"PK\x05\x06");
        multidisk_z64.extend_from_slice(&0u16.to_le_bytes());
        multidisk_z64.extend_from_slice(&0u16.to_le_bytes());
        multidisk_z64.extend_from_slice(&u16::MAX.to_le_bytes());
        multidisk_z64.extend_from_slice(&u16::MAX.to_le_bytes());
        multidisk_z64.extend_from_slice(&u32::MAX.to_le_bytes());
        multidisk_z64.extend_from_slice(&u32::MAX.to_le_bytes());
        multidisk_z64.extend_from_slice(&0u16.to_le_bytes());

        let err2 = import_backup_from_bytes(&db, &multidisk_z64).unwrap_err();
        assert!(err2.contains("Multi-disk"), "unexpected error: {err2}");
    }

    #[test]
    fn round_trips_catalog_age_bands_and_rejects_en_dash_in_backup_zip() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();

        for band in ["7-9", "Adult"] {
            let created = db
                .create_book(&NewBookInput {
                    title: format!("Age {band}"),
                    author: "Jordan".into(),
                    age_band: band.into(),
                    page_count: 4,
                    trim: TRIM_SQUARE_8X8.into(),
                })
                .unwrap();
            for page in &created.pages {
                db.save_page_text(
                    &created.book.id,
                    &page.id,
                    &page.text,
                    &format!("Page {} fixture text.", page.position),
                )
                .unwrap();
            }
            let zip_bytes = encode_backup(&db, &db.get_book(&created.book.id).unwrap()).unwrap();
            let imported = import_backup_from_bytes(&db, &zip_bytes).unwrap();
            assert_eq!(imported.book.age_band, band);
        }

        let bad_manifest = serde_json::json!({
            "format": "pagemaster-archive",
            "version": 2,
            "book": {
                "id": "bad-age-book",
                "title": "Bad Age",
                "author": "Jordan",
                "age_band": "7\u{2013}9",
                "trim": "square-8x8",
                "cover_color": "#8c3f1d",
                "cover_image": null,
                "cover_alt": "",
                "created_at": "1",
                "updated_at": "1"
            },
            "pages": [
                { "id": "p1", "text": "One", "text_align": "left", "font_size": "md", "layout": "art-top", "image": null, "image_alt": "", "image_fit": "contain", "audio": null },
                { "id": "p2", "text": "Two", "text_align": "left", "font_size": "md", "layout": "art-top", "image": null, "image_alt": "", "image_fit": "contain", "audio": null },
                { "id": "p3", "text": "Three", "text_align": "left", "font_size": "md", "layout": "art-top", "image": null, "image_alt": "", "image_fit": "contain", "audio": null },
                { "id": "p4", "text": "Four", "text_align": "left", "font_size": "md", "layout": "art-top", "image": null, "image_alt": "", "image_fit": "contain", "audio": null }
            ]
        });
        let bad_zip = build_custom_zip(vec![(
            "manifest.json",
            serde_json::to_vec(&bad_manifest).unwrap(),
        )]);
        let err = import_backup_from_bytes(&db, &bad_zip).unwrap_err();
        assert!(err.contains("Age band"), "unexpected error: {err}");
    }

    #[test]
    fn imports_old_v2_archive_and_round_trips_v4_metadata_and_reader_state() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();

        // 1. Old v2 archive without dedication/credits/caption/reader_state imports cleanly (old-to-new).
        let old_manifest = serde_json::json!({
            "format": "pagemaster-archive",
            "version": 2,
            "book": {
                "id": "old-v2-book",
                "title": "Legacy Archive",
                "author": "Jordan",
                "age_band": "7-9",
                "trim": "square-8x8",
                "cover_color": "#8c3f1d",
                "cover_image": null,
                "cover_alt": "",
                "created_at": "1",
                "updated_at": "1"
            },
            "pages": [
                { "id": "old-p1", "text": "One.", "text_align": "left", "font_size": "md", "layout": "art-top", "image": null, "image_alt": "Alt only", "image_fit": "contain" },
                { "id": "old-p2", "text": "Two.", "text_align": "left", "font_size": "md", "layout": "art-top", "image": null, "image_alt": "", "image_fit": "contain" },
                { "id": "old-p3", "text": "Three.", "text_align": "left", "font_size": "md", "layout": "art-top", "image": null, "image_alt": "", "image_fit": "contain" },
                { "id": "old-p4", "text": "Four.", "text_align": "left", "font_size": "md", "layout": "art-top", "image": null, "image_alt": "", "image_fit": "contain" }
            ]
        });
        let old_zip = build_custom_zip(vec![(
            "manifest.json",
            serde_json::to_vec(&old_manifest).unwrap(),
        )]);
        let imported_old = import_backup_from_bytes(&db, &old_zip).unwrap();
        assert_eq!(imported_old.book.age_band, "7-9");
        assert_eq!(imported_old.book.dedication, "");
        assert_eq!(imported_old.book.credits, "");
        assert_eq!(imported_old.pages[0].caption, "");
        assert_eq!(imported_old.pages[0].image_alt, "Alt only");

        // 2. Round-trip dedication/credits/caption + reader_state including collision-safe UUID remap.
        let bid = imported_old.book.id.clone();
        db.update_book(&UpdateBookInput {
            id: bid.clone(),
            title: "Legacy Archive".into(),
            author: "Jordan".into(),
            age_band: "7-9".into(),
            trim: TRIM_SQUARE_8X8.into(),
            cover_color: "#8c3f1d".into(),
            cover_alt: "".into(),
            dedication: "For Hannah".into(),
            credits: "Art by Jordan".into(),
        })
        .unwrap();
        db.save_page(&SavePageInput {
            id: bid.clone(),
            page_id: imported_old.pages[0].id.clone(),
            original_text: imported_old.pages[0].text.clone(),
            text: "One.".into(),
            text_align: "left".into(),
            font_size: "md".into(),
            layout: "art-top".into(),
            image_alt: "Alt only".into(),
            caption: "Morning lantern".into(),
            image_fit: "contain".into(),
        })
        .unwrap();
        db.save_reader_state(&bid, "cover", "Cover note", "[]").unwrap();
        db.save_reader_state(
            &bid,
            &imported_old.pages[0].id,
            "Page 1 note",
            r#"[{"points":[{"x":0.2,"y":0.3}]}]"#,
        )
        .unwrap();

        let zip_bytes = encode_backup(&db, &db.get_book(&bid).unwrap()).unwrap();
        // Re-import WITHOUT deleting original -> forces UUID collision remapping.
        let copy = import_backup_from_bytes(&db, &zip_bytes).unwrap();
        assert_ne!(copy.book.id, bid);
        assert_eq!(copy.book.dedication, "For Hannah");
        assert_eq!(copy.book.credits, "Art by Jordan");
        assert_eq!(copy.pages[0].caption, "Morning lantern");
        let copy_states = db.list_reader_state(&copy.book.id).unwrap();
        assert_eq!(copy_states.len(), 2);
        assert!(copy_states.iter().any(|s| s.page_key == "cover" && s.note_text == "Cover note"));
        assert!(copy_states.iter().any(|s| s.page_key == copy.pages[0].id && s.note_text == "Page 1 note"));
    }
}
