//! Complete Book-Builder Asset, Provenance, Optional Illustration-Provider & Bundle Pipeline.
//!
//! Rules enforced:
//! - Core story authorship is 100% human: never generates, rewrites, or modifies `pages.text`.
//! - Optional illustration generation is per-project opt-in (default OFF / `"disabled"`),
//!   requires explicit per-job user confirmation, supports job cancellation, stages a preview
//!   with replace guards (never silently overwrites), validates output image bytes (`<= 10 MiB`),
//!   and writes durable SHA-256 + rights provenance.
//! - Zero network crates, zero hardcoded API keys, zero secret reads, zero metered calls in tests.
//! - Guided bundle / `page-manifest.json` importer preserves verbatim manuscript bytes, preserves
//!   source files untouched, validates unique ordered asset SHA-256 hashes, reports exact missing
//!   cover/page/audio inventory, and distinguishes private test samples from publication rights.

use crate::db::{
    MAX_AUDIO_BYTES, MAX_IMAGE_BYTES, MAX_PAGE_TEXT_BYTES,
    validate_audio_bytes, validate_image_bytes,
};
use crate::is_reparse_metadata;
use crate::models::{
    AGE_BANDS, AUTHOR_MAX_CHARS, PAGE_COUNT_MAX, PAGE_COUNT_MIN, TITLE_MAX_CHARS,
    TRIM_PORTRAIT_85X11, TRIM_SQUARE_8X8, TRIM_TRADE_6X9, validate_plain_optional_field,
    validate_trim,
};
use crate::publication::{blank, contains_markup};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

pub const SCENE_PROMPT_MAX_CHARS: usize = 1000;
pub const CHARACTER_SHEET_MAX_CHARS: usize = 1000;
pub const CONTENT_NOTICE_MAX_CHARS: usize = 400;
pub const MODEL_ID_MAX_CHARS: usize = 120;
pub const MAX_STAGED_JOBS: usize = 32;
pub const MAX_BUNDLE_DIR_ENTRIES: usize = 512;
pub const MAX_BUNDLE_INPUT_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_BUNDLE_REPORT_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_BUNDLE_STAGE_AGE_SECS: u64 = 15 * 60;

pub const PROVIDER_DISABLED: &str = "disabled";
pub const PROVIDER_LOCAL_PREVIEW: &str = "local-deterministic-preview";
pub const PROVIDER_USER_BYOK_FENCED: &str = "user-byok-fenced";
pub const PROVIDERS: [&str; 3] = [
    PROVIDER_DISABLED,
    PROVIDER_LOCAL_PREVIEW,
    PROVIDER_USER_BYOK_FENCED,
];

pub const RIGHTS_OPTIONS: [&str; 6] = [
    "unverified-private",
    "author-original",
    "licensed-asset",
    "ai-assisted-owner-consent",
    "legacy-private-sample-unverified",
    "synthetic-preview-not-for-publication",
];

// --- Pure-Rust FIPS 180-4 SHA-256 (zero external crate dependencies) ---

const K256: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut padded = Vec::with_capacity(((data.len() + 9 + 63) / 64) * 64);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0x00);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K256[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

// --- Durable Studio Metadata & Provenance Types ---

fn default_provider() -> String {
    PROVIDER_DISABLED.to_string()
}

fn default_rights() -> String {
    "unverified-private".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IllustrationSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_provider")]
    pub provider: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub character_sheet: String,
    #[serde(default = "default_rights")]
    pub default_rights: String,
    #[serde(default)]
    pub content_notice: String,
    #[serde(default)]
    pub updated_at: String,
}

impl Default for IllustrationSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: PROVIDER_DISABLED.to_string(),
            model: String::new(),
            character_sheet: String::new(),
            default_rights: default_rights(),
            content_notice: String::new(),
            updated_at: "0".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveIllustrationSettingsInput {
    pub id: String,
    pub enabled: bool,
    pub provider: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub character_sheet: String,
    #[serde(default = "default_rights")]
    pub default_rights: String,
    #[serde(default)]
    pub content_notice: String,
}

pub fn validate_illustration_settings(input: &SaveIllustrationSettingsInput) -> Result<(), String> {
    if !PROVIDERS.contains(&input.provider.as_str()) {
        return Err(format!("Illustration provider must be one of {}.", PROVIDERS.join(", ")));
    }
    if input.enabled && input.provider == PROVIDER_DISABLED {
        return Err("Select an illustration provider before enabling generation.".into());
    }
    validate_plain_optional_field(&input.model, MODEL_ID_MAX_CHARS, "Model name")?;
    validate_plain_optional_field(
        &input.character_sheet,
        CHARACTER_SHEET_MAX_CHARS,
        "Character & style notes",
    )?;
    validate_plain_optional_field(
        &input.content_notice,
        CONTENT_NOTICE_MAX_CHARS,
        "Content & rights notice",
    )?;
    if !RIGHTS_OPTIONS.contains(&input.default_rights.as_str()) {
        return Err(format!(
            "Default rights classification must be one of {}.",
            RIGHTS_OPTIONS.join(", ")
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScenePromptNote {
    pub target_key: String, // "cover" or page_uuid
    pub prompt_text: String,
    pub updated_at: String,
}

pub fn validate_scene_prompt(prompt_text: &str) -> Result<(), String> {
    validate_plain_optional_field(prompt_text, SCENE_PROMPT_MAX_CHARS, "Scene / artwork prompt")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssetProvenance {
    pub target_key: String,
    pub asset_kind: String, // "image" | "audio"
    pub filename: String,
    pub sha256: String,
    pub byte_len: u64,
    pub origin_kind: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub prompt_text: String,
    #[serde(default = "default_rights")]
    pub rights_status: String,
    #[serde(default)]
    pub rights_confirmed: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioBookSnapshot {
    pub settings: IllustrationSettings,
    pub scene_notes: Vec<ScenePromptNote>,
    pub provenance: Vec<AssetProvenance>,
    pub cover_illustrated: bool,
    pub illustrated_pages: usize,
    pub narrated_pages: usize,
    pub total_pages: usize,
}

// --- Optional Illustration Provider Adapter ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IllustrationEstimate {
    pub provider: String,
    pub model: String,
    pub target_count: usize,
    pub requires_network: bool,
    pub estimated_cost_usd_cents: u32,
    #[serde(default)]
    pub price_verified: bool,
    pub summary: String,
    pub consent_label: String,
}

pub struct ProviderGenerateRequest<'a> {
    pub trim: &'a str,
    pub target_key: &'a str,
    pub model: &'a str,
    pub character_sheet: &'a str,
    pub scene_prompt: &'a str,
}

pub trait IllustrationProvider: Send + Sync {
    fn estimate(&self, model: &str, target_count: usize) -> IllustrationEstimate;
    fn generate(
        &self,
        req: &ProviderGenerateRequest<'_>,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, String>;
}

pub struct LocalDeterministicPreviewAdapter;

impl IllustrationProvider for LocalDeterministicPreviewAdapter {
    fn estimate(&self, model: &str, target_count: usize) -> IllustrationEstimate {
        let resolved_model = if model.trim().is_empty() {
            "deterministic-preview-v1"
        } else {
            model.trim()
        };
        IllustrationEstimate {
            provider: PROVIDER_LOCAL_PREVIEW.to_string(),
            model: resolved_model.to_string(),
            target_count,
            requires_network: false,
            estimated_cost_usd_cents: 0,
            price_verified: true,
            summary: format!(
                "{target_count} preview image(s) · $0.00 (local deterministic composition preview, zero network)"
            ),
            consent_label: format!(
                "Confirm running local deterministic preview for {target_count} target(s) ($0.00, offline; marked non-publication preview)"
            ),
        }
    }

    fn generate(
        &self,
        req: &ProviderGenerateRequest<'_>,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, String> {
        if cancel.load(Ordering::SeqCst) {
            return Err("Illustration job was cancelled.".into());
        }
        let (w, h): (u32, u32) = match req.trim {
            TRIM_PORTRAIT_85X11 => (680, 880),
            TRIM_TRADE_6X9 => (600, 900),
            _ => (800, 800),
        };
        let seed_hex = sha256_hex(
            format!(
                "{}|{}|{}|{}",
                req.model.trim(),
                req.character_sheet.trim(),
                req.target_key,
                req.scene_prompt.trim()
            )
            .as_bytes(),
        );
        let b0 = u8::from_str_radix(&seed_hex[0..2], 16).unwrap_or(60);
        let b1 = u8::from_str_radix(&seed_hex[2..4], 16).unwrap_or(110);
        let b2 = u8::from_str_radix(&seed_hex[4..6], 16).unwrap_or(150);
        let c0 = u8::from_str_radix(&seed_hex[6..8], 16).unwrap_or(210);
        let c1 = u8::from_str_radix(&seed_hex[8..10], 16).unwrap_or(170);
        let c2 = u8::from_str_radix(&seed_hex[10..12], 16).unwrap_or(95);

        let bg = Rgba([
            40 + (b0 / 3),
            48 + (b1 / 3),
            64 + (b2 / 3),
            255,
        ]);
        let accent = Rgba([
            150 + (c0 / 3),
            130 + (c1 / 3),
            90 + (c2 / 3),
            255,
        ]);
        let cream = Rgba([250, 245, 236, 255]);

        let mut img = RgbaImage::new(w, h);
        let border = 28_u32;
        let cx = (w / 2) as i32;
        let cy = (h * 42 / 100) as i32;
        let radius_sq = ((w.min(h) / 5) as i32).pow(2);
        let horizon_y = h * 64 / 100;

        for y in 0..h {
            if y % 32 == 0 && cancel.load(Ordering::SeqCst) {
                return Err("Illustration job was cancelled.".into());
            }
            for x in 0..w {
                let is_frame = x < border
                    || x >= w - border
                    || y < border
                    || y >= h - border;
                let is_inner_rule = (x == border + 10 || x == w - border - 11 || y == border + 10 || y == h - border - 11)
                    && x >= border + 10
                    && x <= w - border - 11
                    && y >= border + 10
                    && y <= h - border - 11;
                let dx = x as i32 - cx;
                let dy = y as i32 - cy;
                let in_disc = dx * dx + dy * dy <= radius_sq;

                let px = if is_frame || is_inner_rule {
                    cream
                } else if in_disc {
                    accent
                } else if y >= horizon_y {
                    Rgba([bg[0].saturating_sub(18), bg[1].saturating_add(14), bg[2].saturating_sub(12), 255])
                } else {
                    bg
                };
                img.put_pixel(x, y, px);
            }
        }

        let mut cursor = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(img)
            .write_to(&mut cursor, ImageFormat::Png)
            .map_err(|e| format!("Could not encode preview PNG: {e}"))?;
        let bytes = cursor.into_inner();
        let _ = validate_image_bytes(&bytes)?;
        Ok(bytes)
    }
}

pub struct FencedByokProviderAdapter;

impl IllustrationProvider for FencedByokProviderAdapter {
    fn estimate(&self, model: &str, target_count: usize) -> IllustrationEstimate {
        let resolved_model = if model.trim().is_empty() {
            "owner-configured-image-model"
        } else {
            model.trim()
        };
        let cents = (target_count as u32).saturating_mul(4);
        IllustrationEstimate {
            provider: PROVIDER_USER_BYOK_FENCED.to_string(),
            model: resolved_model.to_string(),
            target_count,
            requires_network: true,
            estimated_cost_usd_cents: cents,
            price_verified: false,
            summary: format!(
                "{target_count} image(s) · unverified rough estimate (~${:.2}, not live provider pricing) · external network transport is fenced offline",
                cents as f32 / 100.0
            ),
            consent_label: format!(
                "I authorize sending only this scene/character prompt (never child photos or story text) for {target_count} image(s)"
            ),
        }
    }

    fn generate(
        &self,
        _req: &ProviderGenerateRequest<'_>,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, String> {
        if cancel.load(Ordering::SeqCst) {
            return Err("Illustration job was cancelled.".into());
        }
        Err(
            "External cloud image provider transport is fenced in this offline desktop build until an owner-approved provider endpoint and Windows Credential Manager key slot are enabled. No network request or charge was made. Switch to Local Deterministic Preview or import local PNG/JPG/WebP artwork."
                .into(),
        )
    }
}

pub fn provider_for(id: &str) -> Result<Box<dyn IllustrationProvider>, String> {
    match id {
        PROVIDER_LOCAL_PREVIEW => Ok(Box::new(LocalDeterministicPreviewAdapter)),
        PROVIDER_USER_BYOK_FENCED => Ok(Box::new(FencedByokProviderAdapter)),
        PROVIDER_DISABLED => Err("Illustration generation is turned off for this book.".into()),
        other => Err(format!("Unsupported illustration provider: {other}")),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct GeneratedIllustrationPreview {
    pub job_id: String,
    pub book_id: String,
    pub target_key: String,
    pub preview_data_uri: String,
    pub sha256: String,
    pub byte_len: u64,
    pub width_px: u32,
    pub height_px: u32,
    pub provider: String,
    pub model: String,
    pub prompt_snapshot: String,
    pub suggested_rights: String,
    pub estimate_summary: String,
}

pub struct StagedIllustrationEntry {
    pub book_id: String,
    pub target_key: String,
    pub bytes: Vec<u8>,
    pub ext: &'static str,
    pub sha256: String,
    pub provider: String,
    pub model: String,
    pub prompt_snapshot: String,
}

#[derive(Clone, Default)]
pub struct IllustrationJobStore {
    pub cancel_flags: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    pub staged: Arc<Mutex<HashMap<String, StagedIllustrationEntry>>>,
}

// --- Guided Manifest & Numbered Media Bundle Importer ---

#[derive(Debug, Deserialize)]
struct ExternalManifestFile {
    title: String,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    audience: Option<String>,
    #[serde(default)]
    age_band: Option<String>,
    #[serde(default)]
    trim: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    credits: Option<String>,
    #[serde(default)]
    dedication: Option<String>,
    #[serde(default)]
    cover_alt: Option<String>,
    #[serde(default)]
    page_count: Option<usize>,
    pages: Vec<ExternalManifestPage>,
}

#[derive(Debug, Deserialize)]
struct ExternalManifestPage {
    page: usize,
    text: String,
    #[serde(default)]
    art_note: Option<String>,
    #[serde(default)]
    caption: Option<String>,
    #[serde(default)]
    image_alt: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundlePageSummary {
    pub position: i64,
    pub text_bytes: usize,
    pub text_preview: String,
    pub has_art_note: bool,
    pub image_filename: Option<String>,
    pub image_sha256: Option<String>,
    pub image_thumbnail_data_uri: Option<String>,
    pub image_dimensions: Option<(u32, u32)>,
    pub audio_filename: Option<String>,
    pub audio_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleInspectionReport {
    pub bundle_token: String,
    pub bundle_sha256: String,
    pub source_label: String,
    pub title: String,
    pub author: String,
    pub raw_audience: String,
    pub resolved_age_band: String,
    pub trim: String,
    pub content_notice: String,
    #[serde(default)]
    pub credits: String,
    #[serde(default)]
    pub dedication: String,
    #[serde(default)]
    pub cover_alt: String,
    pub rights_status: String,
    pub rights_warning: String,
    pub is_publication_cleared: bool,
    pub duplicate_of_existing_book: bool,
    pub existing_duplicate_book_ids: Vec<String>,
    pub page_count: usize,
    pub cover_present: bool,
    pub cover_filename: Option<String>,
    pub cover_sha256: Option<String>,
    pub cover_thumbnail_data_uri: Option<String>,
    pub cover_dimensions: Option<(u32, u32)>,
    pub matched_image_pages: Vec<i64>,
    pub missing_image_pages: Vec<i64>,
    pub matched_audio_pages: Vec<i64>,
    pub missing_audio_pages: Vec<i64>,
    pub duplicate_image_errors: Vec<String>,
    pub validation_errors: Vec<String>,
    /// Visible preview disclosure for the caller before any commit.
    pub manuscript_split_notice: Option<String>,
    pub is_complete_illustrated_book: bool,
    pub can_commit: bool,
    pub pages: Vec<BundlePageSummary>,
}

/// Compact metadata-only staged preview (never retains raw image/audio buffers in RAM).
pub struct StagedBundle {
    pub bundle_sha256: String,
    pub target_path: PathBuf,
    pub media_override_dir: Option<PathBuf>,
    pub plain_split_mode: Option<PlainManuscriptSplitMode>,
    pub review_profile_dir: Option<PathBuf>,
    pub staged_at: std::time::Instant,
}

#[derive(Default)]
struct BundleStagingState {
    in_flight: bool,
    staged: Option<(String, StagedBundle)>,
}

#[derive(Clone, Default)]
pub struct BundleStagingStore(Arc<Mutex<BundleStagingState>>);

/// RAII single-flight permit; releases `in_flight` on every exit, error, cancel, or panic.
pub struct BundleOpPermit {
    store: BundleStagingStore,
}

impl Drop for BundleOpPermit {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.store.0.lock() {
            guard.in_flight = false;
        }
    }
}

pub fn try_acquire_bundle_inspect(store: &BundleStagingStore) -> Result<BundleOpPermit, String> {
    let mut guard = store
        .0
        .lock()
        .map_err(|_| "Could not access staged bundle store.".to_string())?;
    if let Some((_, ref s)) = guard.staged {
        if s.staged_at.elapsed().as_secs() > MAX_BUNDLE_STAGE_AGE_SECS {
            guard.staged = None;
        }
    }
    if guard.in_flight {
        return Err("Another bundle scan or import is already in progress.".into());
    }
    if guard.staged.is_some() {
        return Err(
            "Finish or cancel the active bundle preview before inspecting another bundle.".into(),
        );
    }
    guard.in_flight = true;
    Ok(BundleOpPermit { store: store.clone() })
}

fn try_acquire_bundle_commit(store: &BundleStagingStore) -> Result<(BundleOpPermit, Option<(String, StagedBundle)>), String> {
    let mut guard = store
        .0
        .lock()
        .map_err(|_| "Could not access staged bundle store.".to_string())?;
    if guard.in_flight {
        return Err("Another bundle scan or import is already in progress.".into());
    }
    guard.in_flight = true;
    let taken = guard.staged.take();
    Ok((BundleOpPermit { store: store.clone() }, taken))
}

struct BundleCommitPayload {
    title: String,
    author: String,
    resolved_age_band: String,
    trim: String,
    content_notice: String,
    credits: String,
    dedication: String,
    cover_alt: String,
    default_rights: String,
    cover: Option<(&'static str, Vec<u8>)>,
    pages: Vec<BundleCommitPage>,
}

struct BundleCommitPage {
    text: String,
    scene_note: String,
    caption: String,
    image_alt: String,
    image: Option<(&'static str, Vec<u8>)>,
    audio: Option<(&'static str, Vec<u8>)>,
}

/// Unambiguous length-prefixed snapshot hasher (eliminates delimiter ambiguity).
struct SnapshotHasher {
    buf: Vec<u8>,
}

impl SnapshotHasher {
    fn new(version_tag: &str) -> Self {
        let mut h = Self { buf: Vec::with_capacity(4096) };
        h.field("version", version_tag.as_bytes());
        h
    }
    fn field(&mut self, tag: &str, val: &[u8]) {
        self.buf.extend_from_slice(&(tag.len() as u32).to_be_bytes());
        self.buf.extend_from_slice(tag.as_bytes());
        self.buf.extend_from_slice(&(val.len() as u32).to_be_bytes());
        self.buf.extend_from_slice(val);
    }
    fn field_str(&mut self, tag: &str, val: &str) {
        self.field(tag, val.as_bytes());
    }
    fn field_u64(&mut self, tag: &str, val: u64) {
        self.field(tag, &val.to_be_bytes());
    }
    fn finish(self) -> String {
        sha256_hex(&self.buf)
    }
}

/// Map external manifest audience labels (including Unicode en-dash `"7–9"`) to canonical `AGE_BANDS`.
pub fn normalize_manifest_audience(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if AGE_BANDS.contains(&trimmed) {
        return Ok(trimmed.to_string());
    }
    // Explicitly map digit en-dash / em-dash ranges from external manifests (e.g. ParadeBanner "7–9" -> "7-9").
    let ascii_hyphen = trimmed.replace('\u{2013}', "-").replace('\u{2014}', "-");
    if AGE_BANDS.contains(&ascii_hyphen.as_str()) {
        return Ok(ascii_hyphen);
    }
    Err(format!(
        "Unsupported audience/age band '{trimmed}'. Expected one of {}.",
        AGE_BANDS.join(", ")
    ))
}

fn parse_numbered_stem(stem: &str) -> Option<usize> {
    let lower = stem.trim().to_ascii_lowercase();
    let digits = if let Some(rest) = lower.strip_prefix("page-") {
        rest
    } else if let Some(rest) = lower.strip_prefix("page_") {
        rest
    } else if let Some(rest) = lower.strip_prefix("page") {
        rest
    } else if let Some(rest) = lower.strip_prefix("p-") {
        rest
    } else if let Some(rest) = lower.strip_prefix("p_") {
        rest
    } else if let Some(rest) = lower.strip_prefix('p') {
        rest
    } else {
        lower.as_str()
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: usize = digits.parse().ok()?;
    if n == 0 { None } else { Some(n) }
}

fn is_cover_stem(stem: &str) -> bool {
    matches!(
        stem.trim().to_ascii_lowercase().as_str(),
        "cover" | "00-cover" | "00_cover" | "0-cover" | "front-cover" | "front_cover"
    )
}

fn is_image_ext(ext: &str) -> bool {
    matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp")
}

fn is_audio_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "wav" | "mp3" | "ogg" | "m4a" | "webm"
    )
}

fn reject_traversal_and_reparse_chain(path: &Path, label: &str) -> Result<(), String> {
    let mut cur = PathBuf::new();
    let mut saw_normal = false;
    for comp in path.components() {
        if matches!(comp, std::path::Component::ParentDir) {
            return Err(format!("{label} rejects parent directory traversal ('..')."));
        }
        cur.push(comp.as_os_str());
        if matches!(comp, std::path::Component::Normal(_)) {
            saw_normal = true;
        }
        if !saw_normal {
            continue;
        }
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if is_reparse_metadata(&meta) {
                    return Err(format!(
                        "{label} rejects symlink/junction/reparse path: {}",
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

fn relative_forward_path(root: &Path, path: &Path) -> Result<String, String> {
    let rel = path
        .strip_prefix(root)
        .map_err(|_| format!("File escaped bundle root: {}", path.display()))?;
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            std::path::Component::Normal(seg) => {
                parts.push(
                    seg.to_str()
                        .ok_or_else(|| "Filename must be valid UTF-8.".to_string())?
                        .to_string(),
                );
            }
            _ => return Err("Bundle relative path must not contain traversal segments.".into()),
        }
    }
    if parts.is_empty() {
        return Err("Bundle file path must refer to a file inside the root.".into());
    }
    Ok(parts.join("/"))
}

fn collect_bundle_media_files(canonical_base: &Path) -> Result<Vec<PathBuf>, String> {
    let meta = fs::symlink_metadata(canonical_base)
        .map_err(|e| format!("Could not inspect bundle folder: {e}"))?;
    if is_reparse_metadata(&meta) || !meta.is_dir() {
        return Err("Bundle folder must be a real directory (no symlinks or junctions).".into());
    }

    let mut dirs_to_scan = vec![canonical_base.to_path_buf()];
    for sub in ["images", "art", "artwork", "pages", "audio", "narration"] {
        let candidate = canonical_base.join(sub);
        if let Ok(sub_meta) = fs::symlink_metadata(&candidate) {
            if is_reparse_metadata(&sub_meta) {
                return Err(format!(
                    "Bundle rejects symlink/junction subfolder: {}",
                    candidate.display()
                ));
            }
            if sub_meta.is_dir() {
                let canon_sub = crate::canonical_local_disk_dir(&candidate, "Bundle subfolder")?;
                if !crate::path_strictly_inside_root(&canon_sub, canonical_base) {
                    return Err(format!(
                        "Bundle subfolder resolved outside bundle root: {}",
                        candidate.display()
                    ));
                }
                dirs_to_scan.push(canon_sub);
            }
        }
    }

    let mut files = Vec::new();
    let mut seen_entries = 0usize;
    for dir in dirs_to_scan {
        let entries =
            fs::read_dir(&dir).map_err(|e| format!("Could not read {}: {e}", dir.display()))?;
        for entry in entries {
            seen_entries += 1;
            if seen_entries > MAX_BUNDLE_DIR_ENTRIES {
                return Err(format!(
                    "Bundle folder contains more than {MAX_BUNDLE_DIR_ENTRIES} entries; narrow the folder before importing."
                ));
            }
            let entry = entry.map_err(|e| format!("Could not read directory entry: {e}"))?;
            let path = entry.path();
            let fmeta = fs::symlink_metadata(&path)
                .map_err(|e| format!("Could not inspect {}: {e}", path.display()))?;
            if is_reparse_metadata(&fmeta) {
                return Err(format!(
                    "Bundle rejects symlink/reparse entry: {}",
                    path.display()
                ));
            }
            if fmeta.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Plain text requires an explicit author-selected boundary rule. A literal divider
/// is ordinary page text in blank-line mode. No implicit mode detection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlainManuscriptSplitMode { BlankLines, Divider }

struct PlainManuscriptSplit { pages: Vec<String>, empty_chunks: usize }

fn split_plain_manuscript_verbatim(raw: &str, mode: PlainManuscriptSplitMode) -> PlainManuscriptSplit {
    // BOM is an input encoding marker, CRLF and lone CR are normalized. All
    // retained line content stays exactly as authored; only selected separator
    // lines are removed. Empty chunks are counted for the preview, not hidden.
    let cleaned = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let normalized = cleaned.replace("\r\n", "\n").replace('\r', "\n");
    let mut result = PlainManuscriptSplit { pages: Vec::new(), empty_chunks: 0 };
    let mut current: Vec<&str> = Vec::new();
    let flush = |current: &mut Vec<&str>, result: &mut PlainManuscriptSplit| {
        let chunk = current.join("\n");
        if chunk.trim().is_empty() { result.empty_chunks += 1; }
        else { result.pages.push(chunk); }
        current.clear();
    };
    for line in normalized.split('\n') {
        let boundary = line.trim_matches([' ', '\t']);
        let separator = match mode {
            PlainManuscriptSplitMode::BlankLines => boundary.is_empty(),
            PlainManuscriptSplitMode::Divider => matches!(boundary, "---" | "===" | "***"),
        };
        if separator { flush(&mut current, &mut result); }
        else { current.push(line); }
    }
    if !current.is_empty() { flush(&mut current, &mut result); }
    result
}

pub fn inspect_content_bundle(
    target_path: &Path,
    media_override_dir: Option<&Path>,
    plain_split_mode: Option<PlainManuscriptSplitMode>,
) -> Result<(BundleInspectionReport, Option<StagedBundle>), String> {
    let (report, staged, _) =
        inspect_content_bundle_internal(target_path, media_override_dir, plain_split_mode, false)?;
    Ok((report, staged))
}

fn inspect_content_bundle_internal(
    target_path: &Path,
    media_override_dir: Option<&Path>,
    plain_split_mode: Option<PlainManuscriptSplitMode>,
    collect_payload: bool,
) -> Result<(BundleInspectionReport, Option<StagedBundle>, Option<BundleCommitPayload>), String> {
    reject_traversal_and_reparse_chain(target_path, "Selected bundle path")?;
    if let Some(ov) = media_override_dir {
        reject_traversal_and_reparse_chain(ov, "Selected media folder")?;
    }
    let meta = fs::symlink_metadata(target_path)
        .map_err(|e| format!("Could not inspect selected bundle path: {e}"))?;
    if is_reparse_metadata(&meta) {
        return Err("Selected bundle path cannot be a symlink or junction.".into());
    }

    let (canonical_base_dir, manifest_file, manuscript_file) = if meta.is_file() {
        let parent = target_path
            .parent()
            .ok_or_else(|| "Selected file has no parent folder.".to_string())?;
        let canon_parent = crate::canonical_local_disk_dir(parent, "Selected bundle folder")?;
        let ext = target_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "json" {
            (canon_parent, Some(target_path.to_path_buf()), None)
        } else {
            (canon_parent, None, Some(target_path.to_path_buf()))
        }
    } else if meta.is_dir() {
        let canon_dir = crate::canonical_local_disk_dir(target_path, "Selected bundle folder")?;
        let mf = canon_dir.join("page-manifest.json");
        let txt = ["manuscript.md", "manuscript.txt", "story.md", "story.txt"]
            .into_iter()
            .map(|n| canon_dir.join(n))
            .find(|p| p.is_file());
        (canon_dir, if mf.is_file() { Some(mf) } else { None }, txt)
    } else {
        return Err("Choose a folder, page-manifest.json, or manuscript file.".into());
    };

    let canonical_media_dir = match media_override_dir {
        Some(ov) => crate::canonical_local_disk_dir(ov, "Selected media folder")?,
        None => canonical_base_dir.clone(),
    };

    let mut validation_errors: Vec<String> = Vec::new();
    let mut manuscript_split_notice = None;
    let mut remaining_input_budget = MAX_BUNDLE_INPUT_BYTES;
    let mut report_bytes: usize = 0;

    let (
        source_kind,
        raw_source_rel,
        raw_source_bytes_len,
        raw_source_sha256,
        raw_source_identity,
        title,
        author,
        raw_audience,
        resolved_age_band,
        trim,
        content_notice,
        credits,
        dedication,
        cover_alt,
        raw_pages,
    ): (
        &'static str,
        String,
        u64,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        Vec<(usize, String, String, String, String)>,
    ) = if let Some(mf_path) = &manifest_file {
        let (bytes, ident) = crate::read_handle_safe_regular_file(
            mf_path,
            &canonical_base_dir,
            4 * 1024 * 1024,
            remaining_input_budget,
        )?;
        remaining_input_budget = remaining_input_budget.saturating_sub(ident.byte_len);
        let raw_sha = sha256_hex(&bytes);
        let raw_rel = relative_forward_path(&canonical_base_dir, &ident.final_path)?;
        let parsed: ExternalManifestFile = serde_json::from_slice(&bytes)
            .map_err(|e| format!("Could not parse page-manifest.json: {e}"))?;
        let raw_aud = parsed
            .age_band
            .clone()
            .or(parsed.audience.clone())
            .unwrap_or_else(|| "4-7".to_string());
        let resolved_age = match normalize_manifest_audience(&raw_aud) {
            Ok(band) => band,
            Err(e) => {
                validation_errors.push(e);
                "4-7".to_string()
            }
        };
        let resolved_trim = parsed.trim.unwrap_or_else(|| TRIM_SQUARE_8X8.to_string());
        if let Err(e) = validate_trim(&resolved_trim) {
            validation_errors.push(e);
        }
        let notice = parsed.status.unwrap_or_default().trim().to_string();
        let resolved_author = match parsed.author.map(|a| a.trim().to_string()) {
            Some(a) if !a.is_empty() => a,
            _ => "Unattributed Private Sample".to_string(),
        };
        if let Some(expected_count) = parsed.page_count {
            if expected_count != parsed.pages.len() {
                validation_errors.push(format!(
                    "Manifest page_count ({expected_count}) does not match pages array length ({}).",
                    parsed.pages.len()
                ));
            }
        }
        let mut ordered_ext = parsed.pages;
        ordered_ext.sort_by_key(|p| p.page);
        for (idx, p) in ordered_ext.iter().enumerate() {
            if p.page != idx + 1 {
                validation_errors.push(format!(
                    "Manifest pages must be numbered sequentially 1..N (expected {}, found {}).",
                    idx + 1,
                    p.page
                ));
                break;
            }
        }
        let tuples = ordered_ext
            .into_iter()
            .map(|p| {
                (
                    p.page,
                    p.text,
                    p.art_note.unwrap_or_default(),
                    p.caption.unwrap_or_default(),
                    p.image_alt.unwrap_or_default(),
                )
            })
            .collect();
        (
            "manifest",
            raw_rel,
            ident.byte_len,
            raw_sha,
            ident.identity_key(),
            parsed.title.trim().to_string(),
            resolved_author,
            raw_aud,
            resolved_age,
            resolved_trim,
            notice,
            parsed.credits.unwrap_or_default().trim().to_owned(),
            parsed.dedication.unwrap_or_default().trim().to_owned(),
            parsed.cover_alt.unwrap_or_default().trim().to_owned(),
            tuples,
        )
    } else if let Some(ms_path) = &manuscript_file {
        let mode = plain_split_mode.ok_or_else(|| {
            "Choose blank-line or divider page boundaries before importing plain manuscript text."
                .to_string()
        })?;
        let (bytes, ident) = crate::read_handle_safe_regular_file(
            ms_path,
            &canonical_base_dir,
            1_048_576,
            remaining_input_budget,
        )?;
        remaining_input_budget = remaining_input_budget.saturating_sub(ident.byte_len);
        let raw_sha = sha256_hex(&bytes);
        let raw_rel = relative_forward_path(&canonical_base_dir, &ident.final_path)?;
        let raw_str = String::from_utf8(bytes)
            .map_err(|_| "Manuscript file must be UTF-8 plain text or Markdown.".to_string())?;
        let split = split_plain_manuscript_verbatim(&raw_str, mode);
        let label = match mode {
            PlainManuscriptSplitMode::BlankLines => "blank lines",
            PlainManuscriptSplitMode::Divider => "divider lines (---, ===, ***)",
        };
        manuscript_split_notice = Some(format!(
            "Page boundaries: {label}. Normalized line endings; retained page content unchanged. Empty or whitespace-only chunks omitted: {}. Review page breaks before applying.",
            split.empty_chunks
        ));
        let chunks = split.pages;
        let folder_title = canonical_base_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Imported Bundle")
            .replace(['-', '_'], " ");
        let tuples = chunks
            .into_iter()
            .enumerate()
            .map(|(i, t)| (i + 1, t, String::new(), String::new(), String::new()))
            .collect();
        (
            "plain-manuscript",
            raw_rel,
            ident.byte_len,
            raw_sha,
            ident.identity_key(),
            folder_title,
            "Author Manuscript Bundle".to_string(),
            "4-7".to_string(),
            "4-7".to_string(),
            TRIM_SQUARE_8X8.to_string(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            tuples,
        )
    } else {
        return Err(
            "No page-manifest.json or manuscript.txt / manuscript.md found in the selected folder."
                .into(),
        );
    };

    if title.is_empty() || title.chars().count() > TITLE_MAX_CHARS || contains_markup(&title) {
        validation_errors.push(format!(
            "Bundle title must be plain text (1..={TITLE_MAX_CHARS} chars)."
        ));
    }
    if author.is_empty() || author.chars().count() > AUTHOR_MAX_CHARS || contains_markup(&author) {
        validation_errors.push(format!(
            "Bundle author must be plain text (1..={AUTHOR_MAX_CHARS} chars)."
        ));
    }
    if (raw_pages.len() as i64) < PAGE_COUNT_MIN || (raw_pages.len() as i64) > PAGE_COUNT_MAX {
        validation_errors.push(format!(
            "Bundle page count ({}) must be between {PAGE_COUNT_MIN} and {PAGE_COUNT_MAX}.",
            raw_pages.len()
        ));
    }
    if let Err(e) = validate_plain_optional_field(
        &content_notice,
        CONTENT_NOTICE_MAX_CHARS,
        "Manifest status notice",
    ) {
        validation_errors.push(e);
    }

    for result in [
        crate::models::validate_credits(&credits),
        crate::models::validate_dedication(&dedication),
        crate::models::validate_cover_alt(&cover_alt),
    ] {
        if let Err(e) = result { validation_errors.push(e); }
    }

    for (pos, text, note, cap, alt) in &raw_pages {
        if blank(text) {
            validation_errors.push(format!("Page {pos} manuscript text is empty."));
        }
        if text.len() > MAX_PAGE_TEXT_BYTES {
            validation_errors.push(format!("Page {pos} exceeds the 32 KiB page text limit."));
        }
        if contains_markup(text) {
            validation_errors.push(format!(
                "Page {pos} contains HTML or executable link markup."
            ));
        }
        if let Err(e) = validate_scene_prompt(note) {
            validation_errors.push(format!("Page {pos}: {e}"));
        }
        if let Err(e) = validate_plain_optional_field(cap, 240, "Caption") {
            validation_errors.push(format!("Page {pos}: {e}"));
        }
        if let Err(e) = validate_plain_optional_field(alt, 240, "Image alt text") {
            validation_errors.push(format!("Page {pos}: {e}"));
        }
    }

    let candidate_files = collect_bundle_media_files(&canonical_media_dir)?;

    let mut cover_candidates: Vec<PathBuf> = Vec::new();
    let mut page_img_candidates: HashMap<usize, Vec<PathBuf>> = HashMap::new();
    let mut page_aud_candidates: HashMap<usize, Vec<PathBuf>> = HashMap::new();

    for file in candidate_files {
        let Some(ext) = file.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let Some(stem) = file.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if is_image_ext(ext) {
            if is_cover_stem(stem) {
                cover_candidates.push(file);
            } else if let Some(num) = parse_numbered_stem(stem) {
                if num <= raw_pages.len() {
                    page_img_candidates.entry(num).or_default().push(file);
                }
            }
        } else if is_audio_ext(ext) {
            if let Some(num) = parse_numbered_stem(stem) {
                if num <= raw_pages.len() {
                    page_aud_candidates.entry(num).or_default().push(file);
                }
            }
        }
    }

    if cover_candidates.len() > 1 {
        validation_errors.push("Multiple cover image files matched in bundle folder; keep only one cover image.".into());
    }

    let mut cover_meta: Option<(String, String, &'static str, u64, String, String)> = None;
    let mut cover_payload: Option<(&'static str, Vec<u8>)> = None;
    let mut cover_thumbnail_data_uri: Option<String> = None;
    let mut cover_dimensions: Option<(u32, u32)> = None;
    if cover_candidates.len() == 1 {
        let cpath = &cover_candidates[0];
        let cname = cpath
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("cover")
            .to_string();
        match crate::read_handle_safe_regular_file(
            cpath,
            &canonical_media_dir,
            MAX_IMAGE_BYTES,
            remaining_input_budget,
        )
        .and_then(|(b, ident)| {
            let ext = validate_image_bytes(&b)?;
            let rel = relative_forward_path(&canonical_media_dir, &ident.final_path)?;
            let hash = sha256_hex(&b);
            if !collect_payload {
                let (thumb, w, h) = crate::asset_library::decode_thumbnail_png(&b)?;
                Ok((b, ident, ext, rel, hash, Some((thumb, w, h))))
            } else {
                Ok((b, ident, ext, rel, hash, None))
            }
        }) {
            Ok((bytes, ident, ext, rel, hash, maybe_thumb)) => {
                remaining_input_budget = remaining_input_budget.saturating_sub(ident.byte_len);
                if let Some((thumb, w, h)) = maybe_thumb {
                    let uri = format!("data:image/png;base64,{}", BASE64.encode(thumb));
                    report_bytes = report_bytes.saturating_add(uri.len());
                    if report_bytes > MAX_BUNDLE_REPORT_BYTES {
                        return Err("Bundle preview thumbnails exceed the aggregate 8 MiB report budget.".into());
                    }
                    cover_thumbnail_data_uri = Some(uri);
                    cover_dimensions = Some((w, h));
                }
                cover_meta = Some((cname, rel, ext, ident.byte_len, hash, ident.identity_key()));
                if collect_payload {
                    cover_payload = Some((ext, bytes));
                }
            }
            Err(e) => validation_errors.push(format!("Cover image ({cname}): {e}")),
        }
    }

    let mut hash_to_pages: HashMap<String, Vec<i64>> = HashMap::new();
    let mut page_summaries: Vec<BundlePageSummary> = Vec::with_capacity(raw_pages.len());
    let mut commit_pages: Vec<BundleCommitPage> = if collect_payload {
        Vec::with_capacity(raw_pages.len())
    } else {
        Vec::new()
    };
    let mut matched_image_pages = Vec::new();
    let mut missing_image_pages = Vec::new();
    let mut matched_audio_pages = Vec::new();
    let mut missing_audio_pages = Vec::new();

    let lower_notice = content_notice.to_ascii_lowercase();
    let is_unverified_sample = lower_notice.contains("private")
        || lower_notice.contains("not verified")
        || lower_notice.contains("test content")
        || author == "Unattributed Private Sample";
    let is_publication_cleared = false;
    let default_rights = if is_unverified_sample {
        "legacy-private-sample-unverified".to_string()
    } else {
        "unverified-private".to_string()
    };
    let rights_warning = if is_unverified_sample {
        "Private/unverified sample content — not cleared for publication or redistribution.".to_string()
    } else {
        "Rights are unverified by default (private local import only). Confirm you own or are licensed to use every text, image, and audio file before importing.".to_string()
    };

    let mut snap = SnapshotHasher::new("pagemaster-bundle-snapshot-v1");
    snap.field_str("canonical_base_dir", &canonical_base_dir.to_string_lossy().to_ascii_lowercase());
    snap.field_str("canonical_media_dir", &canonical_media_dir.to_string_lossy().to_ascii_lowercase());
    snap.field_str("source_kind", source_kind);
    snap.field_str(
        "plain_split_mode",
        match plain_split_mode {
            Some(PlainManuscriptSplitMode::BlankLines) => "blank-lines",
            Some(PlainManuscriptSplitMode::Divider) => "divider",
            None => "none",
        },
    );
    snap.field_str("raw_source_rel", &raw_source_rel);
    snap.field_u64("raw_source_bytes_len", raw_source_bytes_len);
    snap.field_str("raw_source_sha256", &raw_source_sha256);
    snap.field_str("raw_source_identity", &raw_source_identity);
    snap.field_str("title", &title);
    snap.field_str("author", &author);
    snap.field_str("raw_audience", &raw_audience);
    snap.field_str("resolved_age_band", &resolved_age_band);
    snap.field_str("trim", &trim);
    snap.field_str("content_notice", &content_notice);
    // Raw manifest SHA already binds these explicit metadata fields. Preserve v1
    // fingerprint compatibility so existing duplicate ledgers remain effective.
    snap.field_str("default_rights", &default_rights);
    snap.field_u64("is_publication_cleared", u64::from(is_publication_cleared));
    if let Some((_, ref rel, ext, blen, ref sha, ref ik)) = cover_meta {
        snap.field_str("cover_present", "1");
        snap.field_str("cover_rel", rel);
        snap.field_str("cover_ext", ext);
        snap.field_u64("cover_len", blen);
        snap.field_str("cover_sha256", sha);
        snap.field_str("cover_identity", ik);
    } else {
        snap.field_str("cover_present", "0");
    }

    for (pos_usize, text, art_note, caption, image_alt) in raw_pages {
        let pos = pos_usize as i64;
        let mut page_img_meta: Option<(String, String, &'static str, u64, String, String)> = None;
        let mut page_img_payload: Option<(&'static str, Vec<u8>)> = None;
        let mut page_img_thumb: Option<String> = None;
        let mut page_img_dims: Option<(u32, u32)> = None;
        if let Some(imgs) = page_img_candidates.get(&pos_usize) {
            if imgs.len() > 1 {
                validation_errors.push(format!(
                    "Page {pos} matched multiple image files; keep one unique file per page."
                ));
            } else {
                let ipath = &imgs[0];
                let iname = ipath
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("page.png")
                    .to_string();
                match crate::read_handle_safe_regular_file(
                    ipath,
                    &canonical_media_dir,
                    MAX_IMAGE_BYTES,
                    remaining_input_budget,
                )
                .and_then(|(b, ident)| {
                    let ext = validate_image_bytes(&b)?;
                    let rel = relative_forward_path(&canonical_media_dir, &ident.final_path)?;
                    let hash = sha256_hex(&b);
                    if !collect_payload {
                        let (thumb, w, h) = crate::asset_library::decode_thumbnail_png(&b)?;
                        Ok((b, ident, ext, rel, hash, Some((thumb, w, h))))
                    } else {
                        Ok((b, ident, ext, rel, hash, None))
                    }
                }) {
                    Ok((bytes, ident, ext, rel, hash, maybe_thumb)) => {
                        remaining_input_budget = remaining_input_budget.saturating_sub(ident.byte_len);
                        hash_to_pages.entry(hash.clone()).or_default().push(pos);
                        matched_image_pages.push(pos);
                        if let Some((thumb, w, h)) = maybe_thumb {
                            let uri = format!("data:image/png;base64,{}", BASE64.encode(thumb));
                            report_bytes = report_bytes.saturating_add(uri.len());
                            if report_bytes > MAX_BUNDLE_REPORT_BYTES {
                                return Err("Bundle preview thumbnails exceed the aggregate 8 MiB report budget.".into());
                            }
                            page_img_thumb = Some(uri);
                            page_img_dims = Some((w, h));
                        }
                        page_img_meta = Some((iname, rel, ext, ident.byte_len, hash, ident.identity_key()));
                        if collect_payload {
                            page_img_payload = Some((ext, bytes));
                        }
                    }
                    Err(e) => validation_errors.push(format!("Page {pos} image ({iname}): {e}")),
                }
            }
        } else {
            missing_image_pages.push(pos);
        }

        let mut page_aud_meta: Option<(String, String, &'static str, u64, String, String)> = None;
        let mut page_aud_payload: Option<(&'static str, Vec<u8>)> = None;
        if let Some(auds) = page_aud_candidates.get(&pos_usize) {
            if auds.len() > 1 {
                validation_errors.push(format!(
                    "Page {pos} matched multiple audio files; keep one audio file per page."
                ));
            } else {
                let apath = &auds[0];
                let aname = apath
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("audio")
                    .to_string();
                match crate::read_handle_safe_regular_file(
                    apath,
                    &canonical_media_dir,
                    MAX_AUDIO_BYTES,
                    remaining_input_budget,
                )
                .and_then(|(b, ident)| {
                    let (ext, _) = validate_audio_bytes(&b)?;
                    let rel = relative_forward_path(&canonical_media_dir, &ident.final_path)?;
                    let hash = sha256_hex(&b);
                    Ok((b, ident, ext, rel, hash))
                }) {
                    Ok((bytes, ident, ext, rel, hash)) => {
                        remaining_input_budget = remaining_input_budget.saturating_sub(ident.byte_len);
                        matched_audio_pages.push(pos);
                        page_aud_meta = Some((aname, rel, ext, ident.byte_len, hash, ident.identity_key()));
                        if collect_payload {
                            page_aud_payload = Some((ext, bytes));
                        }
                    }
                    Err(e) => validation_errors.push(format!("Page {pos} audio ({aname}): {e}")),
                }
            }
        } else {
            missing_audio_pages.push(pos);
        }

        snap.field_u64("page_pos", pos as u64);
        snap.field_u64("page_text_len", text.len() as u64);
        snap.field_str("page_text_sha", &sha256_hex(text.as_bytes()));
        snap.field_str("page_note", &art_note);
        snap.field_str("page_caption", &caption);
        snap.field_str("page_alt", &image_alt);
        if let Some((_, ref rel, ext, blen, ref sha, ref ik)) = page_img_meta {
            snap.field_str("img_present", "1");
            snap.field_str("img_rel", rel);
            snap.field_str("img_ext", ext);
            snap.field_u64("img_len", blen);
            snap.field_str("img_sha", sha);
            snap.field_str("img_id", ik);
        } else {
            snap.field_str("img_present", "0");
        }
        if let Some((_, ref rel, ext, blen, ref sha, ref ik)) = page_aud_meta {
            snap.field_str("aud_present", "1");
            snap.field_str("aud_rel", rel);
            snap.field_str("aud_ext", ext);
            snap.field_u64("aud_len", blen);
            snap.field_str("aud_sha", sha);
            snap.field_str("aud_id", ik);
        } else {
            snap.field_str("aud_present", "0");
        }

        let preview: String = text.chars().take(100).collect();
        report_bytes = report_bytes.saturating_add(preview.len());
        if report_bytes > MAX_BUNDLE_REPORT_BYTES {
            return Err("Bundle preview exceeds the aggregate 8 MiB report budget.".into());
        }
        page_summaries.push(BundlePageSummary {
            position: pos,
            text_bytes: text.len(),
            text_preview: preview,
            has_art_note: !art_note.trim().is_empty(),
            image_filename: page_img_meta.as_ref().map(|x| x.0.clone()),
            image_sha256: page_img_meta.as_ref().map(|x| x.4.clone()),
            image_thumbnail_data_uri: page_img_thumb,
            image_dimensions: page_img_dims,
            audio_filename: page_aud_meta.as_ref().map(|x| x.0.clone()),
            audio_sha256: page_aud_meta.as_ref().map(|x| x.4.clone()),
        });
        if collect_payload {
            commit_pages.push(BundleCommitPage {
                text,
                scene_note: art_note,
                caption,
                image_alt,
                image: page_img_payload,
                audio: page_aud_payload,
            });
        }
    }

    let mut duplicate_image_errors: Vec<String> = Vec::new();
    let mut dup_keys: Vec<_> = hash_to_pages
        .into_iter()
        .filter(|(_, pages)| pages.len() > 1)
        .collect();
    dup_keys.sort_by_key(|(_, pages)| pages[0]);
    for (hash, pages) in dup_keys {
        let list = pages
            .iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        duplicate_image_errors.push(format!(
            "Duplicate image bytes detected across pages [{list}] (SHA-256 {}…); every illustrated page must have a unique image.",
            &hash[..12]
        ));
    }

    let bundle_sha256 = snap.finish();
    let can_commit = validation_errors.is_empty() && duplicate_image_errors.is_empty();
    let cover_present = cover_meta.is_some();
    let is_complete_illustrated_book =
        can_commit && cover_present && missing_image_pages.is_empty();
    let token = if can_commit {
        uuid::Uuid::new_v4().to_string()
    } else {
        String::new()
    };

    let report = BundleInspectionReport {
        bundle_token: token,
        bundle_sha256: bundle_sha256.clone(),
        source_label: target_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("bundle")
            .to_string(),
        title: title.clone(),
        author: author.clone(),
        raw_audience,
        resolved_age_band: resolved_age_band.clone(),
        trim: trim.clone(),
        content_notice: content_notice.clone(),
        credits: credits.clone(),
        dedication: dedication.clone(),
        cover_alt: cover_alt.clone(),
        rights_status: default_rights.clone(),
        rights_warning,
        is_publication_cleared,
        duplicate_of_existing_book: false,
        existing_duplicate_book_ids: Vec::new(),
        page_count: page_summaries.len(),
        cover_present,
        cover_filename: cover_meta.as_ref().map(|c| c.0.clone()),
        cover_sha256: cover_meta.as_ref().map(|c| c.4.clone()),
        cover_thumbnail_data_uri,
        cover_dimensions,
        matched_image_pages,
        missing_image_pages,
        matched_audio_pages,
        missing_audio_pages,
        duplicate_image_errors,
        validation_errors,
        manuscript_split_notice,
        is_complete_illustrated_book,
        can_commit,
        pages: page_summaries,
    };

    let staged = if can_commit {
        Some(StagedBundle {
            bundle_sha256,
            target_path: target_path.to_path_buf(),
            media_override_dir: media_override_dir.map(|p| p.to_path_buf()),
            plain_split_mode,
            review_profile_dir: None,
            staged_at: std::time::Instant::now(),
        })
    } else {
        None
    };
    let payload = if can_commit && collect_payload {
        Some(BundleCommitPayload {
            title,
            author,
            resolved_age_band,
            trim,
            content_notice,
            credits,
            dedication,
            cover_alt,
            default_rights,
            cover: cover_payload,
            pages: commit_pages,
        })
    } else {
        None
    };

    Ok((report, staged, payload))
}

pub fn stage_bundle(
    store: &BundleStagingStore,
    token: String,
    mut staged: StagedBundle,
    review_profile_dir: PathBuf,
) -> Result<(), String> {
    if token.is_empty() {
        return Err("Bundle failed validation and cannot be staged.".into());
    }
    staged.review_profile_dir = Some(review_profile_dir);
    staged.staged_at = std::time::Instant::now();
    let mut guard = store
        .0
        .lock()
        .map_err(|_| "Could not access staged bundle store.".to_string())?;
    if let Some((_, ref s)) = guard.staged {
        if s.staged_at.elapsed().as_secs() > MAX_BUNDLE_STAGE_AGE_SECS {
            guard.staged = None;
        }
    }
    if guard.staged.is_some() {
        return Err(
            "Only one bundle preview may be staged at a time. Finish or cancel the active preview first."
                .into(),
        );
    }
    guard.staged = Some((token, staged));
    Ok(())
}

pub fn discard_staged_bundle(store: &BundleStagingStore, token: &str) {
    if let Ok(mut guard) = store.0.lock() {
        if let Some((ref cur, _)) = guard.staged {
            if cur == token {
                guard.staged = None;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn commit_staged_bundle<F>(
    db: &crate::db::Database,
    store: &BundleStagingStore,
    active_profile_dir: &Path,
    bundle_token: &str,
    expected_bundle_sha256: &str,
    confirmed: bool,
    allow_duplicate: bool,
    retry_committed: bool,
    pre_commit_check: F,
) -> Result<crate::models::BookWithPages, String>
where
    F: FnOnce() -> Result<(), String>,
{
    if !confirmed {
        return Err("Explicit confirmation is required before importing this bundle.".into());
    }
    if bundle_token.trim().is_empty() || expected_bundle_sha256.trim().is_empty() {
        return Err("Missing bundle preview token or fingerprint. Re-preview the bundle first.".into());
    }
    if retry_committed {
        if let Some(existing_id) = db.find_book_by_commit_token(bundle_token, expected_bundle_sha256)? {
            return db.get_book(&existing_id);
        }
    }
    let (_permit, taken) = try_acquire_bundle_commit(store)?;
    let (stored_token, staged) = taken.ok_or_else(|| {
        "Bundle preview expired or was already used. Re-preview the bundle.".to_string()
    })?;
    if stored_token != bundle_token {
        return Err("Bundle preview token mismatch. Re-preview the bundle.".into());
    }
    if staged.staged_at.elapsed().as_secs() > MAX_BUNDLE_STAGE_AGE_SECS {
        return Err("Bundle preview expired. Re-preview the bundle before importing.".into());
    }
    if staged.review_profile_dir.as_deref() != Some(active_profile_dir) {
        return Err("Bundle preview belongs to a different isolated review profile.".into());
    }
    if staged.bundle_sha256 != expected_bundle_sha256 {
        return Err("Bundle fingerprint mismatch. Re-preview the bundle before importing.".into());
    }

    let existing_dups = db.find_books_by_bundle_sha256(expected_bundle_sha256)?;
    if !existing_dups.is_empty() && !allow_duplicate {
        return Err(
            "This exact bundle was already imported. Check 'Import another copy' to create a duplicate copy."
                .into(),
        );
    }

    // Re-inspect source files strictly with handle identity + payload load (move semantics).
    let (fresh_report, _fresh_staged, fresh_payload) = inspect_content_bundle_internal(
        &staged.target_path,
        staged.media_override_dir.as_deref(),
        staged.plain_split_mode,
        true,
    )?;
    if !fresh_report.can_commit || fresh_report.bundle_sha256 != expected_bundle_sha256 {
        return Err(
            "Bundle source files changed or became invalid after preview. Import cancelled; re-preview the bundle."
                .into(),
        );
    }
    let fresh = fresh_payload.ok_or_else(|| {
        "Bundle source failed re-validation before commit. Import cancelled.".to_string()
    })?;

    // Recheck caller guard (e.g. DirtyFlag) immediately before starting DB transaction.
    pre_commit_check()?;

    let scene_notes: Vec<String> = fresh.pages.iter().map(|p| p.scene_note.clone()).collect();
    let import = crate::db::ArchiveBookImport {
        id: uuid::Uuid::new_v4().to_string(),
        title: fresh.title,
        author: fresh.author,
        age_band: fresh.resolved_age_band,
        trim: fresh.trim,
        cover_color: "#3d4f6f".to_string(),
        cover_alt: fresh.cover_alt,
        dedication: fresh.dedication,
        credits: fresh.credits,
        created_at: String::new(),
        updated_at: String::new(),
        cover_image: fresh.cover.map(|(ext, bytes)| (ext.to_string(), bytes)),
        pages: fresh
            .pages
            .into_iter()
            .map(|p| crate::db::ArchivePageImport {
                id: uuid::Uuid::new_v4().to_string(),
                text: p.text,
                text_align: "left".to_string(),
                font_size: "md".to_string(),
                layout: if p.image.is_some() {
                    "art-top".to_string()
                } else {
                    "text-only".to_string()
                },
                image_alt: p.image_alt,
                caption: p.caption,
                image_fit: "contain".to_string(),
                image: p.image.map(|(ext, bytes)| (ext.to_string(), bytes)),
                audio: p.audio.map(|(ext, bytes)| (ext.to_string(), bytes)),
            })
            .collect(),
        reader_state: Vec::new(),
    };
    let sidecar = crate::db::ArchiveBundleSidecar {
        default_rights: fresh.default_rights,
        content_notice: fresh.content_notice,
        page_scene_notes: scene_notes,
        bundle_sha256: expected_bundle_sha256.to_string(),
        commit_token: bundle_token.to_string(),
    };
    db.import_archive_book_with_sidecar(&import, Some(&sidecar))
}

#[allow(dead_code)]
pub fn unique_page_hashes(report: &BundleInspectionReport) -> usize {
    report
        .pages
        .iter()
        .filter_map(|p| p.image_sha256.as_deref())
        .collect::<BTreeSet<_>>()
        .len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_intentional_manuscript_edge_whitespace() {
        let raw = "  indented A  \r\nnext line  \r\n\r\n   \r\n\r\nB";
        let split = split_plain_manuscript_verbatim(raw, PlainManuscriptSplitMode::BlankLines);
        assert_eq!(split.pages, vec!["  indented A  \nnext line  ", "B"]);
        assert_eq!(split.empty_chunks, 2);
    }

    #[test]
    fn explicit_split_preserves_literal_divider_and_inner_blank_lines() {
        let raw = "  A < 3  \r---\rinner  **token**\r\rB!  ";
        let blank_lines = split_plain_manuscript_verbatim(raw, PlainManuscriptSplitMode::BlankLines);
        assert_eq!(blank_lines.pages, vec!["  A < 3  \n---\ninner  **token**", "B!  "]);
        let dividers = split_plain_manuscript_verbatim(raw, PlainManuscriptSplitMode::Divider);
        assert_eq!(dividers.pages, vec!["  A < 3  ", "inner  **token**\n\nB!  "]);
    }

    #[test]
    fn plain_bundle_requires_explicit_split_mode_and_reports_omitted_chunks() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("manuscript.txt");
        fs::write(&file, "  A!  \r\n---\r\n   \r\n---\r\nB?\r\n---\r\nC.\r\n---\r\nD!").unwrap();
        let error = match inspect_content_bundle(&file, None, None) { Err(e) => e, Ok(_) => panic!("expected explicit mode required") };
        assert!(error.contains("Choose blank-line or divider"));
        let (report, _staged, payload) = inspect_content_bundle_internal(&file, None, Some(PlainManuscriptSplitMode::Divider), true).unwrap();
        assert!(report.manuscript_split_notice.unwrap().contains("omitted: 1"));
        assert_eq!(payload.unwrap().pages[0].text, "  A!  ");
    }

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn deterministic_local_provider_honors_cancellation_and_validates_png() {
        let adapter = LocalDeterministicPreviewAdapter;
        let est = adapter.estimate("", 2);
        assert!(!est.requires_network);
        assert_eq!(est.estimated_cost_usd_cents, 0);

        let req = ProviderGenerateRequest {
            trim: TRIM_SQUARE_8X8,
            target_key: "p1",
            model: "deterministic-preview-v1",
            character_sheet: "Two young detectives with magnifier",
            scene_prompt: "Sunny street poles with empty banner wire",
        };
        let cancel = AtomicBool::new(false);
        let bytes_a = adapter.generate(&req, &cancel).expect("generate a");
        let bytes_b = adapter.generate(&req, &cancel).expect("generate b");
        assert_eq!(sha256_hex(&bytes_a), sha256_hex(&bytes_b));
        assert_eq!(validate_image_bytes(&bytes_a).unwrap(), "png");

        let cancelled = AtomicBool::new(true);
        assert!(adapter.generate(&req, &cancelled).is_err());

        let byok = FencedByokProviderAdapter;
        let byok_est = byok.estimate("imagen", 1);
        assert!(byok_est.requires_network);
        assert!(!byok_est.price_verified);
        assert!(byok_est.summary.to_ascii_lowercase().contains("unverified"));
        assert!(byok_est.summary.to_ascii_lowercase().contains("fenced"));
        assert!(byok.generate(&req, &cancel).unwrap_err().contains("fenced"));
    }

    #[test]
    fn inspects_manifest_bundle_en_dash_7_9_unique_hashes_and_missing_inventory() {
        let dir = tempfile::tempdir().unwrap();
        let manifest_json = r#"{
          "title": "Synthetic Book Fixture",
          "audience": "7–9",
          "status": "private test content; not verified human-authored or cleared for public sale",
          "page_count": 4,
          "pages": [
            { "page": 1, "text": "Verbatim page 1 — exact bytes!", "art_note": "Note 1" },
            { "page": 2, "text": "Verbatim page 2.", "art_note": "Note 2" },
            { "page": 3, "text": "Verbatim page 3.", "art_note": "Note 3" },
            { "page": 4, "text": "Verbatim page 4.", "art_note": "Note 4" }
          ]
        }"#;
        let mf_path = dir.path().join("page-manifest.json");
        fs::write(&mf_path, manifest_json).unwrap();

        // 1. Zero images present: reports exact missing inventory without fabricating art.
        let (rep0, staged0) = inspect_content_bundle(&mf_path, None, None).unwrap();
        assert!(rep0.can_commit);
        assert!(staged0.is_some());
        assert_eq!(rep0.raw_audience, "7–9");
        assert_eq!(rep0.resolved_age_band, "7-9");
        assert!(!rep0.is_publication_cleared);
        assert!(!rep0.cover_present);
        assert!(!rep0.is_complete_illustrated_book);
        assert_eq!(rep0.missing_image_pages, vec![1, 2, 3, 4]);
        assert_eq!(rep0.author, "Unattributed Private Sample");

        // 2. Duplicate image bytes across pages 1 and 2 must be rejected.
        let p1 = RgbaImage::from_pixel(16, 16, Rgba([20, 90, 140, 255]));
        p1.save(dir.path().join("01.png")).unwrap();
        p1.save(dir.path().join("02.png")).unwrap();
        let (rep_dup, staged_dup) = inspect_content_bundle(&mf_path, None, None).unwrap();
        assert!(!rep_dup.can_commit);
        assert!(staged_dup.is_none());
        assert_eq!(rep_dup.duplicate_image_errors.len(), 1);

        // 3. Unique page images + cover pass uniqueness & inventory checks.
        let p2 = RgbaImage::from_pixel(16, 16, Rgba([140, 70, 30, 255]));
        p2.save(dir.path().join("02.png")).unwrap();
        let cov = RgbaImage::from_pixel(16, 16, Rgba([40, 120, 80, 255]));
        cov.save(dir.path().join("cover.png")).unwrap();
        let (rep_ok, _staged_ok, payload_ok) = inspect_content_bundle_internal(&mf_path, None, None, true).unwrap();
        assert!(rep_ok.can_commit);
        assert!(rep_ok.cover_present);
        assert_eq!(rep_ok.matched_image_pages, vec![1, 2]);
        assert_eq!(rep_ok.missing_image_pages, vec![3, 4]);
        assert!(!rep_ok.is_complete_illustrated_book);
        let pb = payload_ok.unwrap();
        assert_eq!(pb.pages[0].text, "Verbatim page 1 — exact bytes!");
        assert_eq!(pb.pages[0].scene_note, "Note 1");
    }

    #[test]
    fn fail_first_studio_defaults_must_not_claim_author_original_or_confirmed_rights() {
        let defaults = IllustrationSettings::default();
        assert_eq!(
            defaults.default_rights, "unverified-private",
            "default_rights must be unverified-private, got {}",
            defaults.default_rights
        );
        let parsed: AssetProvenance = serde_json::from_value(serde_json::json!({
            "target_key": "page:p1",
            "asset_kind": "image",
            "filename": "p1.png",
            "sha256": "abc",
            "byte_len": 10,
            "origin_kind": "imported",
            "created_at": "1"
        }))
        .expect("deserialize AssetProvenance");
        assert!(
            !parsed.rights_confirmed,
            "rights_confirmed must default to false, never auto-confirm"
        );
        assert_eq!(parsed.rights_status, "unverified-private");
        let byok = FencedByokProviderAdapter.estimate("imagen", 2);
        assert!(!byok.price_verified);
        assert!(byok.summary.to_ascii_lowercase().contains("not live provider pricing"));
    }

    #[test]
    fn fail_first_bundle_rejects_traversal_ancestor_reparse_and_unverified_publication_claim() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        fs::create_dir_all(&sub).unwrap();
        let manifest = r#"{
          "title": "Sample Human Author Book",
          "author": "Test Author",
          "audience": "4-7",
          "page_count": 4,
          "pages": [
            { "page": 1, "text": "One." },
            { "page": 2, "text": "Two." },
            { "page": 3, "text": "Three." },
            { "page": 4, "text": "Four." }
          ]
        }"#;
        fs::write(dir.path().join("page-manifest.json"), manifest).unwrap();

        // 1. Traversal (..) in target_path must be rejected.
        let traversal = sub.join("..").join("page-manifest.json");
        assert!(
            inspect_content_bundle(&traversal, None, None).is_err(),
            "expected '..' traversal path to be rejected"
        );

        // 2. Ancestor NTFS junction (placed in sibling dir so step 3 tests a clean folder).
        #[cfg(windows)]
        {
            let junc_parent = tempfile::tempdir().unwrap();
            let junc = junc_parent.path().join("junc");
            let st = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&junc)
                .arg(dir.path())
                .status()
                .expect("mklink /J");
            if st.success() {
                assert!(
                    inspect_content_bundle(&junc.join("page-manifest.json"), None, None).is_err(),
                    "expected junction ancestor path to be rejected"
                );
            }
        }

        // 3. Manifest without explicit clearance must NEVER claim publication cleared.
        let (rep, _staged) = inspect_content_bundle(&dir.path().join("page-manifest.json"), None, None).unwrap();
        assert!(
            !rep.is_publication_cleared,
            "manifest without explicit clearance must not set is_publication_cleared=true"
        );
    }

    #[test]
    fn bundle_commit_rejects_unconfirmed_wrong_hash_stale_profile_drift_and_replay() {
        let dir = tempfile::tempdir().unwrap();
        let db_dir = tempfile::tempdir().unwrap();
        let profile_a = dir.path().join("profile-a");
        let profile_b = dir.path().join("profile-b");
        fs::create_dir_all(&profile_a).unwrap();
        fs::create_dir_all(&profile_b).unwrap();
        let manifest_path = dir.path().join("page-manifest.json");
        fs::write(
            &manifest_path,
            r#"{
              "title": "Drift Test Book",
              "author": "Test Author",
              "audience": "7–9",
              "page_count": 4,
              "pages": [
                { "page": 1, "text": "Line 1." },
                { "page": 2, "text": "Line 2." },
                { "page": 3, "text": "Line 3." },
                { "page": 4, "text": "Line 4." }
              ]
            }"#,
        )
        .unwrap();
        let p1 = RgbaImage::from_pixel(32, 32, Rgba([10, 90, 140, 255]));
        p1.save(dir.path().join("01.png")).unwrap();

        let db = crate::db::Database::open(&db_dir.path().join("test.db")).unwrap();
        let existing_count = db.list_books().unwrap().len();
        let store = BundleStagingStore::default();

        let (rep, staged) = inspect_content_bundle(&manifest_path, None, None).unwrap();
        assert!(rep.can_commit);
        assert!(!rep.is_publication_cleared);
        assert_eq!(rep.rights_status, "unverified-private");
        assert!(rep.pages[0].image_thumbnail_data_uri.as_deref().unwrap().starts_with("data:image/png;base64,"));
        assert_eq!(rep.pages[0].image_dimensions, Some((32, 32)));
        stage_bundle(&store, rep.bundle_token.clone(), staged.unwrap(), profile_a.clone()).unwrap();

        // Unconfirmed must fail and NOT consume token.
        assert!(commit_staged_bundle(&db, &store, &profile_a, &rep.bundle_token, &rep.bundle_sha256, false, false, false, || Ok(())).is_err());
        // Cross-profile mismatch must fail and consume token.
        assert!(commit_staged_bundle(&db, &store, &profile_b, &rep.bundle_token, &rep.bundle_sha256, true, false, false, || Ok(())).is_err());
        // Wrong hash must fail.
        let (rep_h, st_h) = inspect_content_bundle(&manifest_path, None, None).unwrap();
        stage_bundle(&store, rep_h.bundle_token.clone(), st_h.unwrap(), profile_a.clone()).unwrap();
        assert!(commit_staged_bundle(&db, &store, &profile_a, &rep_h.bundle_token, "0000", true, false, false, || Ok(())).is_err());
        // DirtyFlag pre-commit check after re-inspection must abort with zero DB mutation.
        let (rep_dirty, st_dirty) = inspect_content_bundle(&manifest_path, None, None).unwrap();
        stage_bundle(&store, rep_dirty.bundle_token.clone(), st_dirty.unwrap(), profile_a.clone()).unwrap();
        assert!(commit_staged_bundle(&db, &store, &profile_a, &rep_dirty.bundle_token, &rep_dirty.bundle_sha256, true, false, false, || Err("dirty edits".into())).unwrap_err().contains("dirty edits"));
        assert_eq!(db.list_books().unwrap().len(), existing_count);

        // Valid commit succeeds with fresh book.
        let (rep_ok, st_ok) = inspect_content_bundle(&manifest_path, None, None).unwrap();
        stage_bundle(&store, rep_ok.bundle_token.clone(), st_ok.unwrap(), profile_a.clone()).unwrap();
        let imported = commit_staged_bundle(&db, &store, &profile_a, &rep_ok.bundle_token, &rep_ok.bundle_sha256, true, false, false, || Ok(())).unwrap();
        assert_eq!(imported.pages.len(), 4);
        assert_eq!(imported.pages[0].text, "Line 1.");
        assert_eq!(db.list_books().unwrap().len(), existing_count + 1);
        // Same-token replay without retry fails.
        assert!(commit_staged_bundle(&db, &store, &profile_a, &rep_ok.bundle_token, &rep_ok.bundle_sha256, true, false, false, || Ok(())).is_err());
        // Idempotent retry returns exact same committed book without creating a duplicate.
        let retried = commit_staged_bundle(&db, &store, &profile_a, &rep_ok.bundle_token, &rep_ok.bundle_sha256, true, false, true, || Ok(())).unwrap();
        assert_eq!(retried.book.id, imported.book.id);
        assert_eq!(db.list_books().unwrap().len(), existing_count + 1);
        // Fresh preview with same fingerprint requires allow_duplicate = true.
        let (rep_dup, st_dup) = inspect_content_bundle(&manifest_path, None, None).unwrap();
        assert_eq!(db.find_books_by_bundle_sha256(&rep_dup.bundle_sha256).unwrap().len(), 1);
        stage_bundle(&store, rep_dup.bundle_token.clone(), st_dup.unwrap(), profile_a.clone()).unwrap();
        assert!(commit_staged_bundle(&db, &store, &profile_a, &rep_dup.bundle_token, &rep_dup.bundle_sha256, true, false, false, || Ok(())).unwrap_err().contains("already imported"));
        let (rep_dup2, st_dup2) = inspect_content_bundle(&manifest_path, None, None).unwrap();
        stage_bundle(&store, rep_dup2.bundle_token.clone(), st_dup2.unwrap(), profile_a.clone()).unwrap();
        let copy2 = commit_staged_bundle(&db, &store, &profile_a, &rep_dup2.bundle_token, &rep_dup2.bundle_sha256, true, true, false, || Ok(())).unwrap();
        assert_ne!(copy2.book.id, imported.book.id);
        assert_eq!(db.list_books().unwrap().len(), existing_count + 2);

        // Drift after preview must fail closed.
        let (rep_d, st_d) = inspect_content_bundle(&manifest_path, None, None).unwrap();
        stage_bundle(&store, rep_d.bundle_token.clone(), st_d.unwrap(), profile_a.clone()).unwrap();
        fs::write(&manifest_path, r#"{
          "title": "Drift Test Book",
          "author": "Test Author",
          "audience": "7–9",
          "page_count": 4,
          "pages": [
            { "page": 1, "text": "CHANGED!" },
            { "page": 2, "text": "Line 2." },
            { "page": 3, "text": "Line 3." },
            { "page": 4, "text": "Line 4." }
          ]
        }"#).unwrap();
        assert!(commit_staged_bundle(&db, &store, &profile_a, &rep_d.bundle_token, &rep_d.bundle_sha256, true, true, false, || Ok(())).unwrap_err().contains("changed"));
        assert_eq!(db.list_books().unwrap().len(), existing_count + 2);
    }

    #[test]
    fn bundle_commit_rollback_leaves_no_partial_book_or_orphan_assets() {
        let dir = tempfile::tempdir().unwrap();
        let db_dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("profile");
        fs::create_dir_all(&profile).unwrap();
        let mf = dir.path().join("page-manifest.json");
        fs::write(&mf, r#"{
          "title": "Rollback Test",
          "author": "Test Author",
          "audience": "4-7",
          "page_count": 4,
          "pages": [
            { "page": 1, "text": "A." },
            { "page": 2, "text": "B." },
            { "page": 3, "text": "C." },
            { "page": 4, "text": "D." }
          ]
        }"#).unwrap();
        RgbaImage::from_pixel(16, 16, Rgba([20, 80, 120, 255])).save(dir.path().join("01.png")).unwrap();

        let db = crate::db::Database::open(&db_dir.path().join("rb.db")).unwrap();
        let before = db.list_books().unwrap().len();
        {
            let conn = db.lock().unwrap();
            conn.execute_batch(
                "CREATE TABLE book_studio_config (
                    book_id TEXT PRIMARY KEY,
                    enabled INTEGER NOT NULL DEFAULT 0,
                    provider TEXT NOT NULL DEFAULT 'disabled',
                    model TEXT NOT NULL DEFAULT '',
                    character_sheet TEXT NOT NULL DEFAULT '',
                    default_rights TEXT NOT NULL DEFAULT 'unverified-private',
                    content_notice TEXT NOT NULL DEFAULT '',
                    updated_at TEXT NOT NULL
                 );
                 CREATE TRIGGER test_abort_bundle_cfg
                 BEFORE INSERT ON book_studio_config
                 BEGIN SELECT RAISE(ABORT, 'simulated bundle sidecar failure'); END;"
            ).unwrap();
        }
        let store = BundleStagingStore::default();
        let (rep, st) = inspect_content_bundle(&mf, None, None).unwrap();
        stage_bundle(&store, rep.bundle_token.clone(), st.unwrap(), profile.clone()).unwrap();
        let err = commit_staged_bundle(&db, &store, &profile, &rep.bundle_token, &rep.bundle_sha256, true, false, false, || Ok(())).unwrap_err();
        assert!(err.contains("simulated bundle sidecar failure"), "unexpected: {err}");
        assert_eq!(db.list_books().unwrap().len(), before);
        let assets_root = db_dir.path().join("assets");
        let left_files = if assets_root.exists() {
            fs::read_dir(&assets_root).unwrap().count()
        } else {
            0
        };
        assert_eq!(left_files, 0, "rollback left orphan asset directory/files");
    }

    #[test]
    fn bundle_import_rejects_corrupt_duplicate_and_invalid_format() {
        let dir = tempfile::tempdir().unwrap();
        let mf = dir.path().join("page-manifest.json");
        fs::write(&mf, r#"{
          "title": "Corrupt Media Test",
          "author": "Test Author",
          "audience": "4-7",
          "page_count": 4,
          "pages": [
            { "page": 1, "text": "A." },
            { "page": 2, "text": "B." },
            { "page": 3, "text": "C." },
            { "page": 4, "text": "D." }
          ]
        }"#).unwrap();
        fs::write(dir.path().join("01.png"), b"<svg><script>alert(1)</script></svg>").unwrap();
        fs::write(dir.path().join("02.png"), b"not a valid image").unwrap();
        let (rep, staged) = inspect_content_bundle(&mf, None, None).unwrap();
        assert!(!rep.can_commit);
        assert!(staged.is_none());
        assert!(rep.validation_errors.len() >= 2);
    }

    #[test]
    fn handle_safe_guards_permit_and_bounds() {
        // Deterministic handle-info validator rejects multi-link, reparse, and directory flags.
        assert!(crate::validate_handle_info(0x80, 1).is_ok());
        assert!(crate::validate_handle_info(0x80, 2).is_err());
        assert!(crate::validate_handle_info(0x0400, 1).is_err());
        assert!(crate::validate_handle_info(0x0010, 1).is_err());

        // Single-flight permit enforces ONE in-flight op and releases on drop.
        let store = BundleStagingStore::default();
        {
            let _p1 = try_acquire_bundle_inspect(&store).expect("first permit");
            assert!(try_acquire_bundle_inspect(&store).is_err(), "concurrent inspect must be rejected");
        }
        let _p2 = try_acquire_bundle_inspect(&store).expect("permit released on drop");
        drop(_p2);

        // Outside-root file and physical hardlink check (reports explicit skip if sandbox denies hard_link).
        let root_dir = tempfile::tempdir().unwrap();
        let outside_dir = tempfile::tempdir().unwrap();
        let canon_root = crate::canonical_local_disk_dir(root_dir.path(), "test root").unwrap();
        let outside_file = outside_dir.path().join("outside.png");
        fs::write(&outside_file, b"abc").unwrap();
        assert!(crate::read_handle_safe_regular_file(&outside_file, &canon_root, 1024, 1024).is_err());

        let inside_file = root_dir.path().join("orig.png");
        fs::write(&inside_file, b"abc").unwrap();
        let link_path = outside_dir.path().join("hardlink.png");
        match fs::hard_link(&inside_file, &link_path) {
            Ok(()) => {
                assert!(
                    crate::read_handle_safe_regular_file(&inside_file, &canon_root, 1024, 1024).is_err(),
                    "physical hardlinked file must be rejected"
                );
            }
            Err(e) => {
                eprintln!("SKIP physical hardlink test (OS denied hard_link): {e}");
            }
        }

        // Subfolder junction escaping root must fail closed.
        #[cfg(windows)]
        {
            let junc_sub = root_dir.path().join("images");
            let st = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&junc_sub)
                .arg(outside_dir.path())
                .status()
                .expect("mklink /J");
            if st.success() {
                assert!(collect_bundle_media_files(&canon_root).is_err(), "escaping subfolder junction must fail");
            }
        }

        // Directory enumeration bound rejects oversized folders before decode.
        let crowded = tempfile::tempdir().unwrap();
        let canon_crowded = crate::canonical_local_disk_dir(crowded.path(), "crowded").unwrap();
        for i in 0..=(MAX_BUNDLE_DIR_ENTRIES) {
            fs::write(crowded.path().join(format!("f{i}.txt")), b"x").unwrap();
        }
        assert!(collect_bundle_media_files(&canon_crowded).is_err(), "exceeding MAX_BUNDLE_DIR_ENTRIES must fail");
    }

    #[test]
    fn bundle_import_portable_source_bytes_preserved_and_thumbnails_decoded() {
        let bundle = tempfile::tempdir().unwrap();
        let mut pages = Vec::new();
        let mut expected_texts = Vec::new();
        let mut expected_images = HashMap::new();
        for n in 1usize..=29 {
            let text = format!("Fixture page {n}: exact unicode — α and punctuation!");
            expected_texts.push(text.clone());
            pages.push(serde_json::json!({"page": n, "text": text, "image_alt": format!("Fixture image {n}")}));
            if n < 29 {
                let path = bundle.path().join(format!("{n:02}.png"));
                RgbaImage::from_pixel(16, 16, Rgba([n as u8, 90, 140, 255])).save(&path).unwrap();
                expected_images.insert(n, sha256_hex(&fs::read(&path).unwrap()));
            }
        }
        let cover_path = bundle.path().join("cover.png");
        RgbaImage::from_pixel(16, 16, Rgba([220, 120, 80, 255])).save(&cover_path).unwrap();
        let expected_cover = sha256_hex(&fs::read(&cover_path).unwrap());
        let manifest_path = bundle.path().join("page-manifest.json");
        let fixture = serde_json::json!({
            "title": "Portable synthetic fixture", "author":"Fixture author",
            "age_band":"4-7", "trim":TRIM_SQUARE_8X8,
            "credits":"Synthetic fixture attribution", "page_count":29, "pages":pages
        });
        let manifest_bytes = serde_json::to_vec(&fixture).unwrap();
        fs::write(&manifest_path, &manifest_bytes).unwrap();
        let (rep, staged) = inspect_content_bundle(&manifest_path, None, None).unwrap();
        assert!(rep.can_commit, "errors: {:?} dups: {:?}", rep.validation_errors, rep.duplicate_image_errors);
        assert!(!rep.is_publication_cleared);
        assert_eq!(rep.page_count, 29);
        assert!(rep.cover_present);
        assert_eq!(rep.cover_sha256.as_deref(), Some(expected_cover.as_str()));
        assert!(rep.cover_thumbnail_data_uri.as_deref().unwrap().starts_with("data:image/png;base64,"));
        assert!(rep.cover_dimensions.is_some());
        assert_eq!(rep.matched_image_pages.len(), 28);
        assert_eq!(rep.missing_image_pages, vec![29]);
        let db_dir = tempfile::tempdir().unwrap();
        let db_path = db_dir.path().join("fixture.db");
        let profile = db_dir.path().join("profile");
        fs::create_dir_all(&profile).unwrap();
        let imported_id = {
            let db = crate::db::Database::open(&db_path).unwrap();
            let store = BundleStagingStore::default();
            stage_bundle(&store, rep.bundle_token.clone(), staged.unwrap(), profile.clone()).unwrap();
            commit_staged_bundle(&db, &store, &profile, &rep.bundle_token, &rep.bundle_sha256,
                true, false, false, || Ok(())).unwrap().book.id
        };
        let reopened = crate::db::Database::open(&db_path).unwrap();
        let book = reopened.get_book(&imported_id).unwrap();
        assert_eq!(book.book.author, "Fixture author");
        assert_eq!(book.book.credits, "Synthetic fixture attribution");
        assert_eq!(book.pages.len(), 29);
        let (_, read_cover) = reopened.read_cover_image_bytes(&imported_id).unwrap().unwrap();
        assert_eq!(sha256_hex(&read_cover), expected_cover);
        for (idx, page) in book.pages.iter().enumerate() {
            let n = idx + 1;
            assert_eq!(page.text, expected_texts[idx]);
            if let Some(expected) = expected_images.get(&n) {
                let (_, actual) = reopened.read_page_image_bytes(&imported_id, &page.id).unwrap().unwrap();
                assert_eq!(&sha256_hex(&actual), expected);
                assert_eq!(&sha256_hex(&fs::read(bundle.path().join(format!("{n:02}.png"))).unwrap()), expected);
            } else {
                assert!(reopened.read_page_image_bytes(&imported_id, &page.id).unwrap().is_none());
            }
        }
        assert_eq!(fs::read(&manifest_path).unwrap(), manifest_bytes);
        assert_eq!(sha256_hex(&fs::read(&cover_path).unwrap()), expected_cover);
    }

    #[test]
    #[ignore = "requires explicit PAGEMASTER_TEST_PG14838_ARCHIVE public-domain review fixture"]
    fn bundle_import_real_gutenberg_source_bytes_preserved_and_thumbnails_decoded() {
        const PINNED_PG14838_SHA256: &str =
            "11cf577316a5813923382a62c683478754c4496f31e4a01198504cc6c53f4d00";
        let peter = PathBuf::from(std::env::var_os("PAGEMASTER_TEST_PG14838_ARCHIVE").expect("Set explicit fixture path for this opt-in test"));
        assert!(peter.is_file(), "required real fixture missing: {}", peter.display());
        let orig_bytes = fs::read(&peter).unwrap();
        let orig_sha = sha256_hex(&orig_bytes);
        assert_eq!(orig_sha, PINNED_PG14838_SHA256, "PG14838 source archive hash mismatch");

        let mut archive = zip::ZipArchive::new(Cursor::new(&orig_bytes)).unwrap();
        let mut manifest_bytes = Vec::new();
        archive.by_name("manifest.json").unwrap().read_to_end(&mut manifest_bytes).unwrap();
        let manifest_json: serde_json::Value = serde_json::from_slice(&manifest_bytes).unwrap();

        let book_meta = &manifest_json["book"];
        let bundle_dir = tempfile::tempdir().unwrap();
        let mut ext_pages = Vec::new();
        let mut expected_texts: Vec<String> = Vec::new();
        let mut expected_page_shas: HashMap<usize, String> = HashMap::new();
        let pages_arr = manifest_json["pages"].as_array().unwrap();
        assert_eq!(pages_arr.len(), 29);

        for (idx, p) in pages_arr.iter().enumerate() {
            let num = idx + 1;
            if let Some(img_name) = p["image"].as_str() {
                let mut img_bytes = Vec::new();
                archive.by_name(img_name).unwrap().read_to_end(&mut img_bytes).unwrap();
                let ext = Path::new(img_name).extension().and_then(|e| e.to_str()).unwrap_or("jpg");
                fs::write(bundle_dir.path().join(format!("{num:02}.{ext}")), &img_bytes).unwrap();
                expected_page_shas.insert(num, sha256_hex(&img_bytes));
            }
            let text = p["text"].as_str().unwrap_or("").to_string();
            expected_texts.push(text.clone());
            ext_pages.push(serde_json::json!({
                "page": num,
                "text": text,
                "image_alt": p["image_alt"].as_str().unwrap_or(""),
                "caption": p["caption"].as_str().unwrap_or("")
            }));
        }
        assert_eq!(expected_page_shas.len(), 28);

        let mut cov_bytes = Vec::new();
        archive.by_name("assets/cover.jpg").unwrap().read_to_end(&mut cov_bytes).unwrap();
        let expected_cover_sha = sha256_hex(&cov_bytes);
        fs::write(bundle_dir.path().join("cover.jpg"), &cov_bytes).unwrap();

        let ext_manifest = serde_json::json!({
            "title": book_meta["title"].as_str().unwrap_or("Peter Rabbit"),
            "author": book_meta["author"].as_str().unwrap_or("Beatrix Potter"),
            "age_band": book_meta["age_band"].as_str().unwrap_or("4-7"),
            "trim": book_meta["trim"].as_str().unwrap_or(TRIM_SQUARE_8X8),
            "status": "private source-byte test from lawful public-domain archive",
            "page_count": ext_pages.len(),
            "pages": ext_pages
        });
        let mf_path = bundle_dir.path().join("page-manifest.json");
        fs::write(&mf_path, serde_json::to_vec_pretty(&ext_manifest).unwrap()).unwrap();

        let (rep, staged) = inspect_content_bundle(&mf_path, None, None).unwrap();
        assert!(rep.can_commit, "errors: {:?} dups: {:?}", rep.validation_errors, rep.duplicate_image_errors);
        assert!(!rep.is_publication_cleared);
        assert_eq!(rep.page_count, 29);
        assert!(rep.cover_present);
        assert_eq!(rep.cover_sha256.as_deref(), Some(expected_cover_sha.as_str()));
        assert!(rep.cover_thumbnail_data_uri.as_deref().unwrap().starts_with("data:image/png;base64,"));
        assert!(rep.cover_dimensions.is_some());
        assert_eq!(rep.matched_image_pages.len(), 28);
        assert_eq!(rep.missing_image_pages, vec![29]);

        let db_dir = tempfile::tempdir().unwrap();
        let db_path = db_dir.path().join("pg.db");
        let profile = db_dir.path().join("profile");
        fs::create_dir_all(&profile).unwrap();
        let imported_id = {
            let db = crate::db::Database::open(&db_path).unwrap();
            let store = BundleStagingStore::default();
            stage_bundle(&store, rep.bundle_token.clone(), staged.unwrap(), profile.clone()).unwrap();
            let imported = commit_staged_bundle(
                &db,
                &store,
                &profile,
                &rep.bundle_token,
                &rep.bundle_sha256,
                true,
                false,
                false,
                || Ok(()),
            )
            .unwrap();
            imported.book.id
        };

        // Reopen DB cleanly and verify ALL 29 texts, cover bytes, and ALL 28 page image bytes.
        let reopened = crate::db::Database::open(&db_path).unwrap();
        let book = reopened.get_book(&imported_id).unwrap();
        assert_eq!(book.pages.len(), 29);
        let (_, read_cov) = reopened.read_cover_image_bytes(&imported_id).unwrap().unwrap();
        assert_eq!(sha256_hex(&read_cov), expected_cover_sha);
        for (idx, pg) in book.pages.iter().enumerate() {
            let num = idx + 1;
            assert_eq!(pg.text, expected_texts[idx], "page {num} text mismatch after reopen");
            if let Some(exp_sha) = expected_page_shas.get(&num) {
                let (_, img_bytes) = reopened.read_page_image_bytes(&imported_id, &pg.id).unwrap().unwrap();
                assert_eq!(&sha256_hex(&img_bytes), exp_sha, "page {num} image SHA mismatch after reopen");
            } else {
                assert!(reopened.read_page_image_bytes(&imported_id, &pg.id).unwrap().is_none());
            }
        }

        // Confirm source archive bytes are completely unchanged.
        let after_sha = sha256_hex(&fs::read(&peter).unwrap());
        assert_eq!(after_sha, PINNED_PG14838_SHA256);
    }

    #[test]
    fn bundle_preserves_explicit_credits_metadata_and_detects_drift() {
        let dir = tempfile::tempdir().unwrap();
        let db_dir = tempfile::tempdir().unwrap();
        let db_path = db_dir.path().join("credits.db");
        let profile = db_dir.path().join("review");
        fs::create_dir_all(&profile).unwrap();
        let path = dir.path().join("page-manifest.json");
        let mut manifest = serde_json::json!({
            "title": "Synthetic source",
            "author": "Example author",
            "credits": "Historical source attribution; private review only.",
            "dedication": "For the reader.",
            "cover_alt": "A source illustration.",
            "pages": (1..=4).map(|n| serde_json::json!({"page":n,"text":format!("Page {n}.")})).collect::<Vec<_>>()
        });
        fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        let db = crate::db::Database::open(&db_path).unwrap();
        let store = BundleStagingStore::default();
        let (initial, staged) = inspect_content_bundle(&path, None, None).unwrap();
        assert!(initial.can_commit);
        assert_eq!(initial.credits, "Historical source attribution; private review only.");
        assert!(!initial.is_publication_cleared);
        stage_bundle(&store, initial.bundle_token.clone(), staged.unwrap(), profile.clone()).unwrap();
        manifest["credits"] = serde_json::json!("Corrected historical attribution.");
        fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        assert!(commit_staged_bundle(&db, &store, &profile, &initial.bundle_token, &initial.bundle_sha256, true, false, false, || Ok(())).is_err());
        let (fresh, staged) = inspect_content_bundle(&path, None, None).unwrap();
        assert_ne!(fresh.bundle_sha256, initial.bundle_sha256);
        stage_bundle(&store, fresh.bundle_token.clone(), staged.unwrap(), profile.clone()).unwrap();
        let id = commit_staged_bundle(&db, &store, &profile, &fresh.bundle_token, &fresh.bundle_sha256, true, false, false, || Ok(())).unwrap().book.id;
        drop(db);
        let reopened = crate::db::Database::open(&db_path).unwrap();
        let book = reopened.get_book(&id).unwrap().book;
        assert_eq!(book.credits, "Corrected historical attribution.");
        assert_eq!(book.dedication, "For the reader.");
        assert_eq!(book.cover_alt, "A source illustration.");
        manifest["credits"] = serde_json::json!("x".repeat(crate::models::CREDITS_MAX_CHARS + 1));
        fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        let (invalid, staged) = inspect_content_bundle(&path, None, None).unwrap();
        assert!(!invalid.can_commit && staged.is_none());
    }

    #[test]
    fn bundle_inspect_permit_survives_caller_cancellation_while_worker_owns_it() {
        let store = BundleStagingStore::default();
        let caller = std::sync::Arc::new(try_acquire_bundle_inspect(&store).unwrap());
        let worker = std::sync::Arc::clone(&caller);
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let task = std::thread::spawn(move || {
            done_rx.recv().unwrap();
            drop(worker);
        });
        drop(caller);
        assert!(try_acquire_bundle_inspect(&store).is_err());
        done_tx.send(()).unwrap();
        task.join().unwrap();
        assert!(try_acquire_bundle_inspect(&store).is_ok());
    }

    #[test]
    fn fail_first_102213_audit_defects() {
        let dir = tempfile::tempdir().unwrap();
        let db_dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("profile");
        fs::create_dir_all(&profile).unwrap();

        let mf_a = dir.path().join("page-manifest.json");
        let raw_a = r#"{"title":"One","author":"Alice","audience":"4-7","page_count":4,"pages":[{"page":1,"text":"P1."},{"page":2,"text":"P2."},{"page":3,"text":"P3."},{"page":4,"text":"P4."}]}"#;
        fs::write(&mf_a, raw_a).unwrap();
        let wav = b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00";
        fs::write(dir.path().join("01.wav"), wav).unwrap();

        let (rep_a, st_a) = inspect_content_bundle(&mf_a, None, None).unwrap();
        let mf_b_dir = tempfile::tempdir().unwrap();
        let raw_b = r#"{
  "title": "One",
  "author": "Alice",
  "audience": "4-7",
  "page_count": 4,
  "pages": [
    {"page": 1, "text": "P1."},
    {"page": 2, "text": "P2."},
    {"page": 3, "text": "P3."},
    {"page": 4, "text": "P4."}
  ]
}"#;
        let mf_b = mf_b_dir.path().join("page-manifest.json");
        fs::write(&mf_b, raw_b).unwrap();
        fs::write(mf_b_dir.path().join("01.wav"), wav).unwrap();
        let (rep_b, st_b) = inspect_content_bundle(&mf_b, None, None).unwrap();
        assert_ne!(rep_a.bundle_sha256, rep_b.bundle_sha256);

        let store = BundleStagingStore::default();
        stage_bundle(&store, rep_a.bundle_token.clone(), st_a.unwrap(), profile.clone()).unwrap();
        assert!(stage_bundle(&store, rep_b.bundle_token.clone(), st_b.unwrap(), profile.clone()).is_err());

        let db = crate::db::Database::open(&db_dir.path().join("ff.db")).unwrap();
        let imported = commit_staged_bundle(
            &db,
            &store,
            &profile,
            &rep_a.bundle_token,
            &rep_a.bundle_sha256,
            true,
            false,
            false,
            || Ok(()),
        )
        .unwrap();
        let st = db.list_page_narration_status(&imported.book.id).unwrap();
        let p1 = st.iter().find(|s| s.page_id == imported.pages[0].id).unwrap();
        assert!(p1.has_audio);
        assert_eq!(p1.freshness, "unverified");
        assert_eq!(p1.source_kind, "unverified");
    }
}