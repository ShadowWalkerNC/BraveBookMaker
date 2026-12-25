//! Explicit local review-only library ingestion. Never opens an existing profile.
use crate::{backup, db::{db_path, Database}, canonical_deepest_existing, paths_overlap,
    read_handle_safe_regular_file, reject_reparse_or_file_chain, validate_strict_review_dir};
use serde::Serialize;
use std::{collections::HashSet, ffi::OsString, fs, path::{Path, PathBuf}};

const MAX_BOOKS: usize = 64;
const MAX_TOTAL: u64 = 512 * 1024 * 1024;
const PREFIX: &str = "pagemaster-cli-";
const DISK_RESERVE: u64 = 1024 * 1024 * 1024;
const DB_OVERHEAD_ALLOWANCE: u64 = 64 * 1024 * 1024;

#[derive(Debug, Serialize)]
struct BookReceipt { source_file: String, sha256: String, book_id: String, pages: usize, cover: bool }
#[derive(Debug, Serialize)]
struct Receipt { dry_run: bool, books: Vec<BookReceipt>, pages: usize, published: bool, compressed_bytes: u64, decoded_bytes: u64 }

fn basename(name: &str, suffix: &str) -> bool {
    let Some(stem) = name.strip_suffix(suffix) else { return false };
    !stem.is_empty() && stem.len() <= 120 && stem.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn canonical_dir(path: &Path) -> Result<PathBuf, String> {
    let clean = validate_strict_review_dir(path.as_os_str(), "Explicit local directory", &[])?;
    if !clean.is_dir() { return Err("Explicit directory must already exist.".into()); }
    canonical_deepest_existing(&clean)
}

fn absent(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Ok(_) => Err("Refusing an existing profile or destination.".into()),
        Err(_) => Err("Could not verify destination absence.".into()),
    }
}

struct Stage { path: PathBuf, root: PathBuf, published: bool }
impl Drop for Stage {
    fn drop(&mut self) {
        if self.published { return; }
        // Only the newly created, random child, never the output or an existing tree.
        if self.path.parent() == Some(self.root.as_path())
            && self.path.file_name().and_then(|x| x.to_str()).is_some_and(|s| s.starts_with(".pagemaster-cli-stage-"))
            && reject_reparse_or_file_chain(&self.path, "Temporary stage").is_ok()
            && canonical_deepest_existing(&self.path).is_ok_and(|p| p == self.path) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

#[cfg(windows)]
fn free_bytes(path: &Path) -> Result<u64, String> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name="kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(directory: *const u16, available: *mut u64, total: *mut u64, total_free: *mut u64) -> i32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut available=0u64;
    let ok=unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, std::ptr::null_mut(), std::ptr::null_mut()) };
    if ok == 0 { return Err("Could not verify destination free space.".into()); }
    Ok(available)
}
#[cfg(not(windows))]
fn free_bytes(_path: &Path) -> Result<u64, String> { Err("Windows-only review CLI.".into()) }
fn check_disk(path: &Path, decoded: u64) -> Result<(), String> {
    // Reserve space for profile/database metadata/WAL and conservatively twice the decoded payload.
    // This is a point-in-time allowance, not a promise of future available space.
    let needed = DISK_RESERVE.saturating_add(DB_OVERHEAD_ALLOWANCE).saturating_add(decoded.saturating_mul(2));
    if free_bytes(path)? < needed { return Err("Insufficient safe disk allowance for review import.".into()); }
    Ok(())
}
fn ingest(root: &Path, source: &Path, profile: &str, files: &[String], dry_run: bool) -> Result<Receipt, String> {
    ingest_with_limit(root, source, profile, files, dry_run, MAX_TOTAL)
}
fn ingest_with_limit(root: &Path, source: &Path, profile: &str, files: &[String], dry_run: bool, decoded_cap: u64) -> Result<Receipt, String> {
    // The CLI currently publishes only on Windows: its directory rename refuses an existing target.
    if !cfg!(windows) { return Err("Review library CLI is currently Windows-only.".into()); }
    if !profile.starts_with(PREFIX) || !basename(profile, "") || profile.len() <= PREFIX.len() {
        return Err("Use a new direct-child profile name beginning pagemaster-cli-.".into());
    }
    if files.is_empty() || files.len() > MAX_BOOKS || files.iter().any(|f| !basename(f, ".pagemaster")) {
        return Err("Choose 1–64 explicit .pagemaster basenames, no paths or wildcards.".into());
    }
    // Refuse DOS devices, including names with an extension.
    if files.iter().any(|f| {
        let n = f.trim_end_matches(".pagemaster").to_ascii_uppercase();
        matches!(n.as_str(), "CON"|"PRN"|"AUX"|"NUL") ||
        ((n.starts_with("COM") || n.starts_with("LPT")) && n.len()==4 && n.as_bytes()[3].is_ascii_digit())
    }) { return Err("Reserved local device name.".into()); }
    let root = canonical_dir(root)?;
    let source = canonical_dir(source)?;
    let dest = root.join(profile);
    if paths_overlap(&source, &dest) { return Err("Source and destination must be separate.".into()); }
    absent(&dest)?;
    check_disk(&root, 0)?;
    let mut names = HashSet::new();
    if files.iter().any(|f| !names.insert(f.to_ascii_lowercase())) {
        return Err("Duplicate archive filename.".into());
    }

    let mut stage = None;
    let mut db = None;
    if !dry_run {
        let path = root.join(format!(".pagemaster-cli-stage-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).map_err(|_| "Could not reserve temporary review profile.")?;
        stage = Some(Stage { path, root: root.clone(), published: false });
        let p = &stage.as_ref().unwrap().path;
        reject_reparse_or_file_chain(p, "Temporary profile")?;
        if canonical_deepest_existing(p)? != *p { return Err("Temporary profile changed.".into()); }
        db = Some(Database::open_empty_review(&db_path(p))?);
    }

    let mut budget = MAX_TOTAL;
    let mut decoded_total = 0u64;
    let mut hashes = HashSet::new();
    let mut ids = HashSet::new();
    let mut page_ids = HashSet::new();
    let mut books = Vec::new();
    for name in files {
        let (bytes, _) = read_handle_safe_regular_file(&source.join(name), &source, backup::MAX_ARCHIVE_BYTES as u64, budget)?;
        budget -= bytes.len() as u64;
        let sha = crate::longform_epub::digest_hex(&bytes);
        if !hashes.insert(sha.clone()) { return Err("Repeated archive bytes are not allowed.".into()); }
        let (import, decoded) = backup::decode_zip_archive(&bytes)?;
        decoded_total = decoded_total.checked_add(decoded).ok_or("Decoded archive budget overflow.")?;
        if decoded_total > decoded_cap { return Err("Aggregate decoded archive bytes exceed the review import limit.".into()); }
        check_disk(&root, decoded_total)?;
        if !crate::db::is_safe_id(&import.id) || !ids.insert(import.id.to_ascii_lowercase()) { return Err("Unsafe or repeated original book ID is not allowed.".into()); }
        if import.pages.iter().any(|p| !crate::db::is_safe_id(&p.id) || !page_ids.insert(p.id.to_ascii_lowercase())) { return Err("Unsafe or repeated original page ID is not allowed.".into()); }
        let item = BookReceipt { source_file: name.clone(), sha256: sha, book_id: import.id.clone(),
            pages: import.pages.len(), cover: import.cover_image.is_some() };
        if let Some(db) = db.as_ref() {
            let saved = db.import_archive_book(&import)?;
            if saved.book.id != item.book_id || saved.pages.len() != item.pages || saved.book.cover_image.is_some() != item.cover {
                return Err("Imported book identity or content mismatch.".into());
            }
        }
        books.push(item);
    }
    if let Some(db) = db.as_ref() {
        if db.list_books()?.len() != books.len() { return Err("Unexpected review library content.".into()); }
    }
    drop(db); // close SQLite and assets before publishing the directory
    check_disk(&root, decoded_total)?;
    if let Some(st) = stage.as_mut() {
        reject_reparse_or_file_chain(&st.path, "Temporary review profile")?;
        if canonical_dir(&root)? != root || canonical_deepest_existing(&st.path)? != st.path {
            return Err("Profile folder changed before publication.".into());
        }
        absent(&dest)?;
        fs::rename(&st.path, &dest).map_err(|_| "Could not publish fresh directory; existing destination was not replaced.")?;
        st.published=true;
    }
    Ok(Receipt { dry_run, pages: books.iter().map(|b| b.pages).sum(), books, published: !dry_run, compressed_bytes: MAX_TOTAL-budget, decoded_bytes: decoded_total })
}

/// CLI command: import --qa-root <home/Portfolio-QA> --profile <new-name>
/// --source-dir <explicit-local-folder> [--dry-run] -- <archive basenames...>
pub fn run_library_cli(args: impl IntoIterator<Item=OsString>) -> Result<String, String> {
    let args: Vec<_> = args.into_iter().map(|a| a.into_string().map_err(|_| "Arguments must be UTF-8.".to_string())).collect::<Result<_,_>>()?;
    if args.first().map(String::as_str) != Some("import") { return Err("Expected import subcommand.".into()); }
    let mut root = None; let mut profile = None; let mut source = None; let mut dry = false;
    let mut i=1;
    while i < args.len() && args[i] != "--" {
        let flag = args[i].as_str(); i+=1;
        if flag == "--dry-run" && !dry { dry=true; continue; }
        let target = match flag {
            "--qa-root" if root.is_none() => &mut root,
            "--profile" if profile.is_none() => &mut profile,
            "--source-dir" if source.is_none() => &mut source,
            _ => return Err("Unknown or repeated option.".into()),
        };
        *target = Some(args.get(i).ok_or("Option value required.")?.clone()); i+=1;
    }
    if args.get(i).map(String::as_str) != Some("--") { return Err("Explicit -- and archive basenames required.".into()); }
    let root = PathBuf::from(root.ok_or("Explicit --qa-root required.")?);
    let home = PathBuf::from(std::env::var_os("USERPROFILE").ok_or("User profile root unavailable.")?);
    let expected = canonical_dir(&home.join("Portfolio-QA"))?;
    if canonical_dir(&root)? != expected { return Err("Only the existing local user Portfolio-QA root is allowed.".into()); }
    let receipt = ingest(&root, &PathBuf::from(source.ok_or("Explicit --source-dir required.")?),
        &profile.ok_or("Explicit --profile required.")?, &args[i+1..], dry)?;
    serde_json::to_string_pretty(&receipt).map_err(|_| "Could not encode import receipt.".into())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::io::Write;
    fn fixture(path: &Path, id: &str, variant: bool) {
        let pages: Vec<_> = (0..4).map(|i| serde_json::json!({
          "id":format!("{id}-p-{i}"),"text":if variant {"Changed phrase"} else {"A fictional sentence."},
          "text_align":"left","font_size":"md","layout":"text-only","image":null,"image_alt":"","caption":"","image_fit":"contain","audio":null
        })).collect();
        let manifest=serde_json::json!({"format":"pagemaster-archive","version":2,
           "book":{"id":id,"title":"Synthetic archive","author":"Test author","age_band":"7-9","trim":"square-8x8",
           "cover_color":"#2a5c4f","cover_image":"assets/cover.png","cover_alt":"Synthetic cover","dedication":"","credits":"","created_at":"100","updated_at":"200"},
           "pages":pages,"reader_state":[]});
        let mut z=zip::ZipWriter::new(fs::File::create(path).unwrap());
        z.start_file("manifest.json",zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(&serde_json::to_vec(&manifest).unwrap()).unwrap();
        let mut image = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(4,4,image::Rgba([5,6,7,255]))).write_to(&mut image,image::ImageFormat::Png).unwrap();
        z.start_file("assets/cover.png",zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(image.get_ref()).unwrap(); z.finish().unwrap();
    }
    #[test]
    fn cli_native_backup_dry_run_commit_reopen_and_refuse_overwrite() {
        let t=tempfile::tempdir().unwrap(); let root=t.path().join("qa"); let src=t.path().join("source");
        fs::create_dir(&root).unwrap(); fs::create_dir(&src).unwrap();
        fixture(&src.join("one.pagemaster"),"book-one",false);
        let original=fs::read(src.join("one.pagemaster")).unwrap(); let f=vec!["one.pagemaster".into()];
        let dry=ingest(&root,&src,"pagemaster-cli-fresh",&f,true).unwrap();
        assert_eq!(dry.pages,4); assert!(dry.decoded_bytes > 0); assert_eq!(dry.compressed_bytes,original.len() as u64); assert!(dry.dry_run && !dry.published); assert_eq!(fs::read_dir(&root).unwrap().count(),0);
        let save=ingest(&root,&src,"pagemaster-cli-fresh",&f,false).unwrap(); assert!(save.published);
        let db=Database::open_empty_review(&db_path(&root.join("pagemaster-cli-fresh"))).unwrap();
        let b=db.get_book("book-one").unwrap(); assert_eq!(b.pages.len(),4); assert_eq!(b.pages[0].text,"A fictional sentence.");
        assert_eq!(db.list_books().unwrap().len(),1); assert!(save.books[0].cover); assert_eq!(db.read_cover_image_bytes("book-one").unwrap().unwrap().1.as_slice(), {
            let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&original)).unwrap(); let mut image=Vec::new(); std::io::Read::read_to_end(&mut zip.by_name("assets/cover.png").unwrap(),&mut image).unwrap(); image
        }.as_slice()); drop(db);
        assert!(ingest(&root,&src,"pagemaster-cli-fresh",&f,false).is_err());
        assert_eq!(fs::read(src.join("one.pagemaster")).unwrap(),original);
    }
    #[test]
    fn cli_native_backup_decoded_budget_rejects_dry_run_and_rolls_back() {
        let t=tempfile::tempdir().unwrap(); let root=t.path().join("qa"); let src=t.path().join("source");
        fs::create_dir(&root).unwrap(); fs::create_dir(&src).unwrap();
        fixture(&src.join("one.pagemaster"),"book-one",false); fixture(&src.join("two.pagemaster"),"book-two",true);
        let one=vec!["one.pagemaster".into()];
        let dry=ingest(&root,&src,"pagemaster-cli-dry",&one,true).unwrap();
        let files=vec!["one.pagemaster".into(),"two.pagemaster".into()];
        for mode in [true,false] {
            let err=ingest_with_limit(&root,&src,"pagemaster-cli-overcap",&files,mode,dry.decoded_bytes).unwrap_err();
            assert!(err.contains("Aggregate decoded"),"{err}");
            assert_eq!(fs::read_dir(&root).unwrap().count(),0);
        }
    }
    #[test]
    fn cli_native_backup_invalid_duplicate_and_traversal_rollback() {
        let t=tempfile::tempdir().unwrap(); let root=t.path().join("qa"); let src=t.path().join("source");
        fs::create_dir(&root).unwrap(); fs::create_dir(&src).unwrap();
        fixture(&src.join("one.pagemaster"),"book-one",false); fixture(&src.join("two.pagemaster"),"book-one",true);
        fs::write(src.join("bad.pagemaster"),b"bad").unwrap();
        for f in [vec!["one.pagemaster".into(),"two.pagemaster".into()],vec!["one.pagemaster".into(),"bad.pagemaster".into()],
                  vec!["one.pagemaster".into(),"one.pagemaster".into()],vec!["../one.pagemaster".into()]] {
            assert!(ingest(&root,&src,"pagemaster-cli-rejected",&f,false).is_err());
            assert_eq!(fs::read_dir(&root).unwrap().count(),0);
        }
        assert!(ingest(&root,&src,"../owner",&["one.pagemaster".into()],false).is_err());
        assert_eq!(fs::read_dir(&root).unwrap().count(),0);
    }
}