mod backup;
mod library_cli;
pub use library_cli::run_library_cli;
mod db;
mod export_epub;
pub mod longform_epub;
mod longform_preview;
mod longform_shelf;
mod export_pdf;
mod models;
mod publication;
mod richtext;
mod tts;
mod studio;
mod asset_library;

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use db::{Database, db_path};
use models::{
    Book, BookWithPages, NewBookInput, Page, ReaderPageState, SavePageInput, UpdateBookInput,
};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use tauri::{Emitter, Manager, State, WindowEvent};
use tauri_plugin_dialog::DialogExt;

pub const ENV_REVIEW_DATA_DIR: &str = "PAGEMASTER_DATA_DIR";
pub const ENV_REVIEW_WEBVIEW2_DIR: &str = "PAGEMASTER_WEBVIEW2_DIR";
const MAX_MANUSCRIPT_BYTES: u64 = 1_048_576; // 1 MiB plain-text manuscript cap
const MAX_ART_BATCH: usize = 64;
const MAX_ART_TRAY_ITEMS: usize = 128;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RuntimeDataLayout {
    pub is_review_mode: bool,
    pub app_data_dir: Option<PathBuf>,
    pub webview_data_dir: Option<PathBuf>,
    pub cache_dir: Option<PathBuf>,
    pub config_dir: Option<PathBuf>,
    pub log_dir: Option<PathBuf>,
    pub dialog_files_dir: Option<PathBuf>,
}

fn normalized_path_key(path: &Path) -> Option<Vec<String>> {
    let mut parts: Vec<String> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => {
                parts.push(p.as_os_str().to_str()?.to_ascii_lowercase());
            }
            Component::RootDir => {
                if parts.is_empty() {
                    parts.push("/".to_string());
                }
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if parts.len() <= 1 {
                    return None;
                }
                parts.pop();
            }
            Component::Normal(seg) => {
                parts.push(seg.to_str()?.to_ascii_lowercase());
            }
        }
    }
    if parts.is_empty() { None } else { Some(parts) }
}

fn paths_overlap(a: &Path, b: &Path) -> bool {
    let (Some(ka), Some(kb)) = (normalized_path_key(a), normalized_path_key(b)) else {
        return true; // fail closed if a path cannot be normalized cleanly
    };
    let common = ka.len().min(kb.len());
    common > 0 && ka[..common] == kb[..common]
}

fn is_reparse_metadata(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

fn reject_reparse_or_file_chain(path: &Path, label: &str) -> Result<(), String> {
    let mut cur = PathBuf::new();
    let mut saw_normal = false;
    for comp in path.components() {
        cur.push(comp.as_os_str());
        if matches!(comp, Component::Normal(_)) {
            saw_normal = true;
        }
        if !saw_normal {
            continue;
        }
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if is_reparse_metadata(&meta) {
                    return Err(format!(
                        "{label} rejects symlink/junction/reparse path: {}",
                        cur.display()
                    ));
                }
                if !meta.is_dir() {
                    return Err(format!(
                        "{label} path component is not a directory: {}",
                        cur.display()
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => {
                return Err(format!(
                    "{label} could not inspect path {}: {e}",
                    cur.display()
                ));
            }
        }
    }
    Ok(())
}

fn strip_windows_verbatim(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(s) = path.to_str() {
            if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
                return PathBuf::from(format!(r"\\{rest}"));
            }
            if let Some(rest) = s.strip_prefix(r"\\?\") {
                return PathBuf::from(rest);
            }
        }
    }
    path
}

/// Resolve deepest existing ancestor via `std::fs::canonicalize` (handles 8.3 short names & aliases).
/// Fails closed if no existing ancestor can be resolved or canonicalization fails.
fn canonical_deepest_existing(path: &Path) -> Result<PathBuf, String> {
    let mut existing = path.to_path_buf();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    while !existing.exists() {
        let name = existing
            .file_name()
            .ok_or_else(|| format!("Cannot resolve canonical ancestor for {}", path.display()))?
            .to_os_string();
        tail.push(name);
        if !existing.pop() {
            return Err(format!("Cannot locate existing root for {}", path.display()));
        }
    }
    let canonical = std::fs::canonicalize(&existing).map_err(|e| {
        format!(
            "Cannot canonicalize path ancestor {} (for {}): {e}",
            existing.display(),
            path.display()
        )
    })?;
    let mut resolved = strip_windows_verbatim(canonical);
    for seg in tail.into_iter().rev() {
        resolved.push(seg);
    }
    Ok(resolved)
}

fn validate_strict_review_dir(
    raw: &OsStr,
    label: &str,
    protected_dirs: &[PathBuf],
) -> Result<PathBuf, String> {
    let s = raw
        .to_str()
        .ok_or_else(|| format!("{label} must be valid UTF-8."))?;
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Err(format!("{label} must not be empty when set."));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
    {
        return Err(format!("{label} contains invalid path characters."));
    }

    let candidate = Path::new(trimmed);
    let mut clean = PathBuf::new();
    let mut saw_root = false;
    let mut normal_count = 0_usize;

    #[cfg(windows)]
    let mut saw_disk_prefix = false;

    for comp in candidate.components() {
        match comp {
            Component::Prefix(p) => {
                #[cfg(windows)]
                {
                    if !matches!(p.kind(), std::path::Prefix::Disk(_)) {
                        return Err(format!(
                            "{label} must be a local disk path (e.g. C:\\Review\\...), not UNC or device syntax."
                        ));
                    }
                    saw_disk_prefix = true;
                }
                clean.push(p.as_os_str());
            }
            Component::RootDir => {
                #[cfg(windows)]
                if !saw_disk_prefix {
                    return Err(format!("{label} must include a drive letter (e.g. C:\\...)."));
                }
                saw_root = true;
                clean.push(comp.as_os_str());
            }
            Component::CurDir | Component::ParentDir => {
                return Err(format!(
                    "{label} must be a clean absolute path without '.' or '..' segments."
                ));
            }
            Component::Normal(seg) => {
                let seg_str = seg
                    .to_str()
                    .ok_or_else(|| format!("{label} segment must be valid UTF-8."))?;
                if seg_str.is_empty()
                    || seg_str.starts_with('$')
                    || seg_str.ends_with(' ')
                    || seg_str.ends_with('.')
                {
                    return Err(format!("{label} contains an invalid directory name segment."));
                }
                normal_count += 1;
                clean.push(seg);
            }
        }
    }

    #[cfg(windows)]
    if !saw_disk_prefix || !saw_root {
        return Err(format!("{label} must be a full absolute path."));
    }
    #[cfg(not(windows))]
    if !saw_root {
        return Err(format!("{label} must be a full absolute path."));
    }

    if normal_count < 2 {
        return Err(format!(
            "{label} must point to a dedicated subdirectory at least two levels below drive root."
        ));
    }

    let canonical_clean = canonical_deepest_existing(&clean)
        .map_err(|e| format!("{label} failed canonical path verification: {e}"))?;
    for protected in protected_dirs {
        if paths_overlap(&clean, protected) {
            return Err(format!(
                "{label} ({}) overlaps protected application path ({}).",
                clean.display(),
                protected.display()
            ));
        }
        let cp = canonical_deepest_existing(protected).map_err(|e| {
            format!(
                "{label} cannot verify separation from protected path ({}): {e}",
                protected.display()
            )
        })?;
        if paths_overlap(&canonical_clean, &cp) {
            return Err(format!(
                "{label} ({}) resolves to protected application path ({}).",
                canonical_clean.display(),
                cp.display()
            ));
        }
    }

    reject_reparse_or_file_chain(&clean, label)?;
    Ok(clean)
}

pub(crate) fn resolve_runtime_layout(
    raw_data_dir: Option<&OsStr>,
    raw_webview_dir: Option<&OsStr>,
    protected_dirs: &[PathBuf],
) -> Result<RuntimeDataLayout, String> {
    match (raw_data_dir, raw_webview_dir) {
        (None, None) => Ok(RuntimeDataLayout::default()),
        (None, Some(_)) => Err(format!(
            "{ENV_REVIEW_WEBVIEW2_DIR} cannot be set without {ENV_REVIEW_DATA_DIR}."
        )),
        (Some(raw_root), maybe_wv) => {
            let review_root =
                validate_strict_review_dir(raw_root, ENV_REVIEW_DATA_DIR, protected_dirs)?;
            let app_data_dir = review_root.join("app-data");
            let cache_dir = review_root.join("cache");
            let config_dir = review_root.join("config");
            let log_dir = review_root.join("logs");
            let dialog_files_dir = review_root.join("files");

            let webview_data_dir = match maybe_wv {
                Some(wv_raw) => {
                    let wv = validate_strict_review_dir(
                        wv_raw,
                        ENV_REVIEW_WEBVIEW2_DIR,
                        protected_dirs,
                    )?;
                    for sibling in [
                        &app_data_dir,
                        &cache_dir,
                        &config_dir,
                        &log_dir,
                        &dialog_files_dir,
                    ] {
                        if paths_overlap(&wv, sibling) {
                            return Err(format!(
                                "{ENV_REVIEW_WEBVIEW2_DIR} ({}) must not overlap isolated app subfolder ({}).",
                                wv.display(),
                                sibling.display()
                            ));
                        }
                    }
                    wv
                }
                None => review_root.join("webview2"),
            };

            let all_dirs = [
                &app_data_dir,
                &webview_data_dir,
                &cache_dir,
                &config_dir,
                &log_dir,
                &dialog_files_dir,
            ];
            let mut pre_canon: Vec<PathBuf> = Vec::with_capacity(all_dirs.len());
            for dir in all_dirs {
                reject_reparse_or_file_chain(dir, ENV_REVIEW_DATA_DIR)?;
                pre_canon.push(canonical_deepest_existing(dir).map_err(|e| {
                    format!("Could not canonicalize review subfolder before create: {e}")
                })?);
            }
            for i in 0..pre_canon.len() {
                for j in (i + 1)..pre_canon.len() {
                    if paths_overlap(&pre_canon[i], &pre_canon[j]) {
                        return Err(format!(
                            "Isolated review directories overlap canonically: {} vs {}",
                            pre_canon[i].display(),
                            pre_canon[j].display()
                        ));
                    }
                }
            }
            let mut post_canon: Vec<PathBuf> = Vec::with_capacity(all_dirs.len());
            for dir in all_dirs {
                std::fs::create_dir_all(dir).map_err(|e| {
                    format!("Could not create isolated review directory {}: {e}", dir.display())
                })?;
                reject_reparse_or_file_chain(dir, ENV_REVIEW_DATA_DIR)?;
                let canon_dir = strip_windows_verbatim(std::fs::canonicalize(dir).map_err(|e| {
                    format!(
                        "Could not canonicalize created isolated review directory {}: {e}",
                        dir.display()
                    )
                })?);
                for protected in protected_dirs {
                    let cp = canonical_deepest_existing(protected).map_err(|e| {
                        format!(
                            "Could not verify canonical separation from protected path ({}): {e}",
                            protected.display()
                        )
                    })?;
                    if paths_overlap(&canon_dir, &cp) {
                        return Err(format!(
                            "Isolated review directory ({}) resolved to protected path ({}).",
                            canon_dir.display(),
                            cp.display()
                        ));
                    }
                }
                post_canon.push(canon_dir);
            }
            for i in 0..post_canon.len() {
                for j in (i + 1)..post_canon.len() {
                    if paths_overlap(&post_canon[i], &post_canon[j]) {
                        return Err(format!(
                            "Created isolated review directories overlap canonically: {} vs {}",
                            post_canon[i].display(),
                            post_canon[j].display()
                        ));
                    }
                }
            }

            Ok(RuntimeDataLayout {
                is_review_mode: true,
                app_data_dir: Some(app_data_dir),
                webview_data_dir: Some(webview_data_dir),
                cache_dir: Some(cache_dir),
                config_dir: Some(config_dir),
                log_dir: Some(log_dir),
                dialog_files_dir: Some(dialog_files_dir),
            })
        }
    }
}

fn default_protected_dirs(identifier: &str) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(appdata).join(identifier));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join(identifier));
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let base = PathBuf::from(profile).join("AppData");
        dirs.push(base.join("Roaming").join(identifier));
        dirs.push(base.join("Local").join(identifier));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            dirs.push(exe_dir.to_path_buf());
        }
    }
    dirs
}

fn resolve_runtime_layout_from_env(identifier: &str) -> Result<RuntimeDataLayout, String> {
    let raw_data = std::env::var_os(ENV_REVIEW_DATA_DIR);
    let raw_wv = std::env::var_os(ENV_REVIEW_WEBVIEW2_DIR);
    let protected = default_protected_dirs(identifier);
    resolve_runtime_layout(raw_data.as_deref(), raw_wv.as_deref(), &protected)
}

fn file_dialog<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    window: &tauri::Window<R>,
    review_files_dir: Option<&Path>,
) -> tauri_plugin_dialog::FileDialogBuilder<R> {
    let builder = app.dialog().file().set_parent(window);
    match review_files_dir {
        Some(dir) => builder.set_directory(dir),
        None => builder,
    }
}

#[derive(Clone, Default)]
struct DirtyFlag(Arc<AtomicBool>);

// ponytail: in-memory book-scoped tray keyed by UUID so frontend never sends raw host paths; cleared on modal close/app exit.
struct ArtTrayEntry {
    book_id: String,
    path: PathBuf,
}

#[derive(Clone, Default)]
struct ArtTray(Arc<Mutex<HashMap<String, ArtTrayEntry>>>);

#[derive(serde::Serialize)]
struct ArtTrayItem {
    tray_id: String,
    name: String,
    preview_data_uri: String,
}

async fn run_blocking<T, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| format!("Background task failed: {e}"))?
}

fn require_review_mode(layout: &RuntimeDataLayout, feature: &str) -> Result<(), String> {
    if !layout.is_review_mode {
        return Err(format!(
            "{feature} is gated to explicit isolated review mode to avoid mutating normal-profile v4 databases."
        ));
    }
    Ok(())
}

fn sanitize_filename(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('-');
    if trimmed.is_empty() {
        "pagemaster-book".to_string()
    } else {
        trimmed.replace(' ', "-")
    }
}

#[cfg(test)]
#[test]
fn review_artwork_path_rejects_outside_and_oversized_files(){
    let dir=tempfile::tempdir().unwrap();
    let root=dir.path().join("files");std::fs::create_dir(&root).unwrap();
    let file=root.join("image.png");std::fs::write(&file,b"abc").unwrap();
    assert_eq!(read_review_artwork(&file,&root).unwrap(),b"abc");
    assert!(read_review_artwork(&dir.path().join("outside.png"),&root).is_err());
    assert!(read_review_artwork(&root.join("..").join("files").join("image.png"),&root).is_err());
    let large=root.join("large.png");std::fs::File::create(&large).unwrap().set_len(asset_library::MAX_ASSET_BYTES as u64+1).unwrap();
    assert!(read_review_artwork(&large,&root).is_err());
}

#[cfg(test)]
#[test]
#[ignore = "physical hardlink creation denied by review sandbox; run on supported NTFS"]
fn review_artwork_physical_hardlink_rejected(){
    let dir=tempfile::tempdir().unwrap();
    let root=dir.path().join("files");std::fs::create_dir(&root).unwrap();
    let file=root.join("image.png");std::fs::write(&file,b"abc").unwrap();
    let linked=root.join("linked.png");std::fs::hard_link(&file,&linked).unwrap();
    assert!(read_review_artwork(&file,&root).is_err());
    assert!(read_review_artwork(&linked,&root).is_err());
}

#[cfg(test)]
#[test]
fn review_artwork_catalog_is_disabled_for_normal_profile_and_reopens(){
    let dir=tempfile::tempdir().unwrap();
    let layout=RuntimeDataLayout{is_review_mode:false,app_data_dir:Some(dir.path().to_owned()),..Default::default()};
    let catalog=ReviewAssetCatalog::default();
    assert!(with_review_assets(&catalog,&layout,asset_library::list_assets).is_err());
    assert!(!dir.path().join("review-artwork.sqlite3").exists());
    let layout=RuntimeDataLayout{is_review_mode:true,..layout};
    assert!(with_review_assets(&catalog,&layout,asset_library::list_assets).unwrap().is_empty());
    drop(catalog);
    let restarted=ReviewAssetCatalog::default();
    assert!(with_review_assets(&restarted,&layout,asset_library::list_assets).unwrap().is_empty());
}

#[derive(Clone, Default)]
struct ReviewAssetCatalog(Arc<Mutex<Option<rusqlite::Connection>>>);

fn with_review_assets<T>(catalog: &ReviewAssetCatalog, layout: &RuntimeDataLayout, f: impl FnOnce(&rusqlite::Connection)->Result<T,String>) -> Result<T,String> {
    if !layout.is_review_mode { return Err("Artwork library is currently available in isolated review only.".into()); }
    let parent=layout.app_data_dir.as_ref().ok_or("Review folder unavailable")?;
    reject_reparse_or_file_chain(parent,"Artwork review")?;
    let mut guard=catalog.0.lock().map_err(|_|"Artwork library unavailable")?;
    if guard.is_none() {
        let path=parent.join("review-artwork.sqlite3");
        match std::fs::symlink_metadata(&path) {
            Ok(meta) => {
                if !meta.is_file() || is_reparse_metadata(&meta) {return Err("Unsafe artwork catalog path".into());}
                let file=std::fs::File::open(&path).map_err(|_|"Could not inspect catalog")?;
                ensure_single_link(&file)?;
            }
            Err(e) if e.kind()==std::io::ErrorKind::NotFound => {},
            Err(_) => return Err("Could not inspect artwork catalog".into()),
        }
        let conn=rusqlite::Connection::open(path).map_err(|_|"Cannot open artwork catalog")?;
        asset_library::init_catalog(&conn).map_err(|_|"Cannot initialize artwork catalog")?;
        *guard=Some(conn);
    }
    f(guard.as_ref().ok_or("Artwork database unavailable")?)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileHandleIdentity {
    pub volume: u64,
    pub file_index_hi: u64,
    pub file_index_lo: u64,
    pub byte_len: u64,
    pub final_path: PathBuf,
}

impl FileHandleIdentity {
    pub fn identity_key(&self) -> String {
        format!("{:x}:{:x}:{:x}", self.volume, self.file_index_hi, self.file_index_lo)
    }
}

pub(crate) fn validate_handle_info(attributes: u32, links: u32) -> Result<(), String> {
    if links != 1 {
        return Err("Hardlinked files (multiple directory links) are rejected for safety.".into());
    }
    if (attributes & 0x0400) != 0 {
        return Err("Reparse points / symlinks are rejected for safety.".into());
    }
    if (attributes & 0x0010) != 0 {
        return Err("Expected a regular file, not a directory.".into());
    }
    Ok(())
}

pub(crate) fn path_strictly_inside_root(candidate: &Path, canonical_root: &Path) -> bool {
    let (Some(kc), Some(kr)) = (normalized_path_key(candidate), normalized_path_key(canonical_root)) else {
        return false;
    };
    kc.len() > kr.len() && kc[..kr.len()] == kr[..]
}

fn validate_local_disk_path_syntax(path: &Path, label: &str) -> Result<(), String> {
    if !path.is_absolute() {
        return Err(format!("{label} must be an absolute local disk path."));
    }
    #[cfg(windows)]
    let mut saw_disk = false;
    let mut saw_root = false;
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => {
                #[cfg(windows)]
                {
                    if !matches!(p.kind(), std::path::Prefix::Disk(_)) {
                        return Err(format!("{label} must be a local disk path (UNC/device paths are rejected)."));
                    }
                    saw_disk = true;
                }
                let _ = p;
            }
            Component::RootDir => {
                #[cfg(windows)]
                if !saw_disk {
                    return Err(format!("{label} must specify a local drive letter."));
                }
                saw_root = true;
            }
            Component::CurDir | Component::ParentDir => {
                return Err(format!("{label} rejects '.' and '..' path traversal segments."));
            }
            Component::Normal(_) => {}
        }
    }
    if !saw_root {
        return Err(format!("{label} must be a full absolute path."));
    }
    #[cfg(windows)]
    if !saw_disk {
        return Err(format!("{label} must specify a local drive letter."));
    }
    Ok(())
}

pub(crate) fn canonical_local_disk_dir(path: &Path, label: &str) -> Result<PathBuf, String> {
    validate_local_disk_path_syntax(path, label)?;
    reject_reparse_or_file_chain(path, label)?;
    let canon_raw = std::fs::canonicalize(path)
        .map_err(|e| format!("{label} could not be resolved: {e}"))?;
    #[cfg(windows)]
    if let Some(s) = canon_raw.to_str() {
        if s.starts_with(r"\\?\UNC\") || s.starts_with(r"\\.\") {
            return Err(format!("{label} must reside on a local disk, not UNC or device namespace."));
        }
    }
    let canon = strip_windows_verbatim(canon_raw);
    validate_local_disk_path_syntax(&canon, label)?;
    let meta = std::fs::symlink_metadata(&canon)
        .map_err(|e| format!("{label} could not be inspected: {e}"))?;
    if is_reparse_metadata(&meta) || !meta.is_dir() {
        return Err(format!("{label} must be a real local directory."));
    }
    Ok(canon)
}

#[cfg(windows)]
pub(crate) fn inspect_opened_file_handle(file: &std::fs::File) -> Result<FileHandleIdentity, String> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    struct Info {
        attributes: u32,
        creation: [u32; 2],
        access: [u32; 2],
        write: [u32; 2],
        volume: u32,
        size_hi: u32,
        size_lo: u32,
        links: u32,
        index_hi: u32,
        index_lo: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetFileInformationByHandle(handle: *mut std::ffi::c_void, info: *mut Info) -> i32;
        fn GetFinalPathNameByHandleW(
            handle: *mut std::ffi::c_void,
            buf: *mut u16,
            buf_len: u32,
            flags: u32,
        ) -> u32;
    }
    let handle = file.as_raw_handle();
    let mut result = std::mem::MaybeUninit::<Info>::uninit();
    let ok = unsafe { GetFileInformationByHandle(handle, result.as_mut_ptr()) };
    if ok == 0 {
        return Err("Could not verify opened file handle identity.".into());
    }
    let info = unsafe { result.assume_init() };
    validate_handle_info(info.attributes, info.links)?;

    let mut buf = vec![0u16; 1024];
    let len = unsafe { GetFinalPathNameByHandleW(handle, buf.as_mut_ptr(), buf.len() as u32, 0) };
    if len == 0 {
        return Err("Could not resolve final path from opened file handle.".into());
    }
    if (len as usize) >= buf.len() {
        buf.resize((len as usize) + 1, 0);
        let len2 = unsafe { GetFinalPathNameByHandleW(handle, buf.as_mut_ptr(), buf.len() as u32, 0) };
        if len2 == 0 || (len2 as usize) >= buf.len() {
            return Err("Final file handle path exceeded supported length.".into());
        }
        buf.truncate(len2 as usize);
    } else {
        buf.truncate(len as usize);
    }
    let raw_os = std::ffi::OsString::from_wide(&buf);
    let raw_str = raw_os
        .to_str()
        .ok_or_else(|| "Final file path is not valid UTF-8.".to_string())?;
    if raw_str.starts_with(r"\\?\UNC\") || raw_str.starts_with(r"\\.\") {
        return Err("UNC and device file paths are rejected for bundle import.".into());
    }
    let final_path = strip_windows_verbatim(PathBuf::from(raw_str));
    validate_local_disk_path_syntax(&final_path, "Opened file handle")?;
    let byte_len = ((info.size_hi as u64) << 32) | (info.size_lo as u64);
    Ok(FileHandleIdentity {
        volume: info.volume as u64,
        file_index_hi: info.index_hi as u64,
        file_index_lo: info.index_lo as u64,
        byte_len,
        final_path,
    })
}

#[cfg(unix)]
pub(crate) fn inspect_opened_file_handle(file: &std::fs::File) -> Result<FileHandleIdentity, String> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata().map_err(|_| "Could not verify opened file handle metadata.")?;
    if !meta.is_file() {
        return Err("Expected a regular file.".into());
    }
    if meta.nlink() != 1 {
        return Err("Hardlinked files (multiple directory links) are rejected for safety.".into());
    }
    Ok(FileHandleIdentity {
        volume: meta.dev(),
        file_index_hi: 0,
        file_index_lo: meta.ino(),
        byte_len: meta.len(),
        final_path: PathBuf::new(),
    })
}

#[cfg(not(any(windows, unix)))]
pub(crate) fn inspect_opened_file_handle(_file: &std::fs::File) -> Result<FileHandleIdentity, String> {
    Err("Unsupported platform for handle-safe local file verification.".into())
}

pub(crate) fn read_handle_safe_regular_file(
    path: &Path,
    canonical_root: &Path,
    max_bytes: u64,
    remaining_budget: u64,
) -> Result<(Vec<u8>, FileHandleIdentity), String> {
    validate_local_disk_path_syntax(path, "Selected file")?;
    let parent = path
        .parent()
        .ok_or_else(|| "Selected file has no parent directory.".to_string())?;
    reject_reparse_or_file_chain(parent, "Selected file folder")?;
    let pre_meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("Could not inspect {}: {e}", path.display()))?;
    if is_reparse_metadata(&pre_meta) || !pre_meta.is_file() {
        return Err(format!("Selected entry must be a regular non-reparse file: {}", path.display()));
    }

    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ (1) + FILE_FLAG_OPEN_REPARSE_POINT (0x00200000) for no-follow open.
        options.share_mode(1).custom_flags(0x00200000);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(0x0002_0000); // O_NOFOLLOW fallback guard
    }
    let file = options
        .open(path)
        .map_err(|e| format!("Could not open {}: {e}", path.display()))?;

    let before = inspect_opened_file_handle(&file)?;
    #[cfg(windows)]
    if !path_strictly_inside_root(&before.final_path, canonical_root) {
        return Err(format!(
            "Selected file resolved outside allowed bundle root: {}",
            before.final_path.display()
        ));
    }
    let cap = max_bytes.min(remaining_budget);
    if before.byte_len == 0 {
        return Err(format!("File is empty: {}", path.display()));
    }
    if before.byte_len > max_bytes {
        return Err(format!("File exceeds per-file size limit ({max_bytes} B): {}", path.display()));
    }
    if before.byte_len > remaining_budget {
        return Err("Bundle media exceeds the aggregate input byte budget.".into());
    }

    let mut bytes = Vec::with_capacity(before.byte_len as usize);
    (&file)
        .take(cap.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Could not read {}: {e}", path.display()))?;

    let after = inspect_opened_file_handle(&file)?;
    if after.volume != before.volume
        || after.file_index_hi != before.file_index_hi
        || after.file_index_lo != before.file_index_lo
        || after.byte_len != before.byte_len
        || after.byte_len != bytes.len() as u64
        || after.final_path != before.final_path
    {
        return Err("Selected file changed while being read; import aborted.".into());
    }
    #[cfg(windows)]
    if !path_strictly_inside_root(&after.final_path, canonical_root) {
        return Err("Selected file escaped allowed bundle root while being read.".into());
    }
    let post_meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("Could not re-inspect {}: {e}", path.display()))?;
    if is_reparse_metadata(&post_meta) || !post_meta.is_file() {
        return Err("Selected file path was swapped during read; import aborted.".into());
    }
    let _ = canonical_root;
    Ok((bytes, after))
}

fn ensure_single_link(file: &std::fs::File) -> Result<(), String> {
    let _ = inspect_opened_file_handle(file)?;
    Ok(())
}

fn read_review_artwork(path:&Path, root:&Path)->Result<Vec<u8>,String>{
    // Review only: operator places selected originals under the isolated dialog directory.
    if !path.is_absolute() || path.components().any(|p| matches!(p,Component::ParentDir|Component::CurDir)) || !path.starts_with(root) || path==root {
        return Err("Choose an artwork file inside the isolated review files folder.".into());
    }
    reject_reparse_or_file_chain(path.parent().ok_or("Missing artwork folder")?,"Artwork import")?;
    let meta=std::fs::symlink_metadata(path).map_err(|_|"Artwork file unavailable")?;
    if !meta.is_file() || is_reparse_metadata(&meta) || meta.len()==0 || meta.len()>asset_library::MAX_ASSET_BYTES as u64 {return Err("Artwork file is not a supported bounded regular file".into());}
    let mut options=std::fs::OpenOptions::new(); options.read(true);
    #[cfg(windows)] { use std::os::windows::fs::OpenOptionsExt; options.share_mode(1).custom_flags(0x00200000); }
    let file=options.open(path).map_err(|_|"Could not open artwork")?;
    ensure_single_link(&file)?;
    let opened=file.metadata().map_err(|_|"Artwork unavailable")?;
    if !opened.is_file() || is_reparse_metadata(&opened) || opened.len()!=meta.len(){return Err("Artwork changed during selection".into());}
    let mut bytes=Vec::new();
    file.take(asset_library::MAX_ASSET_BYTES as u64+1).read_to_end(&mut bytes).map_err(|_|"Could not read artwork")?;
    if bytes.len()!=opened.len() as usize {return Err("Artwork changed during import".into());}
    Ok(bytes)
}

/// Native picker is the only authority for the source path. No frontend path
/// argument or persistent library state. Keep selected content in one bounded
/// ephemeral preview and discard any stale picker completion.
// Read exactly the selected local file using the existing no-follow,
// single-link, bounded same-handle reader. Review confinement is checked
// against the handle's final path, not a prior path lookup.
fn read_selected_longform(path:&Path,review_root:Option<&Path>)->Result<longform_preview::Prepared,String>{
    if !path.extension().and_then(|v|v.to_str()).is_some_and(|e|e.eq_ignore_ascii_case("epub")){
        return Err("Select an EPUB file".into());
    }
    validate_local_disk_path_syntax(path,"Selected EPUB").map_err(|_|"Select a regular local EPUB file")?;
    #[cfg(not(windows))]
    { let _=review_root; return Err("Same-handle local EPUB confinement is currently supported on Windows only".into()); }
    #[cfg(windows)]
    {
        let root=canonical_local_disk_dir(review_root.unwrap_or(path.parent().ok_or("Selected EPUB has no parent")?),"EPUB files directory")
            .map_err(|_|"Selected EPUB directory is not a regular local directory")?;
        if !path_strictly_inside_root(path,&root){return Err("Select an EPUB inside the permitted files directory".into());}
        let cap=longform_epub::ARCHIVE_MAX as u64;
        let (bytes,identity)=read_handle_safe_regular_file(path,&root,cap,cap)
            .map_err(|_|"Selected EPUB failed regular-file, identity, confinement or size checks")?;
        if normalized_path_key(path)!=normalized_path_key(&identity.final_path){
            return Err("Selected EPUB path changed during reading".into());
        }
        longform_preview::inspect_selected_bytes(bytes)
    }
}
#[tauri::command]
async fn open_longform_preview(
    app:tauri::AppHandle,window:tauri::Window,owner:String,
    preview:State<'_,longform_preview::PreviewStore>,layout:State<'_,RuntimeDataLayout>
)->Result<Option<longform_preview::PreviewHeader>,String>{
    let review_root=if layout.is_review_mode {
        Some(layout.dialog_files_dir.clone().ok_or("Review files directory unavailable")?)
    }else{None};
    let (permit,caller)=preview.begin(owner)?;
    let result=run_blocking(move||{
        let result=(||{
            let picked=file_dialog(&app,&window,review_root.as_deref())
                .set_title("Read local EPUB (no import)").add_filter("EPUB",&["epub"])
                .blocking_pick_file();
            let Some(picked)=picked else{return Ok(None);};
            let path=picked.into_path().map_err(|_|"Invalid EPUB location")?;
            read_selected_longform(&path,review_root.as_deref()).map(Some)
        })();
        permit.finish(result)
    }).await;
    caller.complete();
    result
}
#[tauri::command]
async fn list_longform_library(shelf:State<'_,longform_shelf::ShelfStore>)->Result<longform_shelf::ShelfListing,String>{
    let shelf=shelf.inner().clone();run_blocking(move||shelf.list()).await
}
#[tauri::command]
async fn add_longform_library(
    shelf:State<'_,longform_shelf::ShelfStore>,preview:State<'_,longform_preview::PreviewStore>,owner:String,session:String
)->Result<longform_shelf::AddResult,String>{
    let shelf=shelf.inner().clone();let preview=preview.inner().clone();
    run_blocking(move||{let bytes=preview.admission_bytes(&owner,&session)?;shelf.add(&bytes)}).await
}
#[tauri::command]
async fn open_longform_library(
    shelf:State<'_,longform_shelf::ShelfStore>,preview:State<'_,longform_preview::PreviewStore>,owner:String,id:String
)->Result<Option<longform_preview::PreviewHeader>,String>{
    let shelf=shelf.inner().clone();
    let (permit,caller)=preview.begin(owner)?;
    let result=run_blocking(move||permit.finish(shelf.reopen(&id).map(Some))).await;
    caller.complete();result
}
#[tauri::command]
fn longform_chapter(preview:State<'_,longform_preview::PreviewStore>,session:String,index:usize,start:usize)
    ->Result<longform_preview::ChapterChunk,String>{preview.chapter(&session,index,start)}
#[derive(serde::Serialize)]
struct LongformRasterResponse {
    data_uri:String,width:u32,height:u32,source_width:u32,source_height:u32,
    source_sha256:String,edition_sha256:String,
}
#[tauri::command]
async fn longform_art(preview:State<'_,longform_preview::PreviewStore>,session:String,chapter:usize,resource_id:usize)
    ->Result<LongformRasterResponse,String>{
    let preview=preview.inner().clone();
    run_blocking(move||{
        let r=preview.art(&session,chapter,resource_id)?;
        Ok(LongformRasterResponse{data_uri:format!("data:image/png;base64,{}",BASE64.encode(r.png)),width:r.width,height:r.height,
            source_width:r.source_width,source_height:r.source_height,source_sha256:r.source_sha256,edition_sha256:r.edition_sha256})
    }).await
}
#[tauri::command]
fn close_longform_preview(preview:State<'_,longform_preview::PreviewStore>,owner:String)->Result<(),String>{preview.close(&owner)}

#[tauri::command]
async fn list_review_artwork(catalog:State<'_,ReviewAssetCatalog>,layout:State<'_,RuntimeDataLayout>)->Result<Vec<asset_library::AssetRecord>,String>{
    let catalog=catalog.inner().clone(); let layout=layout.inner().clone();
    run_blocking(move||with_review_assets(&catalog,&layout,asset_library::list_assets)).await
}
#[tauri::command]
async fn import_review_artwork(app:tauri::AppHandle,window:tauri::Window,catalog:State<'_,ReviewAssetCatalog>,layout:State<'_,RuntimeDataLayout>,role:String,label:String,metadata:String)->Result<Option<asset_library::AssetRecord>,String>{
    if !layout.is_review_mode {return Err("Artwork import requires isolated review".into());}
    let files=layout.dialog_files_dir.clone().ok_or("Review files directory unavailable")?;
    let selected_dir=files.clone();
    let picked=run_blocking(move||Ok(file_dialog(&app,&window,Some(&selected_dir)).set_title("Import real artwork").add_filter("PNG, JPEG, WebP",&["png","jpg","jpeg","webp"]).blocking_pick_file())).await?;
    let Some(picked)=picked else{return Ok(None)};
    let path=picked.into_path().map_err(|_|"Invalid artwork location")?;
    let catalog=catalog.inner().clone(); let layout=layout.inner().clone();
    run_blocking(move||{
        let bytes=read_review_artwork(&path,&files)?;
        with_review_assets(&catalog,&layout,|conn|asset_library::import_asset(conn,&role,&label,&metadata,&bytes)).map(Some)
    }).await
}
#[tauri::command]
async fn thumbnail_review_artwork(catalog:State<'_,ReviewAssetCatalog>,layout:State<'_,RuntimeDataLayout>,id:String)->Result<String,String>{
    let catalog=catalog.inner().clone();let layout=layout.inner().clone();
    run_blocking(move||with_review_assets(&catalog,&layout,|conn|asset_library::thumbnail_bytes(conn,&id).map(|bytes|format!("data:image/png;base64,{}",BASE64.encode(bytes))))).await
}
#[tauri::command]
async fn edit_review_artwork(catalog:State<'_,ReviewAssetCatalog>,layout:State<'_,RuntimeDataLayout>,id:String,label:String,metadata:String)->Result<asset_library::AssetRecord,String>{
    let catalog=catalog.inner().clone();let layout=layout.inner().clone();
    run_blocking(move||with_review_assets(&catalog,&layout,|conn|asset_library::edit_asset(conn,&id,Some(&label),Some(&metadata)))).await
}

#[tauri::command]
async fn review_artwork_target(
    db:State<'_,Database>, layout:State<'_,RuntimeDataLayout>, dirty:State<'_,DirtyFlag>,
    book_id:String, page_id:Option<String>,
)->Result<db::ArtworkTarget,String>{
    if !layout.is_review_mode || dirty.0.load(Ordering::SeqCst){return Err("Save or cancel edits before selecting an artwork target in isolated review.".into());}
    let db=db.inner().clone();
    run_blocking(move||db.review_artwork_target(&book_id,page_id.as_deref())).await
}

#[tauri::command]
async fn assign_gallery_artwork(
    db:State<'_,Database>, catalog:State<'_,ReviewAssetCatalog>,layout:State<'_,RuntimeDataLayout>,
    dirty:State<'_,DirtyFlag>, asset_id:String, expected:db::ArtworkTarget, replace:bool,
)->Result<db::ArtworkTarget,String>{
    if !layout.is_review_mode || dirty.0.load(Ordering::SeqCst){return Err("Save or cancel changes before assigning artwork in isolated review.".into());}
    let db=db.inner().clone();let catalog=catalog.inner().clone();let layout=layout.inner().clone();let dirty=dirty.0.clone();
    run_blocking(move||{
        let (record,bytes)=with_review_assets(&catalog,&layout,|conn|{
            let record=asset_library::get_asset(conn,&asset_id)?;
            let bytes=asset_library::preview_bytes(conn,&asset_id,asset_library::MAX_ASSET_BYTES)?;
            Ok((record,bytes))
        })?;
        if dirty.load(Ordering::SeqCst){return Err("Save or cancel unsaved changes first.".into());}
        db.assign_review_artwork(&expected,replace,&record,&bytes)
    }).await
}

#[tauri::command]
async fn review_scene_reference_board(
    db:State<'_,Database>,layout:State<'_,RuntimeDataLayout>,dirty:State<'_,DirtyFlag>,
    book_id:String,page_id:Option<String>,
)->Result<db::SceneReferenceBoard,String>{
    if !layout.is_review_mode || dirty.0.load(Ordering::SeqCst){return Err("Scene references require a saved isolated review target.".into());}
    let db=db.inner().clone();
    run_blocking(move||db.review_scene_reference_board(&book_id,page_id.as_deref())).await
}
#[tauri::command]
async fn save_scene_reference(
    db:State<'_,Database>,layout:State<'_,RuntimeDataLayout>,catalog:State<'_,ReviewAssetCatalog>,dirty:State<'_,DirtyFlag>,
    expected:db::SceneReferenceBoard,asset_id:String,replace:bool,
)->Result<db::SceneReferenceBoard,String>{
    if !layout.is_review_mode || dirty.0.load(Ordering::SeqCst){return Err("Save or cancel unsaved changes before attaching a reference.".into());}
    let db=db.inner().clone();let layout=layout.inner().clone();let catalog=catalog.inner().clone();let dirty=dirty.0.clone();
    run_blocking(move||{
        let (record,bytes)=with_review_assets(&catalog,&layout,|conn|{
            let record=asset_library::get_asset(conn,&asset_id)?;
            if !db::SCENE_REFERENCE_ROLES.contains(&record.role.as_str()){return Err("Choose a valid reference asset role.".into());}
            let bytes=asset_library::preview_bytes(conn,&asset_id,asset_library::MAX_ASSET_BYTES)?;
            Ok((record,bytes))
        })?;
        if dirty.load(Ordering::SeqCst){return Err("Save or cancel unsaved changes first.".into());}
        db.save_review_scene_reference(&expected,&record,&bytes,replace)
    }).await
}
#[tauri::command]
async fn remove_scene_reference(
    db:State<'_,Database>,layout:State<'_,RuntimeDataLayout>,dirty:State<'_,DirtyFlag>,
    expected:db::SceneReferenceBoard,role:String,confirm:bool,
)->Result<db::SceneReferenceBoard,String>{
    if !layout.is_review_mode || dirty.0.load(Ordering::SeqCst){return Err("Save or cancel unsaved changes before removing a reference.".into());}
    let db=db.inner().clone();let dirty=dirty.0.clone();
    run_blocking(move||{
        if dirty.load(Ordering::SeqCst){return Err("Save or cancel unsaved changes first.".into());}
        db.remove_review_scene_reference(&expected,&role,confirm)
    }).await
}

#[tauri::command]
fn set_dirty_state(dirty: State<'_, DirtyFlag>, is_dirty: bool) {
    dirty.0.store(is_dirty, Ordering::SeqCst);
}

#[tauri::command]
fn confirm_close(window: tauri::Window, dirty: State<'_, DirtyFlag>) -> Result<(), String> {
    dirty.0.store(false, Ordering::SeqCst);
    window
        .destroy()
        .map_err(|e| format!("Could not close window: {e}"))
}

#[tauri::command]
async fn list_books(state: State<'_, Database>) -> Result<Vec<Book>, String> {
    let db = state.inner().clone();
    run_blocking(move || db.list_books()).await
}

#[tauri::command]
async fn get_book(state: State<'_, Database>, id: String) -> Result<BookWithPages, String> {
    let db = state.inner().clone();
    run_blocking(move || db.get_book(&id)).await
}

#[tauri::command]
async fn create_book(
    state: State<'_, Database>,
    input: NewBookInput,
) -> Result<BookWithPages, String> {
    let db = state.inner().clone();
    run_blocking(move || db.create_book(&input)).await
}

#[tauri::command]
async fn delete_book(state: State<'_, Database>, id: String) -> Result<(), String> {
    let db = state.inner().clone();
    run_blocking(move || db.delete_book(&id)).await
}

#[tauri::command]
async fn update_book(state: State<'_, Database>, input: UpdateBookInput) -> Result<Book, String> {
    let db = state.inner().clone();
    run_blocking(move || db.update_book(&input)).await
}

#[tauri::command]
async fn pick_cover_image(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
    id: String,
) -> Result<Option<Book>, String> {
    let files_dir = layout.dialog_files_dir.clone();
    let selected = run_blocking(move || {
        Ok(file_dialog(&app, &window, files_dir.as_deref())
            .set_title("Choose Book Cover Image")
            .add_filter("Images (PNG, JPG, WebP)", &["png", "jpg", "jpeg", "webp"])
            .blocking_pick_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not open the selected image location: {e}"))?;
    let db = state.inner().clone();
    let updated = run_blocking(move || db.set_cover_image(&id, &path)).await?;
    Ok(Some(updated))
}

#[tauri::command]
async fn remove_cover_image(state: State<'_, Database>, id: String) -> Result<Book, String> {
    let db = state.inner().clone();
    run_blocking(move || db.remove_cover_image(&id)).await
}

#[tauri::command]
async fn read_cover_image(
    state: State<'_, Database>,
    id: String,
) -> Result<Option<String>, String> {
    let db = state.inner().clone();
    run_blocking(move || db.read_cover_image_data_uri(&id)).await
}

#[tauri::command]
async fn save_page(state: State<'_, Database>, input: SavePageInput) -> Result<Page, String> {
    let db = state.inner().clone();
    run_blocking(move || db.save_page(&input)).await
}

#[tauri::command]
async fn pick_page_image(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
    id: String,
    page_id: String,
) -> Result<Option<Page>, String> {
    let files_dir = layout.dialog_files_dir.clone();
    let selected = run_blocking(move || {
        Ok(file_dialog(&app, &window, files_dir.as_deref())
            .set_title("Choose Page Illustration")
            .add_filter("Images (PNG, JPG, WebP)", &["png", "jpg", "jpeg", "webp"])
            .blocking_pick_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not open the selected image location: {e}"))?;
    let db = state.inner().clone();
    let updated = run_blocking(move || db.set_page_image(&id, &page_id, &path)).await?;
    Ok(Some(updated))
}

#[tauri::command]
async fn remove_page_image(
    state: State<'_, Database>,
    id: String,
    page_id: String,
) -> Result<Page, String> {
    let db = state.inner().clone();
    run_blocking(move || db.remove_page_image(&id, &page_id)).await
}

#[tauri::command]
async fn read_page_image(
    state: State<'_, Database>,
    id: String,
    page_id: String,
) -> Result<Option<String>, String> {
    let db = state.inner().clone();
    run_blocking(move || db.read_page_image_data_uri(&id, &page_id)).await
}

#[tauri::command]
async fn pick_page_audio(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
    id: String,
    page_id: String,
) -> Result<Option<Page>, String> {
    let files_dir = layout.dialog_files_dir.clone();
    let selected = run_blocking(move || {
        Ok(file_dialog(&app, &window, files_dir.as_deref())
            .set_title("Choose Page Narration Audio")
            .add_filter(
                "Audio (WAV, MP3, OGG, M4A, WebM)",
                &["wav", "mp3", "ogg", "m4a", "webm"],
            )
            .blocking_pick_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not open the selected audio location: {e}"))?;
    let db = state.inner().clone();
    let is_review_mode = layout.is_review_mode;
    let updated = run_blocking(move || {
        db.set_page_audio_in_mode(&id, &page_id, &path, is_review_mode)
    })
    .await?;
    Ok(Some(updated))
}

#[tauri::command]
async fn save_page_audio_bytes(
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
    id: String,
    page_id: String,
    audio_base64: String,
) -> Result<Page, String> {
    let db = state.inner().clone();
    let is_review_mode = layout.is_review_mode;
    run_blocking(move || {
        let bytes = BASE64
            .decode(audio_base64.trim())
            .map_err(|_| "Could not decode recorded audio data.".to_string())?;
        db.set_page_audio_bytes_in_mode(&id, &page_id, &bytes, is_review_mode)
    })
    .await
}

#[tauri::command]
async fn remove_page_audio(
    state: State<'_, Database>,
    id: String,
    page_id: String,
) -> Result<Page, String> {
    let db = state.inner().clone();
    run_blocking(move || db.remove_page_audio(&id, &page_id)).await
}

#[tauri::command]
async fn read_page_audio(
    state: State<'_, Database>,
    id: String,
    page_id: String,
) -> Result<Option<String>, String> {
    let db = state.inner().clone();
    run_blocking(move || db.read_page_audio_data_uri(&id, &page_id)).await
}

#[tauri::command]
async fn list_offline_voices() -> Result<Vec<tts::OfflineVoice>, String> {
    run_blocking(tts::list_offline_voices).await
}

#[tauri::command]
async fn generate_page_tts(
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
    dirty: State<'_, DirtyFlag>,
    id: String,
    page_id: String,
    voice: Option<String>,
    rate: Option<i32>,
) -> Result<Page, String> {
    if dirty.0.load(Ordering::SeqCst) {
        return Err("Save or discard unsaved page edits before generating narration.".into());
    }
    let db = state.inner().clone();
    let scratch_dir = layout.cache_dir.clone();
    let is_review_mode = layout.is_review_mode;
    let dirty_flag = dirty.0.clone();
    run_blocking(move || {
        let book = db.get_book(&id)?;
        if book.book.is_sample {
            return Err("The sample book is read-only.".into());
        }
        let page = book
            .pages
            .iter()
            .find(|p| p.id == page_id)
            .ok_or_else(|| "Page not found.".to_string())?;
        if publication::blank(&page.text) {
            return Err("This page is empty. Save story text before generating narration.".into());
        }
        let expected_text = page.text.clone();
        let expected_text_sha256 = studio::sha256_hex(expected_text.as_bytes());
        let expected_prior_audio = page.audio_file.clone();

        let temp_base = scratch_dir.clone().unwrap_or_else(std::env::temp_dir);
        let temp_wav = temp_base.join(format!("pagemaster-tts-out-{}.wav", uuid::Uuid::new_v4()));
        let rate_val = rate.unwrap_or(0);
        let synth_res = tts::synthesize_to_wav_in_dir(
            &expected_text,
            voice.as_deref(),
            rate_val,
            &temp_wav,
            scratch_dir.as_deref(),
        );
        if let Err(e) = synth_res {
            let _ = std::fs::remove_file(&temp_wav);
            return Err(e);
        }
        if dirty_flag.load(Ordering::SeqCst) {
            let _ = std::fs::remove_file(&temp_wav);
            return Err(
                "Unsaved edits were detected before saving narration. Existing audio was kept."
                    .into(),
            );
        }
        let meta = if is_review_mode {
            Some(db::NarrationMetaWrite {
                source_kind: "windows-offline-tts",
                voice_name: voice.as_deref().unwrap_or(""),
                speech_rate: rate_val,
            })
        } else {
            None
        };
        let saved = db.attach_page_audio_cas(
            &id,
            &page_id,
            &temp_wav,
            &expected_text_sha256,
            expected_prior_audio.as_deref(),
            meta,
        );
        let _ = std::fs::remove_file(&temp_wav);
        saved
    })
    .await
}

#[tauri::command]
async fn get_studio_config(
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
    id: String,
) -> Result<studio::IllustrationSettings, String> {
    require_review_mode(&layout, "Art Direction & Studio settings")?;
    let db = state.inner().clone();
    run_blocking(move || db.get_studio_config(&id)).await
}

#[tauri::command]
async fn save_studio_config(
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
    input: studio::SaveIllustrationSettingsInput,
) -> Result<studio::IllustrationSettings, String> {
    require_review_mode(&layout, "Art Direction & Studio settings")?;
    let db = state.inner().clone();
    run_blocking(move || db.save_studio_config(&input)).await
}

#[tauri::command]
async fn list_scene_prompts(
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
    id: String,
) -> Result<Vec<studio::ScenePromptNote>, String> {
    require_review_mode(&layout, "Scene prompt notes")?;
    let db = state.inner().clone();
    run_blocking(move || db.list_scene_prompts(&id)).await
}

#[tauri::command]
async fn save_scene_prompt(
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
    id: String,
    page_id: Option<String>,
    prompt_text: String,
) -> Result<studio::ScenePromptNote, String> {
    require_review_mode(&layout, "Scene prompt notes")?;
    let db = state.inner().clone();
    run_blocking(move || db.save_scene_prompt(&id, page_id.as_deref(), &prompt_text)).await
}

#[tauri::command]
async fn estimate_illustration_job(
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
    id: String,
    target_count: usize,
) -> Result<studio::IllustrationEstimate, String> {
    require_review_mode(&layout, "Illustration provider estimates")?;
    let db = state.inner().clone();
    run_blocking(move || {
        let count = target_count.clamp(1, 64);
        let cfg = db.get_studio_config(&id)?;
        if !cfg.enabled || cfg.provider == studio::PROVIDER_DISABLED {
            return Err("Enable an optional illustration provider in Art Direction & Provider Settings first.".into());
        }
        let adapter = studio::provider_for(&cfg.provider)?;
        Ok(adapter.estimate(&cfg.model, count))
    })
    .await
}

#[tauri::command]
async fn list_narration_status(
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
    id: String,
) -> Result<Vec<db::PageNarrationStatus>, String> {
    require_review_mode(&layout, "Narration revision metadata")?;
    let db = state.inner().clone();
    run_blocking(move || db.list_page_narration_status(&id)).await
}

#[tauri::command]
async fn add_page(state: State<'_, Database>, id: String) -> Result<BookWithPages, String> {
    let db = state.inner().clone();
    run_blocking(move || db.add_page(&id)).await
}

#[tauri::command]
async fn delete_page(
    state: State<'_, Database>,
    id: String,
    page_id: String,
) -> Result<BookWithPages, String> {
    let db = state.inner().clone();
    run_blocking(move || db.delete_page(&id, &page_id)).await
}

#[tauri::command]
async fn reorder_page(
    state: State<'_, Database>,
    id: String,
    page_id: String,
    direction: String,
) -> Result<BookWithPages, String> {
    let db = state.inner().clone();
    run_blocking(move || db.reorder_page(&id, &page_id, &direction)).await
}

#[tauri::command]
async fn move_page(
    state: State<'_, Database>,
    id: String,
    page_id: String,
    target_position: i64,
) -> Result<BookWithPages, String> {
    let db = state.inner().clone();
    run_blocking(move || db.move_page(&id, &page_id, target_position)).await
}

#[tauri::command]
async fn pick_manuscript_text(
    app: tauri::AppHandle,
    window: tauri::Window,
    layout: State<'_, RuntimeDataLayout>,
) -> Result<Option<String>, String> {
    let files_dir = layout.dialog_files_dir.clone();
    let selected = run_blocking(move || {
        Ok(file_dialog(&app, &window, files_dir.as_deref())
            .set_title("Choose Manuscript File")
            .add_filter("Plain Text / Markdown (.txt, .md)", &["txt", "md"])
            .blocking_pick_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not open the selected manuscript location: {e}"))?;
    let text = run_blocking(move || {
        let file = std::fs::File::open(&path)
            .map_err(|e| format!("Could not open manuscript file: {e}"))?;
        let mut bytes = Vec::new();
        file.take(MAX_MANUSCRIPT_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Could not read manuscript file: {e}"))?;
        if bytes.len() as u64 > MAX_MANUSCRIPT_BYTES {
            return Err("Manuscript file exceeds the 1 MiB text limit.".into());
        }
        let s = String::from_utf8(bytes)
            .map_err(|_| "Manuscript file must be UTF-8 plain text or Markdown.".to_string())?;
        Ok(s.strip_prefix('\u{feff}').unwrap_or(&s).to_string())
    })
    .await?;
    Ok(Some(text))
}

#[tauri::command]
async fn apply_manuscript_pages(
    state: State<'_, Database>,
    id: String,
    pages: Vec<String>,
) -> Result<BookWithPages, String> {
    let db = state.inner().clone();
    run_blocking(move || db.apply_manuscript_pages(&id, &pages)).await
}

#[tauri::command]
async fn get_reader_state(
    state: State<'_, Database>,
    id: String,
) -> Result<Vec<ReaderPageState>, String> {
    let db = state.inner().clone();
    run_blocking(move || db.list_reader_state(&id)).await
}

#[tauri::command]
async fn save_reader_state(
    state: State<'_, Database>,
    id: String,
    page_key: String,
    note_text: String,
    ink_json: String,
) -> Result<ReaderPageState, String> {
    let db = state.inner().clone();
    run_blocking(move || db.save_reader_state(&id, &page_key, &note_text, &ink_json)).await
}

#[tauri::command]
fn clear_art_tray(tray: State<'_, ArtTray>, id: String) -> Result<(), String> {
    let mut map = tray
        .0
        .lock()
        .map_err(|_| "Could not access artwork tray.".to_string())?;
    map.retain(|_, entry| entry.book_id != id);
    Ok(())
}

#[tauri::command]
async fn pick_art_batch(
    app: tauri::AppHandle,
    window: tauri::Window,
    tray: State<'_, ArtTray>,
    layout: State<'_, RuntimeDataLayout>,
    id: String,
) -> Result<Vec<ArtTrayItem>, String> {
    if id.trim().is_empty() {
        return Err("Open a book before selecting artwork.".into());
    }
    let files_dir = layout.dialog_files_dir.clone();
    let selected = run_blocking(move || {
        Ok(file_dialog(&app, &window, files_dir.as_deref())
            .set_title("Choose Page & Cover Artwork")
            .add_filter("Images (PNG, JPG, WebP)", &["png", "jpg", "jpeg", "webp"])
            .blocking_pick_files())
    })
    .await?;

    let Some(file_paths) = selected else {
        return Ok(Vec::new());
    };
    if file_paths.len() > MAX_ART_BATCH {
        return Err(format!("Select {MAX_ART_BATCH} images or fewer at a time."));
    }
    let mut paths = Vec::with_capacity(file_paths.len());
    for fp in file_paths {
        paths.push(
            fp.into_path()
                .map_err(|e| format!("Could not open selected image location: {e}"))?,
        );
    }

    let tray_state = tray.inner().clone();
    run_blocking(move || {
        let mut items = Vec::with_capacity(paths.len());
        let mut staged: Vec<(String, PathBuf)> = Vec::with_capacity(paths.len());
        for path in paths {
            let (bytes, ext) = db::read_validated_image_file(&path)?;
            let mime = db::mime_for_ext(ext)
                .ok_or_else(|| "Unsupported image format.".to_string())?;
            let tray_id = uuid::Uuid::new_v4().to_string();
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("artwork")
                .to_string();
            let preview_data_uri = format!("data:{mime};base64,{}", BASE64.encode(&bytes));
            staged.push((tray_id.clone(), path));
            items.push(ArtTrayItem {
                tray_id,
                name,
                preview_data_uri,
            });
        }
        let mut map = tray_state
            .0
            .lock()
            .map_err(|_| "Could not access artwork tray.".to_string())?;
        if map.len() + staged.len() > MAX_ART_TRAY_ITEMS {
            return Err(format!(
                "Art tray is full ({MAX_ART_TRAY_ITEMS} items). Close and reopen Import Story & Art to clear it."
            ));
        }
        for (tid, path) in staged {
            map.insert(
                tid,
                ArtTrayEntry {
                    book_id: id.clone(),
                    path,
                },
            );
        }
        Ok(items)
    })
    .await
}

#[tauri::command]
async fn assign_art_from_tray(
    state: State<'_, Database>,
    tray: State<'_, ArtTray>,
    id: String,
    tray_id: String,
    page_id: Option<String>,
) -> Result<BookWithPages, String> {
    let path = {
        let map = tray
            .0
            .lock()
            .map_err(|_| "Could not access artwork tray.".to_string())?;
        let entry = map
            .get(&tray_id)
            .ok_or_else(|| "Artwork item expired. Pick the image file again.".to_string())?;
        if entry.book_id != id {
            return Err("Artwork item belongs to a different book.".into());
        }
        entry.path.clone()
    };
    let db = state.inner().clone();
    run_blocking(move || {
        match page_id {
            None => {
                let _ = db.set_cover_image(&id, &path)?;
            }
            Some(pid) => {
                let _ = db.set_page_image(&id, &pid, &path)?;
            }
        }
        db.get_book(&id)
    })
    .await
}

#[tauri::command]
async fn export_publication(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
    id: String,
) -> Result<Option<String>, String> {
    let db = state.inner().clone();
    let book = run_blocking(move || {
        let book = db.get_book(&id)?;
        let _ = publication::from_book(&book)?;
        Ok(book)
    })
    .await?;

    let default_name = format!("{}.json", sanitize_filename(&book.book.title));
    let files_dir = layout.dialog_files_dir.clone();
    let selected = run_blocking(move || {
        Ok(file_dialog(&app, &window, files_dir.as_deref())
            .set_title("Export Pagemaster Backup (JSON)")
            .set_file_name(&default_name)
            .add_filter("Pagemaster Backup (JSON)", &["json"])
            .blocking_save_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not use the selected file location: {e}"))?;
    let display = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("book.json")
        .to_string();
    run_blocking(move || publication::save_to_path(&book, &path)).await?;
    Ok(Some(display))
}

#[tauri::command]
async fn export_epub(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
    id: String,
) -> Result<Option<String>, String> {
    let db = state.inner().clone();
    let book = run_blocking(move || {
        let book = db.get_book(&id)?;
        let _ = publication::from_book(&book)?;
        Ok(book)
    })
    .await?;

    let default_name = format!("{}.epub", sanitize_filename(&book.book.title));
    let files_dir = layout.dialog_files_dir.clone();
    let selected = run_blocking(move || {
        Ok(file_dialog(&app, &window, files_dir.as_deref())
            .set_title("Export EPUB eBook")
            .set_file_name(&default_name)
            .add_filter("EPUB eBook", &["epub"])
            .blocking_save_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not use the selected file location: {e}"))?;
    let display = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("book.epub")
        .to_string();
    let db_for_export = state.inner().clone();
    run_blocking(move || export_epub::save_epub_to_path(&db_for_export, &book, &path)).await?;
    Ok(Some(display))
}

#[tauri::command]
async fn preflight_pdf(
    state: State<'_, Database>,
    id: String,
    include_bleed: Option<bool>,
) -> Result<export_pdf::PdfPreflightReport, String> {
    let options = export_pdf::PdfExportOptions {
        include_bleed: include_bleed.unwrap_or(false),
    };
    let db = state.inner().clone();
    run_blocking(move || {
        let book = db.get_book(&id)?;
        let _ = publication::from_book(&book)?;
        export_pdf::preflight_pdf(&db, &book, options)
    })
    .await
}

#[tauri::command]
async fn export_pdf(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
    id: String,
    include_bleed: Option<bool>,
) -> Result<Option<String>, String> {
    let options = export_pdf::PdfExportOptions {
        include_bleed: include_bleed.unwrap_or(false),
    };
    let db = state.inner().clone();
    let book = run_blocking(move || {
        let book = db.get_book(&id)?;
        let _ = publication::from_book(&book)?;
        let report = export_pdf::preflight_pdf(&db, &book, options)?;
        if !report.ok_to_export {
            return Err(report.summary_error());
        }
        Ok(book)
    })
    .await?;

    let default_name = format!("{}.pdf", sanitize_filename(&book.book.title));
    let dialog_title = if options.include_bleed {
        "Export Print-Ready PDF (0.125 in Bleed)"
    } else {
        "Export Print-Ready PDF"
    };
    let files_dir = layout.dialog_files_dir.clone();
    let selected = run_blocking(move || {
        Ok(file_dialog(&app, &window, files_dir.as_deref())
            .set_title(dialog_title)
            .set_file_name(&default_name)
            .add_filter("PDF Document", &["pdf"])
            .blocking_save_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not use the selected file location: {e}"))?;
    let display = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("book.pdf")
        .to_string();
    let db_for_export = state.inner().clone();
    run_blocking(move || {
        export_pdf::save_pdf_to_path_with_options(&db_for_export, &book, &path, options)
    })
    .await?;
    Ok(Some(display))
}

#[tauri::command]
async fn import_publication(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
) -> Result<Option<BookWithPages>, String> {
    let files_dir = layout.dialog_files_dir.clone();
    let selected = run_blocking(move || {
        Ok(file_dialog(&app, &window, files_dir.as_deref())
            .set_title("Import Pagemaster Backup")
            .add_filter("Pagemaster Backup (JSON)", &["json"])
            .blocking_pick_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not open the selected file location: {e}"))?;
    let db = state.inner().clone();
    let imported = run_blocking(move || {
        let pub_data = publication::load_from_path(&path)?;
        db.import_publication(&pub_data)
    })
    .await?;
    Ok(Some(imported))
}

#[tauri::command]
async fn export_backup(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
    id: String,
) -> Result<Option<String>, String> {
    let db = state.inner().clone();
    let book = run_blocking(move || {
        let book = db.get_book(&id)?;
        let _ = publication::from_book(&book)?;
        Ok(book)
    })
    .await?;

    let default_name = format!("{}.pagemaster", sanitize_filename(&book.book.title));
    let files_dir = layout.dialog_files_dir.clone();
    let selected = run_blocking(move || {
        Ok(file_dialog(&app, &window, files_dir.as_deref())
            .set_title("Export Pagemaster Backup")
            .set_file_name(&default_name)
            .add_filter("Pagemaster Backup (.pagemaster)", &["pagemaster"])
            .blocking_save_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not use the selected file location: {e}"))?;
    let display = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("book.pagemaster")
        .to_string();
    let db_for_export = state.inner().clone();
    run_blocking(move || backup::save_backup_to_path(&db_for_export, &book, &path)).await?;
    Ok(Some(display))
}

#[tauri::command]
async fn import_backup(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
) -> Result<Option<BookWithPages>, String> {
    let files_dir = layout.dialog_files_dir.clone();
    let selected = run_blocking(move || {
        Ok(file_dialog(&app, &window, files_dir.as_deref())
            .set_title("Import Pagemaster Backup")
            .add_filter(
                "Pagemaster Backups (.pagemaster, .json)",
                &["pagemaster", "json"],
            )
            .blocking_pick_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not open the selected file location: {e}"))?;
    let db = state.inner().clone();
    let imported = run_blocking(move || backup::import_backup_from_path(&db, &path)).await?;
    Ok(Some(imported))
}

#[tauri::command]
async fn pick_and_inspect_content_bundle(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
    store: State<'_, studio::BundleStagingStore>,
    pick_mode: String,
    plain_split_mode: Option<studio::PlainManuscriptSplitMode>,
    pick_separate_media: bool,
) -> Result<Option<studio::BundleInspectionReport>, String> {
    require_review_mode(&layout, "Local content bundle import")?;
    let profile_dir = layout
        .app_data_dir
        .clone()
        .ok_or_else(|| "Isolated review profile folder unavailable.".to_string())?;
    // Keep an owned permit in every blocking worker. If the caller future is
    // cancelled, its Arc drops but the active worker retains admission until exit.
    let permit = std::sync::Arc::new(studio::try_acquire_bundle_inspect(&store)?);
    let files_dir = layout.dialog_files_dir.clone();
    let app_for_pick = app.clone();
    let win_for_pick = window.clone();
    let picker_permit = std::sync::Arc::clone(&permit);
    let selected = run_blocking(move || {
        let _permit = picker_permit;
        let dialog = file_dialog(&app_for_pick, &win_for_pick, files_dir.as_deref());
        let picked = if pick_mode == "folder" {
            dialog
                .set_title("Choose Content Bundle Folder")
                .blocking_pick_folder()
        } else {
            dialog
                .set_title("Choose page-manifest.json or Manuscript (.txt/.md)")
                .add_filter("Manifest or Manuscript", &["json", "txt", "md"])
                .blocking_pick_file()
        };
        Ok(picked)
    })
    .await?;
    let Some(target) = selected else {
        return Ok(None);
    };
    let target_path = target
        .into_path()
        .map_err(|e| format!("Could not open the selected bundle location: {e}"))?;

    let media_override = if pick_separate_media {
        let files_dir2 = layout.dialog_files_dir.clone();
        let media_permit = std::sync::Arc::clone(&permit);
        let media_sel = run_blocking(move || {
            let _permit = media_permit;
            Ok(file_dialog(&app, &window, files_dir2.as_deref())
                .set_title("Choose Numbered Images / Audio Folder (optional)")
                .blocking_pick_folder())
        })
        .await?;
        match media_sel {
            Some(mp) => Some(
                mp.into_path()
                    .map_err(|e| format!("Could not open the selected media folder: {e}"))?,
            ),
            None => None,
        }
    } else {
        None
    };

    let db = state.inner().clone();
    let store_clone = store.inner().clone();
    run_blocking(move || {
        let _permit = permit;
        let (mut report, staged) = studio::inspect_content_bundle(
            &target_path,
            media_override.as_deref(),
            plain_split_mode,
        )?;
        let existing_ids = db.find_books_by_bundle_sha256(&report.bundle_sha256)?;
        if !existing_ids.is_empty() {
            report.duplicate_of_existing_book = true;
            report.existing_duplicate_book_ids = existing_ids;
        }
        if let Some(s) = staged {
            studio::stage_bundle(&store_clone, report.bundle_token.clone(), s, profile_dir)?;
        }
        Ok(Some(report))
    })
    .await
}

#[tauri::command]
async fn commit_content_bundle(
    state: State<'_, Database>,
    layout: State<'_, RuntimeDataLayout>,
    dirty: State<'_, DirtyFlag>,
    store: State<'_, studio::BundleStagingStore>,
    bundle_token: String,
    expected_bundle_sha256: String,
    confirmed: bool,
    allow_duplicate: Option<bool>,
    retry_committed: Option<bool>,
) -> Result<BookWithPages, String> {
    require_review_mode(&layout, "Local content bundle import")?;
    if dirty.0.load(Ordering::SeqCst) {
        return Err("Save or discard unsaved edits before importing a content bundle.".into());
    }
    let profile_dir = layout
        .app_data_dir
        .clone()
        .ok_or_else(|| "Isolated review profile folder unavailable.".to_string())?;
    let db = state.inner().clone();
    let store_clone = store.inner().clone();
    let dirty_flag = dirty.0.clone();
    let allow_dup = allow_duplicate.unwrap_or(false);
    let retry = retry_committed.unwrap_or(false);
    run_blocking(move || {
        studio::commit_staged_bundle(
            &db,
            &store_clone,
            &profile_dir,
            &bundle_token,
            &expected_bundle_sha256,
            confirmed,
            allow_dup,
            retry,
            || {
                if dirty_flag.load(Ordering::SeqCst) {
                    Err("Save or discard unsaved edits before importing a content bundle.".into())
                } else {
                    Ok(())
                }
            },
        )
    })
    .await
}

#[tauri::command]
async fn discard_content_bundle(
    layout: State<'_, RuntimeDataLayout>,
    store: State<'_, studio::BundleStagingStore>,
    bundle_token: String,
) -> Result<(), String> {
    require_review_mode(&layout, "Local content bundle import")?;
    studio::discard_staged_bundle(&store, &bundle_token);
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut context = tauri::generate_context!();
    let identifier = context.config().identifier.clone();
    let layout = match resolve_runtime_layout_from_env(&identifier) {
        Ok(layout) => layout,
        Err(err) => {
            eprintln!("Pagemaster startup aborted (fail-closed review profile): {err}");
            std::process::exit(2);
        }
    };
    if layout.is_review_mode {
        context.config_mut().app.app_directories_override = Some(
            tauri::utils::config::AppDirectoriesOverride::Directories(
                tauri::utils::config::AppDirectoryOverrides {
                    config: layout.config_dir.clone(),
                    data: layout.app_data_dir.clone(),
                    local_data: layout.webview_data_dir.clone(),
                    cache: layout.cache_dir.clone(),
                    log: layout.log_dir.clone(),
                },
            ),
        );
        for win in &mut context.config_mut().app.windows {
            win.title = format!("{} (Isolated Review)", win.title);
        }
    }

    let setup_layout = layout.clone();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(DirtyFlag::default())
        .manage(longform_preview::PreviewStore::default())
        .manage(ArtTray::default())
        .manage(ReviewAssetCatalog::default())
        .manage(studio::BundleStagingStore::default())
        .manage(layout)
        .setup(move |app| {
            let app_data_dir = match &setup_layout.app_data_dir {
                Some(dir) => {
                    let resolved_data = app
                        .path()
                        .app_data_dir()
                        .map_err(|e| format!("Could not verify isolated app data folder: {e}"))?;
                    let resolved_webview = app
                        .path()
                        .app_local_data_dir()
                        .map_err(|e| format!("Could not verify isolated WebView2 folder: {e}"))?;
                    if Some(&resolved_data) != setup_layout.app_data_dir.as_ref()
                        || Some(&resolved_webview) != setup_layout.webview_data_dir.as_ref()
                    {
                        return Err("Isolated review directory mismatch; refusing to start.".into());
                    }
                    dir.clone()
                }
                None => app
                    .path()
                    .app_data_dir()
                    .map_err(|e| format!("Could not resolve app data folder: {e}"))?,
            };
            let path = db_path(&app_data_dir);
            let db = if setup_layout.is_review_mode { Database::open_empty_review(&path)? } else { Database::open(&path)? };
            app.manage(db);
            app.manage(longform_shelf::ShelfStore::new(app_data_dir));
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let dirty = window.state::<DirtyFlag>();
                if dirty.0.load(Ordering::SeqCst) {
                    api.prevent_close();
                    let _ = window.emit("pagemaster://close-requested", ());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            open_longform_preview,
            list_longform_library,
            add_longform_library,
            open_longform_library,
            longform_chapter,
            longform_art,
            close_longform_preview,
            set_dirty_state,
            confirm_close,
            list_review_artwork,
            import_review_artwork,
            thumbnail_review_artwork,
            edit_review_artwork,
            review_artwork_target,
            assign_gallery_artwork,
            review_scene_reference_board,
            save_scene_reference,
            remove_scene_reference,
            list_books,
            get_book,
            create_book,
            delete_book,
            update_book,
            pick_cover_image,
            remove_cover_image,
            read_cover_image,
            save_page,
            pick_page_image,
            remove_page_image,
            read_page_image,
            pick_page_audio,
            save_page_audio_bytes,
            remove_page_audio,
            read_page_audio,
            list_offline_voices,
            generate_page_tts,
            get_studio_config,
            save_studio_config,
            list_scene_prompts,
            save_scene_prompt,
            estimate_illustration_job,
            list_narration_status,
            add_page,
            delete_page,
            reorder_page,
            move_page,
            pick_manuscript_text,
            apply_manuscript_pages,
            pick_art_batch,
            assign_art_from_tray,
            clear_art_tray,
            get_reader_state,
            save_reader_state,
            export_publication,
            export_epub,
            preflight_pdf,
            export_pdf,
            import_publication,
            export_backup,
            import_backup,
            pick_and_inspect_content_bundle,
            commit_content_bundle,
            discard_content_bundle
        ])
        .run(context)
        .expect("error while running Pagemaster");
}

#[cfg(test)]
mod review_profile_tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn default_resolution_leaves_production_mode_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let sim_default = dir.path().join("Roaming").join("com.pagemaster.studio");
        let layout = resolve_runtime_layout(None, None, std::slice::from_ref(&sim_default))
            .expect("default production layout");
        assert!(!layout.is_review_mode);
        assert!(layout.app_data_dir.is_none());
        assert!(layout.webview_data_dir.is_none());
        assert!(layout.cache_dir.is_none());
        assert!(layout.dialog_files_dir.is_none());
        assert!(!sim_default.exists());
    }

    #[test]
    fn fail_closed_rejects_empty_relative_invalid_overlapping_and_reparse_paths() {
        let dir = tempfile::tempdir().unwrap();
        let sim_roaming = dir.path().join("AppData").join("Roaming").join("com.pagemaster.studio");
        let sim_local = dir.path().join("AppData").join("Local").join("com.pagemaster.studio");
        let protected = vec![sim_roaming.clone(), sim_local.clone()];

        let regular_file = dir.path().join("not_a_dir.txt");
        std::fs::write(&regular_file, b"file").unwrap();

        let bad_cases: Vec<OsString> = vec![
            OsString::from(""),
            OsString::from("   "),
            OsString::from("relative\\review"),
            OsString::from(".\\review"),
            OsString::from("\\root-relative\\review"),
            OsString::from("C:drive-relative\\review"),
            OsString::from("C:\\"),
            OsString::from("C:\\Users"),
            OsString::from("$DATA\\pagemaster-review"),
            OsString::from(format!("{}\\..\\escape", dir.path().display())),
            sim_roaming.clone().into_os_string(),
            OsString::from(sim_roaming.to_string_lossy().to_ascii_uppercase()),
            sim_roaming.join("nested-review").into_os_string(),
            dir.path().join("AppData").join("Roaming").into_os_string(),
            dir.path().as_os_str().to_os_string(),
            regular_file.into_os_string(),
        ];

        for bad in &bad_cases {
            let res = resolve_runtime_layout(Some(bad.as_os_str()), None, &protected);
            assert!(res.is_err(), "expected {:?} to be rejected fail-closed", bad);
        }

        // WebView2 override set without PAGEMASTER_DATA_DIR must fail closed.
        let valid_wv = dir.path().join("isolated-wv");
        assert!(
            resolve_runtime_layout(None, Some(valid_wv.as_os_str()), &protected).is_err(),
            "expected lone webview override to fail closed"
        );

        // WebView2 override overlapping app-data or protected local data must fail closed.
        let valid_root = dir.path().join("isolated-root");
        assert!(
            resolve_runtime_layout(
                Some(valid_root.as_os_str()),
                Some(valid_root.join("app-data").as_os_str()),
                &protected
            )
            .is_err()
        );
        assert!(
            resolve_runtime_layout(
                Some(valid_root.as_os_str()),
                Some(sim_local.as_os_str()),
                &protected
            )
            .is_err()
        );

        // Windows NTFS directory junction (reparse point) rejection: direct & ancestor.
        #[cfg(windows)]
        {
            let real_target = dir.path().join("real_target_dir");
            std::fs::create_dir_all(&real_target).unwrap();
            let junction = dir.path().join("junction_dir");
            let status = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&junction)
                .arg(&real_target)
                .status()
                .expect("run mklink /J");
            assert!(status.success(), "mklink /J must succeed in temp dir");

            assert!(
                resolve_runtime_layout(Some(junction.as_os_str()), None, &protected).is_err(),
                "expected direct NTFS junction to be rejected"
            );
            let child_under_junction = junction.join("nested_profile");
            assert!(
                resolve_runtime_layout(Some(child_under_junction.as_os_str()), None, &protected)
                    .is_err(),
                "expected child under NTFS junction ancestor to be rejected"
            );
        }

        // Default directories must still not exist on disk after all rejected attempts.
        assert!(!sim_roaming.exists());
        assert!(!sim_local.exists());
    }

    #[test]
    fn isolated_synthetic_open_persists_db_backup_and_notes_without_touching_default() {
        let dir = tempfile::tempdir().unwrap();
        let sim_default_roaming = dir.path().join("DefaultRoaming").join("com.pagemaster.studio");
        let sim_default_local = dir.path().join("DefaultLocal").join("com.pagemaster.studio");
        let protected = vec![sim_default_roaming.clone(), sim_default_local.clone()];

        let review_root = dir.path().join("SyntheticReview").join("PageMaster-Review");
        let explicit_wv = dir.path().join("SyntheticReview").join("PageMaster-WebView2");

        let layout = resolve_runtime_layout(
            Some(review_root.as_os_str()),
            Some(explicit_wv.as_os_str()),
            &protected,
        )
        .expect("isolated review layout");

        assert!(layout.is_review_mode);
        let app_data = layout.app_data_dir.as_ref().unwrap();
        let wv_dir = layout.webview_data_dir.as_ref().unwrap();
        let files_dir = layout.dialog_files_dir.as_ref().unwrap();
        assert_eq!(app_data, &review_root.join("app-data"));
        assert_eq!(wv_dir, &explicit_wv);
        assert!(app_data.is_dir());
        assert!(wv_dir.is_dir());
        assert!(files_dir.is_dir());

        let iso_db_path = db_path(app_data);
        {
            let db = Database::open(&iso_db_path).expect("open isolated sqlite db");
            let created = db
                .create_book(&NewBookInput {
                    title: "Synthetic Fixture Alpha".into(),
                    author: "QA Harness".into(),
                    age_band: "7-9".into(),
                    page_count: 4,
                    trim: models::TRIM_SQUARE_8X8.into(),
                })
                .unwrap();
            for p in &created.pages {
                db.save_page_text(
                    &created.book.id,
                    &p.id,
                    "",
                    &format!("[SYNTHETIC-NON-STORY] Verbatim unit block {}.", p.position),
                )
                .unwrap();
            }
            db.save_reader_state(
                &created.book.id,
                &created.pages[0].id,
                "PRIVATE_QA_NOTE_TOKEN",
                "[]",
            )
            .unwrap();
            let full = db.get_book(&created.book.id).unwrap();
            let backup_file = files_dir.join("synthetic-alpha.pagemaster");
            backup::save_backup_to_path(&db, &full, &backup_file).unwrap();
            assert!(backup_file.is_file());
        }

        // Reopen isolated DB and confirm durability while default dirs remain non-existent.
        let reopened = Database::open(&iso_db_path).expect("reopen isolated sqlite db");
        let books = reopened.list_books().unwrap();
        let synth = books
            .iter()
            .find(|b| b.title == "Synthetic Fixture Alpha")
            .expect("synthetic book persisted");
        assert_eq!(synth.written_pages, 4);
        let notes = reopened.list_reader_state(&synth.id).unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].note_text, "PRIVATE_QA_NOTE_TOKEN");

        assert!(!sim_default_roaming.exists(), "default roaming dir must never be created");
        assert!(!sim_default_local.exists(), "default local dir must never be created");
    }

    #[test]
    fn canonical_deepest_existing_resolves_existing_ancestor_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let existing_sub = dir.path().join("real_base");
        std::fs::create_dir_all(&existing_sub).unwrap();
        let non_existent_leaf = existing_sub.join("nested").join("review");
        let resolved = canonical_deepest_existing(&non_existent_leaf).expect("canonical path");
        // Compare canonical paths: the temporary directory may have a Windows
        // short-name alias even though the resolved ancestor uses its long name.
        let canonical_base = strip_windows_verbatim(std::fs::canonicalize(&existing_sub).unwrap());
        assert_eq!(resolved, canonical_base.join("nested").join("review"));
        assert!(paths_overlap(&resolved, &canonical_base));
        assert!(paths_overlap(&canonical_base, &resolved));
        let sibling = canonical_base.with_file_name("different_base");
        assert!(!paths_overlap(&resolved, &sibling));
    }

    #[test]
    fn studio_sidecar_commands_blocked_in_normal_mode() {
        let normal = RuntimeDataLayout::default();
        assert!(require_review_mode(&normal, "Studio settings").is_err());
        let review = RuntimeDataLayout {
            is_review_mode: true,
            ..Default::default()
        };
        assert!(require_review_mode(&review, "Studio settings").is_ok());
    }

    #[test]
    fn canonical_path_fail_closed_and_sibling_overlap_rejected() {
        let unresolvable = Path::new("Z:\\__pagemaster_nonexistent_drive_path__\\leaf");
        #[cfg(windows)]
        if !Path::new("Z:\\").exists() {
            assert!(canonical_deepest_existing(unresolvable).is_err());
        }
        #[cfg(windows)]
        {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("iso-root");
            let app_data = root.join("app-data");
            std::fs::create_dir_all(&app_data).unwrap();
            let alias = dir.path().join("wv-alias");
            let st = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&alias)
                .arg(&app_data)
                .status()
                .expect("mklink /J");
            assert!(st.success());
            let protected = vec![dir.path().join("DefaultAppData")];
            assert!(
                resolve_runtime_layout(
                    Some(root.as_os_str()),
                    Some(alias.as_os_str()),
                    &protected
                )
                .is_err(),
                "canonical sibling junction overlap must fail closed"
            );
        }
    }
}
