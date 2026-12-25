//! One ephemeral preview, keyed by generation + source digest. The webview
//! never supplies a filesystem path. File picking is in the native command.
use crate::longform_epub::{self, Edition};
use serde::Serialize;
use std::{
    collections::HashSet,
    io::Read,
    sync::{Arc, Mutex},
};
const CHUNK_BLOCKS: usize = 200;
const CLOSED_OWNER_MAX: usize=4096;
const CHUNK_BYTES: usize = 512 * 1024;
const ART_SOURCE_MAX: u64 = 16 * 1024 * 1024;
const ART_RESPONSE_MAX: usize = 6 * 1024 * 1024;
const ART_EDGE: u32 = 8192;
const ART_PIXELS: u64 = 16_000_000;

#[derive(Debug, Serialize)]
pub struct PreviewHeader {
    pub session: String,
    pub sha256: String,
    pub bytes: usize,
    pub title: Option<String>,
    pub creators: Vec<String>,
    pub language: Option<String>,
    pub identifier: Option<String>,
    pub rights_statement: Option<String>,
    pub chapters: Vec<ChapterSummary>,
}
#[derive(Debug, Serialize)]
pub struct ChapterSummary {
    pub heading: Option<String>,
    pub linear: bool,
    pub blocks: usize,
    pub art: usize,
}
#[derive(Debug, Serialize)]
pub struct ChapterChunk {
    pub index: usize,
    pub start: usize,
    pub next: Option<usize>,
    pub total_blocks: usize,
    pub heading: Option<String>,
    pub text_blocks: Vec<String>,
    pub art: Vec<ArtMarker>,
    pub stripped_external_links: usize,
}
#[derive(Debug, Serialize)]
pub struct ArtMarker {
    pub resource_id: usize,
    pub after_text_blocks: usize,
    pub alt: Option<String>,
    pub internal_name: String,
}
#[derive(Debug)]
pub struct Prepared {
    edition: Edition,
    original: Arc<Vec<u8>>,
}
#[derive(Debug)]
pub struct RasterPreview {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub source_width: u32,
    pub source_height: u32,
    pub source_sha256: String,
    pub edition_sha256: String,
}
struct Active {
    ticket: u64,
    owner: String,
    session: String,
    edition: Edition,
    original: Arc<Vec<u8>>,
}
struct Pending { ticket: u64, owner: String, cancelled: bool }
#[derive(Default)]
struct Slot {
    generation: u64,
    pending: Option<Pending>,
    active: Option<Active>,
    art_inflight: bool,
    closed_owners:HashSet<String>,
    owners_exhausted:bool,
}
#[derive(Clone, Default)]
pub struct PreviewStore(Arc<Mutex<Slot>>);
fn valid_owner(owner:&str)->bool {
    owner.len()==36 && owner.bytes().enumerate().all(|(i,b)| {
        if matches!(i,8|13|18|23){b==b'-'}else{b.is_ascii_hexdigit()}
    })
}
impl PreviewStore {
    pub fn begin(&self, owner: String) -> Result<(OpenPermit, CancelOnDrop), String> {
        if !valid_owner(&owner) {
            return Err("Invalid preview owner".into());
        }
        let mut s = self.0.lock().map_err(|_| "Preview unavailable")?;
        if s.owners_exhausted || s.closed_owners.contains(&owner) {
            return Err("Reader was closed or preview owner limit reached; reopen the application if needed".into());
        }
        if s.pending.is_some() {
            return Err("Another file picker is open".into());
        }
        s.generation = s.generation.checked_add(1).ok_or("Preview generation exhausted")?;
        let ticket = s.generation;
        s.pending = Some(Pending { ticket, owner, cancelled: false });
        s.active = None;
        Ok((OpenPermit { store:self.clone(), ticket }, CancelOnDrop {store:self.clone(), ticket, completed:false}))
    }
    fn finish(
        &self,
        ticket: u64,
        result: Result<Option<Prepared>, String>,
    ) -> Result<Option<PreviewHeader>, String> {
        let mut s = self.0.lock().map_err(|_| "Preview unavailable")?;
        if !s.pending.as_ref().is_some_and(|p| p.ticket == ticket) {
            return Err("Preview request is stale".into());
        }
        let pending = s.pending.take().expect("matching pending ticket");
        if pending.cancelled {
            return Ok(None);
        }
        let Some(Prepared { edition, original }) = result? else {
            return Ok(None);
        };
        let metadata_bytes = edition
            .title
            .as_ref()
            .map_or(0, String::len)
            .saturating_add(edition.language.as_ref().map_or(0, String::len))
            .saturating_add(edition.edition_identifier.as_ref().map_or(0, String::len))
            .saturating_add(edition.rights_statement.as_ref().map_or(0, String::len))
            .saturating_add(
                edition
                    .creators
                    .iter()
                    .map(String::len)
                    .fold(0usize, usize::saturating_add),
            )
            .saturating_add(
                edition
                    .chapters
                    .iter()
                    .map(|c| c.heading.as_ref().map_or(0, String::len))
                    .fold(0usize, usize::saturating_add),
            );
        if metadata_bytes > CHUNK_BYTES {
            return Err("Edition metadata exceeds preview limits".into());
        }
        let session = format!("{ticket}:{}", edition.original_sha256);
        let header = PreviewHeader {
            session: session.clone(),
            sha256: edition.original_sha256.clone(),
            bytes: edition.original_bytes,
            title: edition.title.clone(),
            creators: edition.creators.clone(),
            language: edition.language.clone(),
            identifier: edition.edition_identifier.clone(),
            rights_statement: edition.rights_statement.clone(),
            chapters: edition
                .chapters
                .iter()
                .map(|c| ChapterSummary {
                    heading: c.heading.clone(),
                    linear: c.linear,
                    blocks: c.text_blocks.len(),
                    art: c.art.len(),
                })
                .collect(),
        };
        s.active = Some(Active {
            ticket, owner: pending.owner,
            session,
            edition,
            original,
        });
        Ok(Some(header))
    }
    pub fn close(&self, owner: &str) -> Result<(), String> {
        if !valid_owner(owner){return Err("Invalid preview owner".into());}
        let mut s = self.0.lock().map_err(|_| "Preview unavailable")?;
        if s.closed_owners.len()<CLOSED_OWNER_MAX {s.closed_owners.insert(owner.to_owned());}
        else if !s.closed_owners.contains(owner){s.owners_exhausted=true;}
        if let Some(p) = s.pending.as_mut().filter(|p| p.owner == owner) { p.cancelled = true; }
        if s.active.as_ref().is_some_and(|a| a.owner == owner) { s.active = None; }
        Ok(())
    }
    fn cancel_ticket(&self, ticket: u64) {
        if let Ok(mut s) = self.0.lock() {
            if let Some(p) = s.pending.as_mut().filter(|p| p.ticket == ticket) { p.cancelled = true; }
            if s.active.as_ref().is_some_and(|a| a.ticket == ticket) { s.active = None; }
        }
    }
    fn release_worker(&self, ticket: u64) {
        if let Ok(mut s) = self.0.lock() {
            if s.pending.as_ref().is_some_and(|p| p.ticket == ticket) { s.pending = None; }
        }
    }
    /// Explicit Add can snapshot only the current matching mount and session.
    /// Accepted copy can finish after navigation; nothing writes by default.
    pub fn admission_bytes(&self,owner:&str,session:&str)->Result<Arc<Vec<u8>>,String>{
        let s=self.0.lock().map_err(|_|"Preview unavailable")?;
        let a=s.active.as_ref().filter(|a|a.owner==owner&&a.session==session).ok_or("Preview is closed or replaced")?;
        Ok(a.original.clone())
    }
    pub fn chapter(
        &self,
        session: &str,
        index: usize,
        start: usize,
    ) -> Result<ChapterChunk, String> {
        let s = self.0.lock().map_err(|_| "Preview unavailable")?;
        let item = s
            .active
            .as_ref()
            .filter(|a| a.session == session)
            .ok_or("Preview is closed or replaced")?;
        let c = item
            .edition
            .chapters
            .get(index)
            .ok_or("Chapter index is outside the spine")?;
        let total = c.text_blocks.len();
        if (total == 0 && start != 0) || (total > 0 && start >= total) {
            return Err("Invalid chapter offset".into());
        }
        let mut bytes = 0usize;
        let mut end = start;
        while end < total && end - start < CHUNK_BLOCKS {
            let n = c.text_blocks[end].len();
            if n > CHUNK_BYTES {
                return Err("An exceptionally large paragraph exceeds preview limits".into());
            }
            if bytes.saturating_add(n) > CHUNK_BYTES {
                break;
            }
            bytes += n;
            end += 1;
        }
        let mut art = Vec::new();
        for (resource_id, marker) in c.art.iter().enumerate() {
            let n = marker.after_text_blocks;
            if (start == 0 && n == 0) || (n > start && n <= end) {
                if art.len() >= 512 {
                    return Err("Too many illustrations in one preview section".into());
                }
                bytes = bytes
                    .saturating_add(marker.path.len())
                    .saturating_add(marker.alt.as_ref().map_or(0, String::len));
                if bytes > CHUNK_BYTES {
                    return Err("Illustration metadata exceeds preview section limits".into());
                }
                art.push(ArtMarker {
                    resource_id,
                    after_text_blocks: n,
                    alt: marker.alt.clone(),
                    internal_name: marker.path.clone(),
                });
            }
        }
        Ok(ChapterChunk {
            index,
            start,
            next: (end < total).then_some(end),
            total_blocks: total,
            heading: c.heading.clone(),
            text_blocks: c.text_blocks[start..end].to_vec(),
            art,
            stripped_external_links: c.stripped_external_links,
        })
    }
    pub fn art(
        &self,
        session: &str,
        chapter: usize,
        resource_id: usize,
    ) -> Result<RasterPreview, String> {
        let (original, edition_sha256, path, media) = {
            let mut s = self.0.lock().map_err(|_| "Preview unavailable")?;
            if s.art_inflight {
                return Err("Another illustration is loading".into());
            }
            let a = s
                .active
                .as_ref()
                .filter(|a| a.session == session)
                .ok_or("Preview is closed or replaced")?;
            let marker = a
                .edition
                .chapters
                .get(chapter)
                .and_then(|c| c.art.get(resource_id))
                .ok_or("Artwork reference outside chapter")?;
            let media = a
                .edition
                .artwork
                .iter()
                .find(|r| r.path == marker.path)
                .ok_or("Artwork not in admitted manifest")?
                .media_type
                .clone();
            let tuple = (
                a.original.clone(),
                a.edition.original_sha256.clone(),
                marker.path.clone(),
                media,
            );
            s.art_inflight = true;
            tuple
        };
        let _flight = ArtFlight(self.clone());
        let result = decode_member(&original, &path, &media, edition_sha256)?;
        let s = self.0.lock().map_err(|_| "Preview unavailable")?;
        if !s.active.as_ref().is_some_and(|a| a.session == session) {
            return Err("Preview is closed or replaced".into());
        }
        Ok(result)
    }
}

// Worker owns the pending permit even when the async IPC future is dropped.
// Unwind, unstarted task drop, and ordinary error all release only its ticket.
pub struct OpenPermit { store: PreviewStore, ticket: u64 }
impl OpenPermit {
    pub fn finish(self, result: Result<Option<Prepared>, String>) -> Result<Option<PreviewHeader>, String> {
        self.store.finish(self.ticket, result)
    }
}
impl Drop for OpenPermit { fn drop(&mut self) { self.store.release_worker(self.ticket); } }
// Caller cancellation invalidates its worker/result but does not release the
// in-flight native picker. That remains serialized until the worker exits.
pub struct CancelOnDrop { store: PreviewStore, ticket: u64, completed: bool }
impl CancelOnDrop { pub fn complete(mut self) { self.completed=true; } }
impl Drop for CancelOnDrop { fn drop(&mut self) { if !self.completed { self.store.cancel_ticket(self.ticket); } } }

struct ArtFlight(PreviewStore);
impl Drop for ArtFlight {
    fn drop(&mut self) {
        if let Ok(mut s) = self.0 .0.lock() {
            s.art_inflight = false;
        }
    }
}

fn raster_dimensions(w: u32, h: u32) -> Result<(), String> {
    if w == 0 || h == 0 || w > ART_EDGE || h > ART_EDGE || u64::from(w) * u64::from(h) > ART_PIXELS
    {
        return Err("Original artwork exceeds pixel limits".into());
    }
    Ok(())
}
fn image_reader(
    bytes: &[u8],
    format: image::ImageFormat,
) -> image::ImageReader<std::io::Cursor<&[u8]>> {
    let mut r = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(ART_EDGE);
    limits.max_image_height = Some(ART_EDGE);
    limits.max_alloc = Some(128 * 1024 * 1024);
    r.limits(limits);
    r
}
fn decode_member(
    original: &[u8],
    path: &str,
    media: &str,
    edition_sha256: String,
) -> Result<RasterPreview, String> {
    let format = match media {
        "image/png" => image::ImageFormat::Png,
        "image/jpeg" => image::ImageFormat::Jpeg,
        "image/webp" => image::ImageFormat::WebP,
        _ => return Err("Original artwork format is not supported for safe raster preview".into()),
    };
    // The immutable original bytes have already passed the full inspector.
    // Resource path comes solely from the admitted manifest, never the webview.
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(original))
        .map_err(|_| "Original archive unavailable")?;
    let f = zip
        .by_name(path)
        .map_err(|_| "Original artwork unavailable")?;
    let expected = f.size();
    if expected == 0 || expected > ART_SOURCE_MAX || f.is_symlink() || f.encrypted() {
        return Err("Original artwork exceeds safe resource limits".into());
    }
    let mut bytes = Vec::new();
    f.take(ART_SOURCE_MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Original artwork could not be read")?;
    if bytes.len() as u64 != expected {
        return Err("Original artwork size mismatch".into());
    }
    if image::guess_format(&bytes).ok() != Some(format) {
        return Err("Original artwork media type mismatch".into());
    }
    let (w, h) = image_reader(&bytes, format)
        .into_dimensions()
        .map_err(|_| "Original artwork dimensions are invalid")?;
    raster_dimensions(w, h)?;
    let decoded = image_reader(&bytes, format)
        .decode()
        .map_err(|_| "Original artwork cannot be decoded")?;
    if decoded.width() != w || decoded.height() != h {
        return Err("Original artwork dimensions changed".into());
    }
    let display = if w > 1200 || h > 1200 {
        decoded.thumbnail(1200, 1200)
    } else {
        decoded
    };
    let (width, height) = (display.width(), display.height());
    let mut png = std::io::Cursor::new(Vec::new());
    display
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|_| "Raster preview encoding failed")?;
    let png = png.into_inner();
    if png.len() > ART_RESPONSE_MAX {
        return Err("Raster preview exceeds response limit".into());
    }
    Ok(RasterPreview {
        png,
        width,
        height,
        source_width: w,
        source_height: h,
        source_sha256: longform_epub::digest_hex(&bytes),
        edition_sha256,
    })
}

/// Original bytes supplied by the native same-handle selected-file reader.
pub fn inspect_selected_bytes(bytes: Vec<u8>) -> Result<Prepared, String> {
    let edition = longform_epub::inspect_epub(&bytes)?;
    Ok(Prepared { edition, original: Arc::new(bytes) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::longform_epub::{ArtReference, Chapter};
    fn specimen() -> Prepared {
        Prepared {
            original: Arc::new(Vec::new()),
            edition: Edition {
                original_sha256: "fixture".into(),
                original_bytes: 10,
                title: Some("Synthetic".into()),
                creators: vec![],
                language: None,
                rights_statement: None,
                edition_identifier: None,
                age_suggestion: None,
                artwork: vec![],
                chapters: vec![
                    Chapter {
                        manifest_id: "a".into(),
                        path: "a.xhtml".into(),
                        heading: None,
                        linear: true,
                        text_blocks: (0..450).map(|i| format!("Paragraph {i}")).collect(),
                        stripped_external_links: 1,
                        art: vec![ArtReference {
                            path: "art.png".into(),
                            alt: None,
                            after_text_blocks: 200,
                        }],
                    },
                    Chapter {
                        manifest_id: "b".into(),
                        path: "b.xhtml".into(),
                        heading: None,
                        linear: false,
                        text_blocks: vec![],
                        stripped_external_links: 0,
                        art: vec![ArtReference {
                            path: "cover.png".into(),
                            alt: None,
                            after_text_blocks: 0,
                        }],
                    },
                ],
            },
        }
    }
    const A:&str="aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    const B:&str="bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";
    const C:&str="cccccccc-cccc-cccc-cccc-cccccccccccc";
    const D:&str="dddddddd-dddd-dddd-dddd-dddddddddddd";
    fn open(store:&PreviewStore, prepared:Prepared)->PreviewHeader {
        let (work, caller)=store.begin(A.into()).unwrap();
        let h=work.finish(Ok(Some(prepared))).unwrap().unwrap();
        caller.complete();
        h
    }
    #[test]
    fn cancelled_worker_and_stale_close() {
        let store=PreviewStore::default();
        let (work,caller)=store.begin(A.into()).unwrap();
        drop(caller);
        assert!(store.begin(B.into()).is_err());
        assert!(work.finish(Ok(Some(specimen()))).unwrap().is_none());
        let (work,caller)=store.begin(B.into()).unwrap();
        store.close(A).unwrap(); // stale component must not invalidate new picker
        let h=work.finish(Ok(Some(specimen()))).unwrap().unwrap();
        caller.complete();
        store.close(A).unwrap();
        assert!(store.chapter(&h.session,0,0).is_ok());
        store.close(B).unwrap();
        assert!(store.chapter(&h.session,0,0).is_err());
        assert!(store.begin(A.into()).is_err());
        assert!(store.begin(B.into()).is_err());
        let (work,caller)=store.begin(C.into()).unwrap();
        assert!(work.finish(Err("bad".into())).is_err());
        caller.complete();
        let (work,caller)=store.begin(D.into()).unwrap();
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _owned=work; panic!("worker panic");
        })).is_err());
        drop(caller);
        let (work,caller)=store.begin(C.into()).unwrap();
        assert!(work.finish(Ok(None)).unwrap().is_none());
        caller.complete();
        let (work,caller)=store.begin(C.into()).unwrap();
        let header=work.finish(Ok(Some(specimen()))).unwrap().unwrap();
        drop(caller); // completed worker, canceled async delivery
        assert!(store.chapter(&header.session,0,0).is_err());
        let (work,caller)=store.begin(D.into()).unwrap();
        drop(work); drop(caller); // unstarted worker
        assert!(store.begin(D.into()).is_ok());
    }
    #[test]
    fn actual_order_bounded_chunks_and_art_markers() {
        let store = PreviewStore::default();
        let h = open(&store, specimen());
        assert_eq!(h.chapters.len(), 2);
        assert_eq!(h.chapters[0].blocks, 450);
        let p = store.chapter(&h.session, 0, 0).unwrap();
        assert_eq!(p.text_blocks.len(), 200);
        assert_eq!(p.next, Some(200));
        assert_eq!(p.art.len(), 1);
        let p = store.chapter(&h.session, 0, 200).unwrap();
        assert_eq!(p.text_blocks[0], "Paragraph 200");
        assert!(p.art.is_empty());
        let p = store.chapter(&h.session, 0, 400).unwrap();
        assert_eq!(p.text_blocks.len(), 50);
        assert_eq!(p.next, None);
        let cover = store.chapter(&h.session, 1, 0).unwrap();
        assert!(cover.text_blocks.is_empty());
        assert_eq!(cover.art.len(), 1);
        assert!(store.chapter(&h.session, 1, 1).is_err());
        assert!(store.chapter(&h.session, 9, 0).is_err());
    }
    #[test]
    fn preview_response_limits() {
        let store=PreviewStore::default();
        let (work,caller)=store.begin(A.into()).unwrap();
        let mut huge=specimen();
        huge.edition.rights_statement=Some("x".repeat(CHUNK_BYTES+1));
        assert!(work.finish(Ok(Some(huge))).is_err());
        caller.complete();
        let mut huge=specimen();
        huge.edition.chapters[0].text_blocks[0]="x".repeat(CHUNK_BYTES+1);
        let h=open(&store,huge);
        assert!(store.chapter(&h.session,0,0).is_err());
    }
    #[test]
    fn actual_raster_preview_and_denials() {
        use std::io::Write;
        let mut original = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(2, 3)
            .write_to(&mut original, image::ImageFormat::Png)
            .unwrap();
        let bytes = original.into_inner();
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file("art.png", o).unwrap();
        zip.write_all(&bytes).unwrap();
        let zip = zip.finish().unwrap().into_inner();
        let mut p = specimen();
        p.original = Arc::new(zip.clone());
        p.edition.original_sha256 = longform_epub::digest_hex(&zip);
        p.edition.artwork.push(crate::longform_epub::Artwork {
            path: "art.png".into(),
            media_type: "image/png".into(),
        });
        let store = PreviewStore::default();
        let h = open(&store,p);
        let a = store.art(&h.session, 0, 0).unwrap();
        assert_eq!(a.source_sha256, longform_epub::digest_hex(&bytes));
        assert_eq!(a.edition_sha256, h.sha256);
        assert_eq!((a.source_width, a.source_height), (2, 3));
        assert_eq!((a.width, a.height), (2, 3));
        assert_eq!(
            image::guess_format(&a.png).unwrap(),
            image::ImageFormat::Png
        );
        assert!(store.art(&h.session, 0, 99).is_err());
        assert!(store.art("stale", 0, 0).is_err());
        assert!(decode_member(&zip, "art.png", "image/svg+xml", h.sha256.clone()).is_err());
        assert!(decode_member(&zip, "art.png", "image/jpeg", h.sha256.clone()).is_err());
        assert!(raster_dimensions(8193, 1).is_err());
        assert!(raster_dimensions(8192, 8192).is_err());
        store.close(A).unwrap();
        assert!(store.art(&h.session, 0, 0).is_err());
    }
}
#[cfg(test)]
#[test]
fn closed_before_begin_cannot_revive_and_owner_memory_is_bounded(){
    let s=PreviewStore::default();
    let owner="aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    s.close(owner).unwrap(); assert!(s.begin(owner.into()).is_err());
    for n in 0..CLOSED_OWNER_MAX {s.close(&format!("00000000-0000-0000-0000-{n:012x}")).unwrap();}
    assert_eq!(s.0.lock().unwrap().closed_owners.len(),CLOSED_OWNER_MAX);
    assert!(s.begin("bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".into()).is_err());
}
