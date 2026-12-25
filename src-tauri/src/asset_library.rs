//! Durable local asset library, isolated review only.
//! Separate catalog; no book database migration.
//! No publication rights inferred.
//! Uses crate::db::{validate_image_bytes, MAX_IMAGE_BYTES} + rusqlite + sha256 via std? No new deps.
//! Provenance defaults: unverified/private; never infers rights clearance.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

pub const ASSET_ROLES: [&str; 6] = ["cover","page","character","avatar","scenery","scene"];
pub const LABEL_MAX: usize = 120;
pub const META_MAX: usize = 2000;
pub const MAX_ASSET_BYTES: usize = 10 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AssetRecord {
    pub id: String,
    pub sha256: String,
    pub role: String,
    pub label: String,
    pub metadata: String,
    pub provenance: String,
    pub bytes_len: usize,
}

use crate::studio::sha256_hex;
use std::io::Cursor;

fn validate_role(role: &str) -> Result<(), String> {
    if ASSET_ROLES.contains(&role) { Ok(()) } else { Err(format!("invalid role: {}", role)) }
}

fn validate_label(label: &str) -> Result<(), String> {
    if label.chars().count() > LABEL_MAX || label.trim().is_empty() { return Err("bad label".into()); }
    if label.contains('/') || label.contains('\\') || label.contains('\0') { return Err("bad label path".into()); }
    Ok(())
}

const MAX_EDGE: u32 = 8192;
const MAX_PIXELS: u64 = 16_000_000;
const MAX_RECORDS: i64 = 1024;
const MAX_LIBRARY_BYTES: i64 = 512 * 1024 * 1024;

fn reader(bytes: &[u8], format: image::ImageFormat) -> image::ImageReader<Cursor<&[u8]>> {
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_EDGE);
    limits.max_image_height = Some(MAX_EDGE);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    reader
}

fn decode_asset(bytes: &[u8]) -> Result<(image::DynamicImage, &'static str), String> {
    if bytes.is_empty() || bytes.len() > MAX_ASSET_BYTES { return Err("size out of bounds".into()); }
    let format = image::guess_format(bytes).map_err(|_| "unknown image format")?;
    let extension = match format {
        image::ImageFormat::Png => "png",
        image::ImageFormat::Jpeg => "jpeg",
        image::ImageFormat::WebP => "webp",
        _ => return Err("only PNG/JPEG/WebP are supported".into()),
    };
    let (w,h) = reader(bytes, format).into_dimensions().map_err(|_| "invalid image dimensions or format")?;
    if w == 0 || h == 0 || w > MAX_EDGE || h > MAX_EDGE || u64::from(w)*u64::from(h) > MAX_PIXELS {
        return Err("image dimensions exceed library limits".into());
    }
    let decoded = reader(bytes, format).decode().map_err(|_| "invalid or oversized image")?;
    Ok((decoded, extension))
}

pub fn validate_asset_bytes(bytes: &[u8]) -> Result<&'static str, String> {
    decode_asset(bytes).map(|(_, extension)| extension)
}

pub(crate) fn decode_thumbnail_png(bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    let (decoded, _) = decode_asset(bytes)?;
    let (w, h) = (decoded.width(), decoded.height());
    let mut output = Cursor::new(Vec::new());
    decoded
        .thumbnail(240, 240)
        .write_to(&mut output, image::ImageFormat::Png)
        .map_err(|_| "thumbnail failed".to_string())?;
    let output = output.into_inner();
    if output.len() > 1024 * 1024 {
        return Err("thumbnail exceeds bound".into());
    }
    Ok((output, w, h))
}

pub fn thumbnail_bytes(conn: &Connection, id: &str) -> Result<Vec<u8>, String> {
    let bytes = checked_stored_bytes(conn,id,MAX_ASSET_BYTES)?;
    let (decoded, _) = decode_asset(&bytes)?;
    let mut output = Cursor::new(Vec::new());
    decoded.thumbnail(320,320).write_to(&mut output, image::ImageFormat::Png).map_err(|_| "thumbnail failed")?;
    let output = output.into_inner();
    if output.len() > 1024*1024 {return Err("thumbnail exceeds bound".into());}
    Ok(output)
}

pub fn init_catalog(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch("CREATE TABLE IF NOT EXISTS asset_catalog (
        id TEXT PRIMARY KEY CHECK(length(id)=68), sha256 TEXT NOT NULL UNIQUE CHECK(length(sha256)=64), role TEXT NOT NULL CHECK(role IN ('cover','page','character','avatar','scenery','scene')),
        label TEXT NOT NULL, metadata TEXT NOT NULL DEFAULT '',
        provenance TEXT NOT NULL DEFAULT 'unverified/private' CHECK(provenance='unverified/private'),
        bytes BLOB NOT NULL, bytes_len INTEGER NOT NULL CHECK(bytes_len=length(bytes) AND bytes_len BETWEEN 1 AND 10485760), created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);")?;
    Ok(())
}

/// Import validated bytes. Exact-hash duplicate returns existing record (no overwrite, no corruption).
pub fn import_asset(conn: &Connection, role: &str, label: &str, metadata: &str, bytes: &[u8]) -> Result<AssetRecord, String> {
    validate_role(role)?; validate_label(label)?;
    if metadata.len() > META_MAX { return Err("metadata too long".into()); }
    validate_asset_bytes(bytes)?;
    let sha = sha256_hex(bytes);
    if let Some(rec) = find_by_sha(conn, &sha).map_err(|e| e.to_string())? { return Ok(rec); }
    let (count,total): (i64,i64) = conn.query_row("SELECT count(*),coalesce(sum(bytes_len),0) FROM asset_catalog", [], |r| Ok((r.get(0)?,r.get(1)?))).map_err(|_| "cannot check library capacity")?;
    if count >= MAX_RECORDS || total < 0 || total > MAX_LIBRARY_BYTES - bytes.len() as i64 {return Err("asset library capacity reached".into());}
    let id = format!("ast_{}", sha);
    conn.execute("INSERT INTO asset_catalog (id,sha256,role,label,metadata,provenance,bytes,bytes_len) VALUES (?,?,?,?,?,'unverified/private',?,?)",
        params![id, sha, role, label, metadata, bytes, bytes.len() as i64]).map_err(|e| e.to_string())?;
    get_asset(conn, &id)
}

pub fn get_asset(conn: &Connection, id: &str) -> Result<AssetRecord, String> {
    if id.len() != 68 || !id.starts_with("ast_") || !id.as_bytes()[4..].iter().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b)) { return Err("unknown asset id".into()); }
    conn.query_row("SELECT id,sha256,role,label,metadata,provenance,bytes_len FROM asset_catalog WHERE id=?", params![id],
        |r| Ok(AssetRecord { id: r.get(0)?, sha256: r.get(1)?, role: r.get(2)?, label: r.get(3)?, metadata: r.get(4)?, provenance: r.get(5)?, bytes_len: r.get(6)? })
    ).map_err(|_| "unknown asset id".to_string())
}

fn find_by_sha(conn: &Connection, sha: &str) -> rusqlite::Result<Option<AssetRecord>> {
    let mut st = conn.prepare("SELECT id,sha256,role,label,metadata,provenance,bytes_len FROM asset_catalog WHERE sha256=?")?;
    let rows = st.query_map(params![sha], |r| Ok(AssetRecord { id: r.get(0)?, sha256: r.get(1)?, role: r.get(2)?, label: r.get(3)?, metadata: r.get(4)?, provenance: r.get(5)?, bytes_len: r.get(6)? }))?;
    for r in rows { return Ok(Some(r?)); }
    Ok(None)
}

pub fn list_assets(conn: &Connection) -> Result<Vec<AssetRecord>, String> {
    let mut st = conn.prepare("SELECT id,sha256,role,label,metadata,provenance,bytes_len FROM asset_catalog ORDER BY rowid LIMIT 1025").map_err(|e| e.to_string())?;
    let records = st.query_map([], |r| Ok(AssetRecord { id: r.get(0)?, sha256: r.get(1)?, role: r.get(2)?, label: r.get(3)?, metadata: r.get(4)?, provenance: r.get(5)?, bytes_len: r.get(6)? }))
        .map_err(|e| e.to_string())?.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?;
    if records.len() > MAX_RECORDS as usize { return Err("asset library exceeds record bound".into()); }
    Ok(records)
}

pub fn edit_asset(conn: &Connection, id: &str, label: Option<&str>, metadata: Option<&str>) -> Result<AssetRecord, String> {
    let cur = get_asset(conn, id)?;
    let nl = label.unwrap_or(&cur.label);
    let nm = metadata.unwrap_or(&cur.metadata);
    validate_label(nl)?; if nm.len() > META_MAX { return Err("metadata too long".into()); }
    conn.execute("UPDATE asset_catalog SET label=?, metadata=? WHERE id=?", params![nl, nm, id]).map_err(|e| e.to_string())?;
    get_asset(conn, id)
}

fn checked_stored_bytes(conn: &Connection, id: &str, max: usize) -> Result<Vec<u8>,String> {
    let rec = get_asset(conn,id)?;
    let length: i64 = conn.query_row("SELECT length(bytes) FROM asset_catalog WHERE id=?", params![id], |r| r.get(0)).map_err(|_|"unknown asset id")?;
    if length <= 0 || length as usize != rec.bytes_len || rec.bytes_len > max.min(MAX_ASSET_BYTES) {return Err("asset exceeds preview bound or is invalid".into());}
    let bytes: Vec<u8> = conn.query_row("SELECT bytes FROM asset_catalog WHERE id=? AND length(bytes)<=?", params![id,max.min(MAX_ASSET_BYTES) as i64], |r| r.get(0)).map_err(|_|"invalid asset")?;
    let hash = sha256_hex(&bytes);
    if bytes.len()!=rec.bytes_len || hash!=rec.sha256 || id!=format!("ast_{}",hash) {return Err("asset integrity failure".into());}
    Ok(bytes)
}

pub fn preview_bytes(conn: &Connection,id: &str,max: usize) -> Result<Vec<u8>,String> {
    let bytes=checked_stored_bytes(conn,id,max)?;
    validate_asset_bytes(&bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mem() -> Connection { let c = Connection::open_in_memory().unwrap(); init_catalog(&c).unwrap(); c }
    // 1x1 PNG synthetic test bytes (not demo art).
    fn png1() -> Vec<u8> {
        let mut out=Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(1,1,image::Rgba([0,0,0,255]))).write_to(&mut out,image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn rejects_truncated_signature_only_bytes() {
        let c = mem();
        assert!(import_asset(&c, "cover", "truncated", "", &[0x89,0x50,0x4e,0x47,0x0d,0x0a,0x1a,0x0a]).is_err());
        assert!(list_assets(&c).unwrap().is_empty());
    }
    #[test]
    fn sha_known_vector() { assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"); }
    #[test]
    fn rejects_disallowed() { let c = mem(); assert!(import_asset(&c, "cover", "t", "", b"GIF89a-nope").is_err()); }
    #[test]
    fn dup_same_id_no_overwrite() {
        let c = mem();
        let a = import_asset(&c, "cover", "a", "", &png1()).unwrap();
        let b = import_asset(&c, "page", "b", "", &png1()).unwrap();
        assert_eq!(a.id.len(),68); assert_eq!(a.id, b.id); assert_eq!(a.sha256, b.sha256); assert_eq!(a.role, "cover");
        assert_eq!(list_assets(&c).unwrap().len(), 1);
    }
    #[test]
    fn save_reopen_edit_preview_deny() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("assets.db");
        let pid = p.to_string_lossy().to_string();
        { let c = Connection::open(&pid).unwrap(); init_catalog(&c).unwrap(); import_asset(&c, "character", "hero", "m", &png1()).unwrap(); }
        let c2 = Connection::open(&pid).unwrap(); init_catalog(&c2).unwrap();
        let all = list_assets(&c2).unwrap(); assert_eq!(all.len(), 1);
        let id = all[0].id.clone();
        let e = edit_asset(&c2, &id, Some("hero2"), None).unwrap(); assert_eq!(e.label, "hero2");
        assert_eq!(preview_bytes(&c2, &id, MAX_ASSET_BYTES).unwrap(), png1());
        assert!(preview_bytes(&c2, "nope", MAX_ASSET_BYTES).is_err());
        assert!(get_asset(&c2, "nope").is_err());
        assert_eq!(all[0].provenance,"unverified/private");
        let thumb=thumbnail_bytes(&c2,&id).unwrap();
        assert_eq!(validate_asset_bytes(&thumb).unwrap(),"png");
        assert!(preview_bytes(&c2,&id,1).is_err());
        c2.execute("UPDATE asset_catalog SET bytes=zeroblob(bytes_len) WHERE id=?", params![id]).unwrap();
        assert!(preview_bytes(&c2,&id,MAX_ASSET_BYTES).is_err());
    }
}
