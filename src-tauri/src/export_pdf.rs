//! Real PDF 1.4 print-ready exporter (square 8×8, portrait 8.5×11, trade 6×9; zero network).
//! Uses `pdf-writer` with built-in Type 1 Helvetica fonts, `flate2` zlib
//! compression for RGB page/cover illustrations composited over warm white (`#fffdf8`),
//! physical-trim-based 300 DPI targeting, optional 0.125 in bleed (`BleedBox`/`TrimBox`),
//! actionable overflow rejection (no silent text truncation), and all 4 story page layouts.

use crate::db::Database;
use crate::models::{BookWithPages, Page, TRIM_PORTRAIT_85X11, TRIM_TRADE_6X9, age_band_label};
use crate::publication;
use crate::richtext::{Block, RunKind, parse_blocks};
use flate2::{Compression, write::ZlibEncoder};
use image::{GenericImageView, ImageReader};
use pdf_writer::{Content, Filter, Name, Pdf, Rect, Ref, Str};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{Cursor, Write};
use std::path::Path;

pub const MARGIN_PT: f32 = 54.0; // 0.75 in safe margin inside TrimBox
pub const BLEED_PT: f32 = 9.0; // 0.125 in standard print bleed
pub const TARGET_PRINT_DPI: f32 = 300.0;
pub const MIN_ACCEPTABLE_DPI: f32 = 150.0;
const MAX_PRINT_PIXEL_EDGE: u32 = 4200; // Covers 8.5×11 + bleed at 300 DPI without OOM

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct PdfExportOptions {
    #[serde(default)]
    pub include_bleed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PdfPreflightIssue {
    pub section: String,
    pub page_position: Option<i64>,
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PdfImageDpiInfo {
    pub section: String,
    pub page_position: Option<i64>,
    pub source_width_px: u32,
    pub source_height_px: u32,
    pub placed_width_px: u32,
    pub placed_height_px: u32,
    pub placed_width_in: f32,
    pub placed_height_in: f32,
    pub effective_dpi: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PdfPreflightReport {
    pub ok_to_export: bool,
    pub trim: String,
    pub trim_width_in: f32,
    pub trim_height_in: f32,
    pub include_bleed: bool,
    pub bleed_in: f32,
    pub safe_margin_in: f32,
    pub overflow_errors: Vec<PdfPreflightIssue>,
    pub warnings: Vec<PdfPreflightIssue>,
    pub images: Vec<PdfImageDpiInfo>,
}

impl PdfPreflightReport {
    pub fn summary_error(&self) -> String {
        if self.overflow_errors.is_empty() {
            return "PDF preflight failed.".to_string();
        }
        self.overflow_errors
            .iter()
            .map(|e| e.message.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn page_dims_for_trim(trim: &str) -> (f32, f32) {
    match trim {
        TRIM_PORTRAIT_85X11 => (612.0, 792.0), // 8.5 × 11 in
        TRIM_TRADE_6X9 => (432.0, 648.0),      // 6 × 9 in
        _ => (576.0, 576.0),                   // 8 × 8 in square
    }
}

#[derive(Clone, Copy)]
enum FontKey {
    Regular,
    Bold,
    Italic,
}

impl FontKey {
    fn pdf_name(self) -> &'static [u8] {
        match self {
            FontKey::Regular => b"F1",
            FontKey::Bold => b"F2",
            FontKey::Italic => b"F3",
        }
    }
}

fn parse_hex_rgb(hex: &str) -> (f32, f32, f32) {
    let bytes = hex.as_bytes();
    if bytes.len() == 7 && bytes[0] == b'#' {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&hex[1..3], 16),
            u8::from_str_radix(&hex[3..5], 16),
            u8::from_str_radix(&hex[5..7], 16),
        ) {
            return (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
        }
    }
    (0.55, 0.25, 0.11)
}

/// Map Unicode text to printable ASCII / WinAnsi-safe bytes for built-in Type 1 Helvetica.
fn win_ansi_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\u{2018}' | '\u{2019}' => out.push('\''),
            '\u{201C}' | '\u{201D}' => out.push('"'),
            '\u{2013}' | '\u{2014}' => out.push('-'),
            '\u{2026}' => out.push_str("..."),
            '\u{00A0}' => out.push(' '),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            c if (c as u32) <= 0xFF && !c.is_control() => out.push(c),
            _ => out.push('?'),
        }
    }
    out
}

/// Approximate width of a string in Helvetica at `size` points (average glyph ~0.52em).
fn approx_width(text: &str, size: f32, font: FontKey) -> f32 {
    let avg = match font {
        FontKey::Bold => 0.54,
        _ => 0.50,
    };
    text.chars()
        .map(|c| {
            let factor = match c {
                'i' | 'l' | '!' | '.' | ',' | ':' | ';' | '\'' | ' ' => 0.28,
                'm' | 'w' | 'M' | 'W' => 0.78,
                c if c.is_ascii_uppercase() => 0.64,
                _ => avg,
            };
            factor * size
        })
        .sum()
}

struct WordSpan {
    font: FontKey,
    text: String,
    width: f32,
}

fn wrap_runs(
    runs: &[crate::richtext::TextRun],
    font_size: f32,
    max_width: f32,
    heading: bool,
) -> Vec<Vec<WordSpan>> {
    let mut tokens: Vec<WordSpan> = Vec::new();
    for run in runs {
        let font = if heading {
            FontKey::Bold
        } else {
            match run.kind {
                RunKind::Plain => FontKey::Regular,
                RunKind::Bold => FontKey::Bold,
                RunKind::Italic => FontKey::Italic,
            }
        };
        let safe = win_ansi_text(&run.text);
        for word in safe.split_whitespace() {
            let w = approx_width(word, font_size, font);
            tokens.push(WordSpan {
                font,
                text: word.to_string(),
                width: w,
            });
        }
    }

    let space_w = approx_width(" ", font_size, FontKey::Regular);
    let mut lines: Vec<Vec<WordSpan>> = Vec::new();
    let mut current: Vec<WordSpan> = Vec::new();
    let mut cur_w = 0.0_f32;

    for tok in tokens {
        let needed = if current.is_empty() {
            tok.width
        } else {
            space_w + tok.width
        };
        if !current.is_empty() && cur_w + needed > max_width {
            lines.push(std::mem::take(&mut current));
            cur_w = tok.width;
            current.push(tok);
        } else {
            cur_w += needed;
            current.push(tok);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn draw_line(
    content: &mut Content,
    line: &[WordSpan],
    left_x: f32,
    max_w: f32,
    y: f32,
    font_size: f32,
    align: &str,
) {
    let space_w = approx_width(" ", font_size, FontKey::Regular);
    let total_w: f32 = line.iter().map(|w| w.width).sum::<f32>()
        + space_w * (line.len().saturating_sub(1) as f32);
    let mut x = match align {
        "center" => left_x + ((max_w - total_w) / 2.0).max(0.0),
        "right" => left_x + (max_w - total_w).max(0.0),
        _ => left_x,
    };

    for (idx, word) in line.iter().enumerate() {
        if idx > 0 {
            x += space_w;
        }
        content.begin_text();
        content.set_font(Name(word.font.pdf_name()), font_size);
        content.next_line(x, y);
        content.show(Str(word.text.as_bytes()));
        content.end_text();
        x += word.width;
    }
}

fn measure_blocks_height(blocks: &[Block], max_w: f32, base_size: f32) -> f32 {
    let mut h = 0.0_f32;
    for block in blocks {
        match block {
            Block::Heading(runs) => {
                let h_size = base_size + 5.0;
                let lines = wrap_runs(runs, h_size, max_w, true);
                h += lines.len() as f32 * (h_size * 1.35) + 8.0;
            }
            Block::Paragraph(runs) => {
                let lines = wrap_runs(runs, base_size, max_w, false);
                h += lines.len() as f32 * (base_size * 1.48) + base_size * 0.55;
            }
        }
    }
    h
}

fn check_lines_overflow(line_count: usize, mut y: f32, step: f32, min_y: f32) -> usize {
    let mut overflow = 0_usize;
    for _ in 0..line_count {
        if y < min_y {
            overflow += 1;
        } else {
            y -= step;
        }
    }
    overflow
}

fn count_blocks_overflow(
    blocks: &[Block],
    max_w: f32,
    mut y: f32,
    min_y: f32,
    base_size: f32,
) -> usize {
    let mut overflow = 0_usize;
    for block in blocks {
        match block {
            Block::Heading(runs) => {
                let h_size = base_size + 5.0;
                for _line in wrap_runs(runs, h_size, max_w, true) {
                    if y < min_y {
                        overflow += 1;
                    } else {
                        y -= h_size * 1.35;
                    }
                }
                y -= 8.0;
            }
            Block::Paragraph(runs) => {
                for _line in wrap_runs(runs, base_size, max_w, false) {
                    if y < min_y {
                        overflow += 1;
                    } else {
                        y -= base_size * 1.48;
                    }
                }
                y -= base_size * 0.55;
            }
        }
    }
    overflow
}

fn draw_blocks(
    content: &mut Content,
    blocks: &[Block],
    left_x: f32,
    max_w: f32,
    mut y: f32,
    min_y: f32,
    base_size: f32,
    align: &str,
) -> Result<(), usize> {
    let mut overflow = 0_usize;
    content.set_fill_rgb(0.17, 0.13, 0.09);
    for block in blocks {
        match block {
            Block::Heading(runs) => {
                let h_size = base_size + 5.0;
                for line in wrap_runs(runs, h_size, max_w, true) {
                    if y < min_y {
                        overflow += 1;
                    } else {
                        draw_line(content, &line, left_x, max_w, y, h_size, align);
                        y -= h_size * 1.35;
                    }
                }
                y -= 8.0;
            }
            Block::Paragraph(runs) => {
                for line in wrap_runs(runs, base_size, max_w, false) {
                    if y < min_y {
                        overflow += 1;
                    } else {
                        draw_line(content, &line, left_x, max_w, y, base_size, align);
                        y -= base_size * 1.48;
                    }
                }
                y -= base_size * 0.55;
            }
        }
    }
    if overflow > 0 {
        Err(overflow)
    } else {
        Ok(())
    }
}

fn read_image_dimensions(raw: &[u8]) -> Result<(u32, u32), String> {
    ImageReader::new(Cursor::new(raw))
        .with_guessed_format()
        .map_err(|e| format!("Could not read image header for PDF preflight: {e}"))?
        .into_dimensions()
        .map_err(|e| format!("Could not inspect image dimensions for PDF preflight: {e}"))
}

fn crop_rect_for_fit(
    src_w: u32,
    src_h: u32,
    fit: &str,
    target_w_pt: f32,
    target_h_pt: f32,
) -> (u32, u32, u32, u32) {
    let w = src_w.max(1);
    let h = src_h.max(1);
    if fit != "cover" || target_w_pt <= 0.0 || target_h_pt <= 0.0 {
        return (0, 0, w, h);
    }
    let target_ratio = target_w_pt / target_h_pt;
    let src_ratio = w as f32 / h as f32;
    if src_ratio > target_ratio {
        let crop_w = ((h as f32 * target_ratio).round() as u32).clamp(1, w);
        let x0 = (w - crop_w) / 2;
        (x0, 0, crop_w, h)
    } else {
        let crop_h = ((w as f32 / target_ratio).round() as u32).clamp(1, h);
        let y0 = (h - crop_h) / 2;
        (0, y0, w, crop_h)
    }
}

fn placed_box_and_dpi(
    section: &str,
    page_position: Option<i64>,
    src_w: u32,
    src_h: u32,
    fit: &str,
    box_w_pt: f32,
    box_h_pt: f32,
) -> (f32, f32, PdfImageDpiInfo) {
    let (_x0, _y0, crop_w, crop_h) = crop_rect_for_fit(src_w, src_h, fit, box_w_pt, box_h_pt);
    let (draw_w_pt, draw_h_pt) = if fit == "cover" && box_w_pt > 0.0 && box_h_pt > 0.0 {
        (box_w_pt, box_h_pt)
    } else {
        let scale = (box_w_pt / crop_w as f32).min(box_h_pt / crop_h as f32);
        (crop_w as f32 * scale, crop_h as f32 * scale)
    };
    let placed_width_in = (draw_w_pt / 72.0).max(0.001);
    let placed_height_in = (draw_h_pt / 72.0).max(0.001);
    let eff_w = crop_w as f32 / placed_width_in;
    let eff_h = crop_h as f32 / placed_height_in;
    let effective_dpi = eff_w.min(eff_h).floor().max(0.0) as u32;
    let info = PdfImageDpiInfo {
        section: section.to_string(),
        page_position,
        source_width_px: src_w,
        source_height_px: src_h,
        placed_width_px: crop_w,
        placed_height_px: crop_h,
        placed_width_in,
        placed_height_in,
        effective_dpi,
    };
    (draw_w_pt, draw_h_pt, info)
}

fn target_pixels_for_box(draw_w_pt: f32, draw_h_pt: f32) -> (u32, u32) {
    let target_w = ((draw_w_pt / 72.0) * TARGET_PRINT_DPI)
        .ceil()
        .clamp(1.0, MAX_PRINT_PIXEL_EDGE as f32) as u32;
    let target_h = ((draw_h_pt / 72.0) * TARGET_PRINT_DPI)
        .ceil()
        .clamp(1.0, MAX_PRINT_PIXEL_EDGE as f32) as u32;
    (target_w, target_h)
}

fn record_dpi_warning(warnings: &mut Vec<PdfPreflightIssue>, info: &PdfImageDpiInfo) {
    if info.effective_dpi < MIN_ACCEPTABLE_DPI as u32 {
        warnings.push(PdfPreflightIssue {
            section: info.section.clone(),
            page_position: info.page_position,
            code: "very_low_dpi".to_string(),
            message: format!(
                "{} artwork is {} DPI at {:.2}×{:.2} in (below {} DPI). Supply higher-resolution art or switch to Fit to avoid pixelation.",
                info.section,
                info.effective_dpi,
                info.placed_width_in,
                info.placed_height_in,
                MIN_ACCEPTABLE_DPI as u32
            ),
        });
    } else if info.effective_dpi < TARGET_PRINT_DPI as u32 {
        warnings.push(PdfPreflightIssue {
            section: info.section.clone(),
            page_position: info.page_position,
            code: "low_dpi".to_string(),
            message: format!(
                "{} artwork is {} DPI at {:.2}×{:.2} in (recommended: 300 DPI for crisp print).",
                info.section,
                info.effective_dpi,
                info.placed_width_in,
                info.placed_height_in
            ),
        });
    }
}

fn flate2_compress(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(data)
        .map_err(|e| format!("Could not compress image data for PDF: {e}"))?;
    encoder
        .finish()
        .map_err(|e| format!("Could not finish compressing image data for PDF: {e}"))
}

fn embed_image_xobject_for_box(
    pdf: &mut Pdf,
    alloc: &mut impl FnMut() -> Ref,
    raw: &[u8],
    fit: &str,
    box_w_pt: f32,
    box_h_pt: f32,
) -> Result<(Ref, f32, f32), String> {
    let img = image::load_from_memory(raw)
        .map_err(|e| format!("Could not decode image for PDF export: {e}"))?;
    let (src_w, src_h) = img.dimensions();
    let (x0, y0, cw, ch) = crop_rect_for_fit(src_w, src_h, fit, box_w_pt, box_h_pt);
    let cropped = if fit == "cover" && (cw != src_w || ch != src_h) {
        img.crop_imm(x0, y0, cw, ch)
    } else {
        img
    };
    let (draw_w_pt, draw_h_pt) = if fit == "cover" && box_w_pt > 0.0 && box_h_pt > 0.0 {
        (box_w_pt, box_h_pt)
    } else {
        let scale = (box_w_pt / cw as f32).min(box_h_pt / ch as f32);
        (cw as f32 * scale, ch as f32 * scale)
    };
    let (target_px_w, target_px_h) = target_pixels_for_box(draw_w_pt, draw_h_pt);
    // Downsample only when cropped source exceeds 300 DPI for the placed box (bounded by MAX_PRINT_PIXEL_EDGE).
    // Never upsample low-resolution artwork.
    let resized = if cw > target_px_w || ch > target_px_h {
        cropped.resize(target_px_w, target_px_h, image::imageops::FilterType::Triangle)
    } else {
        cropped
    };
    let rgba = resized.to_rgba8();
    let (rw, rh) = rgba.dimensions();
    let mut rgb = Vec::with_capacity((rw * rh * 3) as usize);
    // Composite alpha over warm cream #fffdf8 (255, 253, 248).
    for px in rgba.pixels() {
        let a = px[3] as u32;
        let inv = 255 - a;
        rgb.push(((px[0] as u32 * a + 255 * inv) / 255) as u8);
        rgb.push(((px[1] as u32 * a + 253 * inv) / 255) as u8);
        rgb.push(((px[2] as u32 * a + 248 * inv) / 255) as u8);
    }
    let zdata = flate2_compress(&rgb)?;
    let img_id = alloc();
    let mut img_stream = pdf.image_xobject(img_id, &zdata);
    img_stream
        .width(rw as i32)
        .height(rh as i32)
        .color_space()
        .device_rgb();
    img_stream
        .bits_per_component(8)
        .filter(Filter::FlateDecode);
    drop(img_stream);
    Ok((img_id, draw_w_pt, draw_h_pt))
}

fn apply_page_boxes(
    page_writer: &mut pdf_writer::writers::Page<'_>,
    trim_w: f32,
    trim_h: f32,
    bleed: f32,
) {
    let media_w = trim_w + bleed * 2.0;
    let media_h = trim_h + bleed * 2.0;
    page_writer.media_box(Rect::new(0.0, 0.0, media_w, media_h));
    if bleed > 0.0 {
        page_writer.bleed_box(Rect::new(0.0, 0.0, media_w, media_h));
        page_writer.trim_box(Rect::new(bleed, bleed, bleed + trim_w, bleed + trim_h));
    }
}

pub(crate) fn preflight_pdf(
    db: &Database,
    source: &BookWithPages,
    options: PdfExportOptions,
) -> Result<PdfPreflightReport, String> {
    let _ = publication::from_book(source)?;
    let (trim_w, trim_h) = page_dims_for_trim(&source.book.trim);
    let bleed = if options.include_bleed { BLEED_PT } else { 0.0 };
    let media_w = trim_w + bleed * 2.0;
    let media_h = trim_h + bleed * 2.0;
    let content_w = trim_w - MARGIN_PT * 2.0;

    let mut overflow_errors: Vec<PdfPreflightIssue> = Vec::new();
    let mut warnings: Vec<PdfPreflightIssue> = Vec::new();
    let mut images: Vec<PdfImageDpiInfo> = Vec::new();

    // Cover preflight
    {
        let text_max_w = content_w - 20.0;
        let cover_img = db.read_cover_image_bytes(&source.book.id)?;
        let mut y = if let Some((_mime, raw)) = cover_img {
            let (iw, ih) = read_image_dimensions(&raw)?;
            let box_w = text_max_w - 24.0;
            let box_h = (trim_h * 0.38).min(260.0);
            let (_draw_w, draw_h, info) =
                placed_box_and_dpi("Cover", None, iw, ih, "contain", box_w, box_h);
            record_dpi_warning(&mut warnings, &info);
            images.push(info);
            (bleed + trim_h - 66.0) - draw_h - 34.0
        } else {
            bleed + trim_h * 0.63
        };

        let has_cover_img = images.iter().any(|i| i.section == "Cover");
        let title_runs = vec![crate::richtext::TextRun {
            kind: RunKind::Bold,
            text: source.book.title.clone(),
        }];
        let title_size = if has_cover_img { 26.0 } else { 30.0 };
        let title_step = if has_cover_img { 32.0 } else { 38.0 };
        let title_lines = wrap_runs(&title_runs, title_size, text_max_w, true);
        let title_overflow =
            check_lines_overflow(title_lines.len(), y, title_step, bleed + 130.0);
        if title_overflow > 0 {
            overflow_errors.push(PdfPreflightIssue {
                section: "Cover".to_string(),
                page_position: None,
                code: "text_overflow".to_string(),
                message: format!(
                    "Cover title overflows the safe area by {title_overflow} line(s). Shorten the title or remove the cover image."
                ),
            });
        }
        y -= title_step * title_lines.len().saturating_sub(title_overflow) as f32 + 8.0;

        let by_runs = vec![crate::richtext::TextRun {
            kind: RunKind::Plain,
            text: format!("by {}", source.book.author),
        }];
        let by_lines = wrap_runs(&by_runs, 16.0, text_max_w, false);
        let by_overflow = check_lines_overflow(by_lines.len(), y, 22.0, bleed + 96.0);
        if by_overflow > 0 {
            overflow_errors.push(PdfPreflightIssue {
                section: "Cover".to_string(),
                page_position: None,
                code: "text_overflow".to_string(),
                message: format!(
                    "Cover author line overflows the safe area by {by_overflow} line(s). Shorten the title or author line."
                ),
            });
        }
    }

    // Dedication preflight
    if !source.book.dedication.trim().is_empty() {
        let runs = vec![crate::richtext::TextRun {
            kind: RunKind::Italic,
            text: source.book.dedication.trim().to_string(),
        }];
        let lines = wrap_runs(&runs, 16.0, content_w - 40.0, false);
        let overflow =
            check_lines_overflow(lines.len(), bleed + trim_h * 0.56, 24.0, bleed + 60.0);
        if overflow > 0 {
            overflow_errors.push(PdfPreflightIssue {
                section: "Dedication".to_string(),
                page_position: None,
                code: "text_overflow".to_string(),
                message: format!(
                    "Dedication overflows the print safe area by {overflow} line(s). Shorten the dedication text."
                ),
            });
        }
    }

    // Story pages preflight
    let mut ordered: Vec<&Page> = source.pages.iter().collect();
    ordered.sort_unstable_by_key(|p| p.position);
    let min_y = bleed + 60.0;

    for page in ordered {
        let section = format!("Page {}", page.position);
        let base_size = match page.font_size.as_str() {
            "sm" => 12.0,
            "lg" => 19.0,
            _ => 15.0,
        };
        let blocks = parse_blocks(&page.text);
        let page_img = if page.layout != "text-only" {
            db.read_page_image_bytes(&source.book.id, &page.id)?
        } else {
            None
        };

        match page.layout.as_str() {
            "side-by-side" => {
                if let Some((_mime, raw)) = page_img {
                    let (iw, ih) = read_image_dimensions(&raw)?;
                    let col_gap = 24.0_f32;
                    let img_col_w = (content_w - col_gap) * 0.48;
                    let text_col_w = content_w - col_gap - img_col_w;
                    let max_h = trim_h - MARGIN_PT * 2.0 - 40.0;
                    let (_dw, _dh, info) = placed_box_and_dpi(
                        &section,
                        Some(page.position),
                        iw,
                        ih,
                        &page.image_fit,
                        img_col_w,
                        max_h,
                    );
                    record_dpi_warning(&mut warnings, &info);
                    images.push(info);
                    let overflow = count_blocks_overflow(
                        &blocks,
                        text_col_w,
                        bleed + trim_h - MARGIN_PT - 12.0,
                        min_y,
                        base_size,
                    );
                    if overflow > 0 {
                        overflow_errors.push(PdfPreflightIssue {
                            section,
                            page_position: Some(page.position),
                            code: "text_overflow".to_string(),
                            message: format!(
                                "Page {} overflows by {overflow} line(s) in Side-by-Side layout. Shorten the text, use Small text, switch layout, or split across two pages.",
                                page.position
                            ),
                        });
                    }
                } else {
                    let overflow = count_blocks_overflow(
                        &blocks,
                        content_w,
                        bleed + trim_h - MARGIN_PT - 28.0,
                        min_y,
                        base_size,
                    );
                    if overflow > 0 {
                        overflow_errors.push(PdfPreflightIssue {
                            section,
                            page_position: Some(page.position),
                            code: "text_overflow".to_string(),
                            message: format!(
                                "Page {} overflows by {overflow} line(s). Shorten the text, use Small text, or split across two pages.",
                                page.position
                            ),
                        });
                    }
                }
            }
            "full-bleed" => {
                if let Some((_mime, raw)) = page_img {
                    let (iw, ih) = read_image_dimensions(&raw)?;
                    let (_dw, _dh, info) = placed_box_and_dpi(
                        &section,
                        Some(page.position),
                        iw,
                        ih,
                        "cover",
                        media_w,
                        media_h,
                    );
                    record_dpi_warning(&mut warnings, &info);
                    images.push(info);
                    let inner_w = content_w - 12.0;
                    let text_h = measure_blocks_height(&blocks, inner_w, base_size);
                    let card_y = bleed + 20.0;
                    let card_h = (text_h + 52.0).clamp(84.0, trim_h * 0.45);
                    let overflow = count_blocks_overflow(
                        &blocks,
                        inner_w,
                        card_y + card_h - 22.0,
                        card_y + 26.0,
                        base_size,
                    );
                    if overflow > 0 {
                        overflow_errors.push(PdfPreflightIssue {
                            section,
                            page_position: Some(page.position),
                            code: "text_overflow".to_string(),
                            message: format!(
                                "Page {} overflows its Full-Bleed caption card by {overflow} line(s). Shorten the text, use Small text, switch layout, or split across two pages.",
                                page.position
                            ),
                        });
                    }
                } else {
                    let overflow = count_blocks_overflow(
                        &blocks,
                        content_w,
                        bleed + trim_h - MARGIN_PT - 28.0,
                        min_y,
                        base_size,
                    );
                    if overflow > 0 {
                        overflow_errors.push(PdfPreflightIssue {
                            section,
                            page_position: Some(page.position),
                            code: "text_overflow".to_string(),
                            message: format!(
                                "Page {} overflows by {overflow} line(s). Shorten the text, use Small text, or split across two pages.",
                                page.position
                            ),
                        });
                    }
                }
            }
            "text-only" => {
                let overflow = count_blocks_overflow(
                    &blocks,
                    content_w,
                    bleed + trim_h - MARGIN_PT - 28.0,
                    min_y,
                    base_size,
                );
                if overflow > 0 {
                    overflow_errors.push(PdfPreflightIssue {
                        section,
                        page_position: Some(page.position),
                        code: "text_overflow".to_string(),
                        message: format!(
                            "Page {} overflows by {overflow} line(s). Shorten the text, use Small text, or split across two pages.",
                            page.position
                        ),
                    });
                }
            }
            _ => {
                // "art-top" (default)
                let mut y = bleed + trim_h - MARGIN_PT;
                if let Some((_mime, raw)) = page_img {
                    let (iw, ih) = read_image_dimensions(&raw)?;
                    let max_h = (trim_h * 0.43).min(280.0);
                    let (_dw, draw_h, info) = placed_box_and_dpi(
                        &section,
                        Some(page.position),
                        iw,
                        ih,
                        &page.image_fit,
                        content_w,
                        max_h,
                    );
                    record_dpi_warning(&mut warnings, &info);
                    images.push(info);
                    y = (y - draw_h) - 16.0;
                    if !page.caption.trim().is_empty() {
                        let cap_runs = vec![crate::richtext::TextRun {
                            kind: RunKind::Italic,
                            text: page.caption.trim().to_string(),
                        }];
                        let cap_lines = wrap_runs(&cap_runs, 11.0, content_w, false);
                        let cap_overflow =
                            check_lines_overflow(cap_lines.len(), y, 15.0, bleed + 72.0);
                        if cap_overflow > 0 {
                            overflow_errors.push(PdfPreflightIssue {
                                section: section.clone(),
                                page_position: Some(page.position),
                                code: "text_overflow".to_string(),
                                message: format!(
                                    "Page {} caption overflows the safe area by {cap_overflow} line(s). Shorten the caption.",
                                    page.position
                                ),
                            });
                        }
                        y -= 15.0 * cap_lines.len() as f32 + 8.0;
                    } else {
                        y -= 10.0;
                    }
                } else {
                    y -= 28.0;
                }
                let overflow = count_blocks_overflow(&blocks, content_w, y, min_y, base_size);
                if overflow > 0 {
                    overflow_errors.push(PdfPreflightIssue {
                        section,
                        page_position: Some(page.position),
                        code: "text_overflow".to_string(),
                        message: format!(
                            "Page {} overflows by {overflow} line(s) in Art Top layout. Shorten the text, use Small text, switch layout, or split across two pages.",
                            page.position
                        ),
                    });
                }
            }
        }
    }

    // Credits preflight
    if !source.book.credits.trim().is_empty() {
        let title_runs = vec![crate::richtext::TextRun {
            kind: RunKind::Bold,
            text: "Credits".to_string(),
        }];
        let title_lines = wrap_runs(&title_runs, 18.0, content_w - 40.0, true);
        let y = (bleed + trim_h * 0.58) - 28.0 * title_lines.len() as f32;
        let runs = vec![crate::richtext::TextRun {
            kind: RunKind::Plain,
            text: source.book.credits.trim().to_string(),
        }];
        let lines = wrap_runs(&runs, 13.0, content_w - 40.0, false);
        let overflow = check_lines_overflow(lines.len(), y, 19.0, bleed + 60.0);
        if overflow > 0 {
            overflow_errors.push(PdfPreflightIssue {
                section: "Credits".to_string(),
                page_position: None,
                code: "text_overflow".to_string(),
                message: format!(
                    "Credits overflow the print safe area by {overflow} line(s). Shorten the credits text."
                ),
            });
        }
    }

    let narrated_count = source
        .pages
        .iter()
        .filter(|p| p.audio_file.is_some())
        .count();
    if narrated_count > 0 {
        warnings.push(PdfPreflightIssue {
            section: "Book".to_string(),
            page_position: None,
            code: "static_pdf_audio_note".to_string(),
            message: format!(
                "{narrated_count} page(s) have narration audio. Print PDF is visual-only; export a .pagemaster backup to preserve audio."
            ),
        });
    }

    Ok(PdfPreflightReport {
        ok_to_export: overflow_errors.is_empty(),
        trim: source.book.trim.clone(),
        trim_width_in: trim_w / 72.0,
        trim_height_in: trim_h / 72.0,
        include_bleed: options.include_bleed,
        bleed_in: bleed / 72.0,
        safe_margin_in: MARGIN_PT / 72.0,
        overflow_errors,
        warnings,
        images,
    })
}

pub(crate) fn build_pdf(db: &Database, source: &BookWithPages) -> Result<Vec<u8>, String> {
    build_pdf_with_options(db, source, PdfExportOptions::default())
}

pub(crate) fn build_pdf_with_options(
    db: &Database,
    source: &BookWithPages,
    options: PdfExportOptions,
) -> Result<Vec<u8>, String> {
    let report = preflight_pdf(db, source, options)?;
    if !report.ok_to_export {
        return Err(report.summary_error());
    }

    let (trim_w, trim_h) = page_dims_for_trim(&source.book.trim);
    let bleed = if options.include_bleed { BLEED_PT } else { 0.0 };
    let media_w = trim_w + bleed * 2.0;
    let media_h = trim_h + bleed * 2.0;
    let safe_left = bleed + MARGIN_PT;
    let content_w = trim_w - MARGIN_PT * 2.0;
    let min_y = bleed + 60.0;

    let mut ordered: Vec<&Page> = source.pages.iter().collect();
    ordered.sort_unstable_by_key(|p| p.position);

    let mut pdf = Pdf::new();
    let mut next_id = 1_i32;
    let mut alloc = || {
        let r = Ref::new(next_id);
        next_id += 1;
        r
    };

    let catalog_id = alloc();
    let page_tree_id = alloc();
    let font_regular_id = alloc();
    let font_bold_id = alloc();
    let font_italic_id = alloc();

    let has_dedication = !source.book.dedication.trim().is_empty();
    let has_credits = !source.book.credits.trim().is_empty();
    let extra_pages = usize::from(has_dedication) + usize::from(has_credits);
    let mut page_ids = Vec::with_capacity(ordered.len() + 1 + extra_pages);
    for _ in 0..(ordered.len() + 1 + extra_pages) {
        page_ids.push(alloc());
    }
    let story_page_offset = 1 + usize::from(has_dedication);

    pdf.catalog(catalog_id).pages(page_tree_id);
    pdf.pages(page_tree_id)
        .kids(page_ids.iter().copied())
        .count(page_ids.len() as i32);

    pdf.type1_font(font_regular_id)
        .base_font(Name(b"Helvetica"));
    pdf.type1_font(font_bold_id)
        .base_font(Name(b"Helvetica-Bold"));
    pdf.type1_font(font_italic_id)
        .base_font(Name(b"Helvetica-Oblique"));

    // Cover page (Page 0)
    {
        let text_left_x = safe_left + 10.0;
        let text_max_w = content_w - 20.0;
        let cover_img_entry =
            if let Some((_mime, raw)) = db.read_cover_image_bytes(&source.book.id)? {
                let box_w = text_max_w - 24.0;
                let box_h = (trim_h * 0.38).min(260.0);
                Some(embed_image_xobject_for_box(
                    &mut pdf,
                    &mut alloc,
                    &raw,
                    "contain",
                    box_w,
                    box_h,
                )?)
            } else {
                None
            };

        let (cr, cg, cb) = parse_hex_rgb(&source.book.cover_color);
        let cover_content_id = alloc();
        let mut content = Content::new();

        // Warm cream background spans full MediaBox (including bleed if enabled).
        content.set_fill_rgb(0.98, 0.96, 0.92);
        content.rect(0.0, 0.0, media_w, media_h);
        content.fill_nonzero();

        // Cloth-bound accent spine bar & cover border inset inside TrimBox.
        content.set_fill_rgb(cr, cg, cb);
        content.rect(bleed + 28.0, bleed + 28.0, 14.0, trim_h - 56.0);
        content.fill_nonzero();
        content.set_stroke_rgb(cr, cg, cb);
        content.set_line_width(3.0);
        content.rect(bleed + 28.0, bleed + 28.0, trim_w - 56.0, trim_h - 56.0);
        content.stroke();

        let mut y = if let Some((_img_id, draw_w, draw_h)) = cover_img_entry {
            let x = text_left_x + (text_max_w - draw_w) / 2.0;
            let top_y = bleed + trim_h - 66.0;
            let bottom_y = top_y - draw_h;
            content.save_state();
            content.transform([draw_w, 0.0, 0.0, draw_h, x, bottom_y]);
            content.x_object(Name(b"Im1"));
            content.restore_state();
            bottom_y - 34.0
        } else {
            // Cloth accent header band when there is no cover image
            content.set_fill_rgb(cr, cg, cb);
            content.rect(
                safe_left + 16.0,
                bleed + trim_h - 132.0,
                content_w - 32.0,
                56.0,
            );
            content.fill_nonzero();
            bleed + trim_h * 0.63
        };

        content.set_fill_rgb(0.17, 0.13, 0.09);
        let title_runs = vec![crate::richtext::TextRun {
            kind: RunKind::Bold,
            text: source.book.title.clone(),
        }];
        let title_size = if cover_img_entry.is_some() { 26.0 } else { 30.0 };
        let title_step = if cover_img_entry.is_some() { 32.0 } else { 38.0 };
        for line in wrap_runs(&title_runs, title_size, text_max_w, true) {
            if y < bleed + 130.0 {
                return Err("Cover title overflows the print safe area.".to_string());
            }
            draw_line(&mut content, &line, text_left_x, text_max_w, y, title_size, "center");
            y -= title_step;
        }

        let byline = format!("by {}", source.book.author);
        let by_runs = vec![crate::richtext::TextRun {
            kind: RunKind::Plain,
            text: byline,
        }];
        y -= 8.0;
        for line in wrap_runs(&by_runs, 16.0, text_max_w, false) {
            if y < bleed + 96.0 {
                return Err("Cover author line overflows the print safe area.".to_string());
            }
            draw_line(&mut content, &line, text_left_x, text_max_w, y, 16.0, "center");
            y -= 22.0;
        }

        let age_runs = vec![crate::richtext::TextRun {
            kind: RunKind::Italic,
            text: age_band_label(&source.book.age_band),
        }];
        for line in wrap_runs(&age_runs, 13.0, text_max_w, false) {
            draw_line(
                &mut content,
                &line,
                text_left_x,
                text_max_w,
                bleed + 60.0,
                13.0,
                "center",
            );
        }

        let stream_bytes = content.finish();
        pdf.stream(cover_content_id, &stream_bytes);
        let mut page_writer = pdf.page(page_ids[0]);
        page_writer.parent(page_tree_id).contents(cover_content_id);
        apply_page_boxes(&mut page_writer, trim_w, trim_h, bleed);
        let mut res = page_writer.resources();
        {
            let mut fonts = res.fonts();
            fonts.pair(Name(b"F1"), font_regular_id);
            fonts.pair(Name(b"F2"), font_bold_id);
            fonts.pair(Name(b"F3"), font_italic_id);
        }
        if let Some((img_id, _, _)) = cover_img_entry {
            let mut xobjs = res.x_objects();
            xobjs.pair(Name(b"Im1"), img_id);
        }
    }

    // Optional Dedication page (author metadata only; never private reader notes).
    if has_dedication {
        let ded_content_id = alloc();
        let mut content = Content::new();
        content.set_fill_rgb(1.0, 0.992, 0.973);
        content.rect(0.0, 0.0, media_w, media_h);
        content.fill_nonzero();
        content.set_fill_rgb(0.24, 0.19, 0.14);
        let runs = vec![crate::richtext::TextRun {
            kind: RunKind::Italic,
            text: source.book.dedication.trim().to_string(),
        }];
        let mut y = bleed + trim_h * 0.56;
        for line in wrap_runs(&runs, 16.0, content_w - 40.0, false) {
            if y < min_y {
                return Err("Dedication overflows the print safe area.".to_string());
            }
            draw_line(&mut content, &line, safe_left + 20.0, content_w - 40.0, y, 16.0, "center");
            y -= 24.0;
        }
        let stream_bytes = content.finish();
        pdf.stream(ded_content_id, &stream_bytes);
        let mut page_writer = pdf.page(page_ids[1]);
        page_writer.parent(page_tree_id).contents(ded_content_id);
        apply_page_boxes(&mut page_writer, trim_w, trim_h, bleed);
        let mut res = page_writer.resources();
        let mut fonts = res.fonts();
        fonts.pair(Name(b"F1"), font_regular_id);
        fonts.pair(Name(b"F2"), font_bold_id);
        fonts.pair(Name(b"F3"), font_italic_id);
    }

    // Story pages
    for (idx, page) in ordered.iter().enumerate() {
        let img_entry = if page.layout != "text-only" {
            if let Some((_mime, raw)) = db.read_page_image_bytes(&source.book.id, &page.id)? {
                let (fit, tw, th) = match page.layout.as_str() {
                    "side-by-side" => (
                        page.image_fit.as_str(),
                        (content_w - 24.0) * 0.48,
                        trim_h - MARGIN_PT * 2.0 - 40.0,
                    ),
                    "full-bleed" => ("cover", media_w, media_h),
                    _ => (page.image_fit.as_str(), content_w, (trim_h * 0.43).min(280.0)),
                };
                Some(embed_image_xobject_for_box(
                    &mut pdf,
                    &mut alloc,
                    &raw,
                    fit,
                    tw,
                    th,
                )?)
            } else {
                None
            }
        } else {
            None
        };

        let content_id = alloc();
        let mut content = Content::new();
        content.set_fill_rgb(1.0, 0.992, 0.973);
        content.rect(0.0, 0.0, media_w, media_h);
        content.fill_nonzero();

        let base_size = match page.font_size.as_str() {
            "sm" => 12.0,
            "lg" => 19.0,
            _ => 15.0,
        };
        let blocks = parse_blocks(&page.text);
        let mut rendered_xobject = false;

        match page.layout.as_str() {
            "side-by-side" => {
                if let Some((_img_id, draw_w, draw_h)) = img_entry {
                    let col_gap = 24.0_f32;
                    let img_col_w = (content_w - col_gap) * 0.48;
                    let text_col_w = content_w - col_gap - img_col_w;
                    let text_left_x = safe_left + img_col_w + col_gap;

                    let img_x = safe_left + (img_col_w - draw_w) / 2.0;
                    let top_y = bleed + trim_h - MARGIN_PT - 12.0;
                    let bottom_y = top_y - draw_h;

                    content.save_state();
                    content.transform([draw_w, 0.0, 0.0, draw_h, img_x, bottom_y]);
                    content.x_object(Name(b"Im1"));
                    content.restore_state();
                    rendered_xobject = true;

                    draw_blocks(
                        &mut content,
                        &blocks,
                        text_left_x,
                        text_col_w,
                        bleed + trim_h - MARGIN_PT - 12.0,
                        min_y,
                        base_size,
                        &page.text_align,
                    )
                    .map_err(|n| {
                        format!("Page {} overflows by {n} line(s) in Side-by-Side layout.", page.position)
                    })?;
                } else {
                    draw_blocks(
                        &mut content,
                        &blocks,
                        safe_left,
                        content_w,
                        bleed + trim_h - MARGIN_PT - 28.0,
                        min_y,
                        base_size,
                        &page.text_align,
                    )
                    .map_err(|n| format!("Page {} overflows by {n} line(s).", page.position))?;
                }
            }
            "full-bleed" => {
                if let Some((_img_id, draw_w, draw_h)) = img_entry {
                    // Full-bleed illustration covers the entire MediaBox (including bleed zone).
                    let img_x = (media_w - draw_w) / 2.0;
                    let img_y = (media_h - draw_h) / 2.0;

                    content.save_state();
                    content.rect(0.0, 0.0, media_w, media_h);
                    content.clip_nonzero();
                    content.end_path();
                    content.transform([draw_w, 0.0, 0.0, draw_h, img_x, img_y]);
                    content.x_object(Name(b"Im1"));
                    content.restore_state();
                    rendered_xobject = true;

                    let card_x = safe_left - 8.0;
                    let card_w = content_w + 16.0;
                    let inner_left_x = safe_left + 6.0;
                    let inner_w = content_w - 12.0;
                    let text_h = measure_blocks_height(&blocks, inner_w, base_size);
                    let card_y = bleed + 20.0_f32;
                    let card_h = (text_h + 52.0).clamp(84.0, trim_h * 0.45);

                    content.set_fill_rgb(1.0, 0.992, 0.973);
                    content.rect(card_x, card_y, card_w, card_h);
                    content.fill_nonzero();
                    content.set_stroke_rgb(0.84, 0.78, 0.70);
                    content.set_line_width(1.0);
                    content.rect(card_x, card_y, card_w, card_h);
                    content.stroke();

                    draw_blocks(
                        &mut content,
                        &blocks,
                        inner_left_x,
                        inner_w,
                        card_y + card_h - 22.0,
                        card_y + 26.0,
                        base_size,
                        &page.text_align,
                    )
                    .map_err(|n| {
                        format!("Page {} overflows its Full-Bleed caption card by {n} line(s).", page.position)
                    })?;
                } else {
                    draw_blocks(
                        &mut content,
                        &blocks,
                        safe_left,
                        content_w,
                        bleed + trim_h - MARGIN_PT - 28.0,
                        min_y,
                        base_size,
                        &page.text_align,
                    )
                    .map_err(|n| format!("Page {} overflows by {n} line(s).", page.position))?;
                }
            }
            "text-only" => {
                draw_blocks(
                    &mut content,
                    &blocks,
                    safe_left,
                    content_w,
                    bleed + trim_h - MARGIN_PT - 28.0,
                    min_y,
                    base_size,
                    &page.text_align,
                )
                .map_err(|n| format!("Page {} overflows by {n} line(s).", page.position))?;
            }
            _ => {
                // "art-top" (default)
                let mut y = bleed + trim_h - MARGIN_PT;
                if let Some((_img_id, draw_w, draw_h)) = img_entry {
                    let x = safe_left + (content_w - draw_w) / 2.0;
                    let bottom_y = y - draw_h;
                    content.save_state();
                    content.transform([draw_w, 0.0, 0.0, draw_h, x, bottom_y]);
                    content.x_object(Name(b"Im1"));
                    content.restore_state();
                    rendered_xobject = true;
                    y = bottom_y - 16.0;
                    if !page.caption.trim().is_empty() {
                        content.set_fill_rgb(0.36, 0.31, 0.25);
                        let cap_runs = vec![crate::richtext::TextRun {
                            kind: RunKind::Italic,
                            text: page.caption.trim().to_string(),
                        }];
                        for line in wrap_runs(&cap_runs, 11.0, content_w, false) {
                            if y < bleed + 72.0 {
                                return Err(format!(
                                    "Page {} caption overflows the print safe area.",
                                    page.position
                                ));
                            }
                            draw_line(&mut content, &line, safe_left, content_w, y, 11.0, "center");
                            y -= 15.0;
                        }
                        y -= 8.0;
                    } else {
                        y -= 10.0;
                    }
                } else {
                    y -= 28.0;
                }
                draw_blocks(
                    &mut content,
                    &blocks,
                    safe_left,
                    content_w,
                    y,
                    min_y,
                    base_size,
                    &page.text_align,
                )
                .map_err(|n| {
                    format!("Page {} overflows by {n} line(s) in Art Top layout.", page.position)
                })?;
            }
        }

        // Page number footer inside TrimBox
        content.set_fill_rgb(0.42, 0.37, 0.31);
        let footer = vec![WordSpan {
            font: FontKey::Regular,
            text: format!("{}", page.position),
            width: approx_width(&format!("{}", page.position), 11.0, FontKey::Regular),
        }];
        draw_line(
            &mut content,
            &footer,
            safe_left,
            content_w,
            bleed + 30.0,
            11.0,
            "center",
        );

        let stream_bytes = content.finish();
        pdf.stream(content_id, &stream_bytes);

        let mut page_writer = pdf.page(page_ids[idx + story_page_offset]);
        page_writer.parent(page_tree_id).contents(content_id);
        apply_page_boxes(&mut page_writer, trim_w, trim_h, bleed);
        let mut res = page_writer.resources();
        {
            let mut fonts = res.fonts();
            fonts.pair(Name(b"F1"), font_regular_id);
            fonts.pair(Name(b"F2"), font_bold_id);
            fonts.pair(Name(b"F3"), font_italic_id);
        }
        if rendered_xobject {
            if let Some((img_id, _, _)) = img_entry {
                let mut xobjs = res.x_objects();
                xobjs.pair(Name(b"Im1"), img_id);
            }
        }
    }

    // Optional Credits page (author metadata only; never private reader notes).
    if has_credits {
        let cred_content_id = alloc();
        let mut content = Content::new();
        content.set_fill_rgb(1.0, 0.992, 0.973);
        content.rect(0.0, 0.0, media_w, media_h);
        content.fill_nonzero();
        content.set_fill_rgb(0.17, 0.13, 0.09);
        let title_runs = vec![crate::richtext::TextRun {
            kind: RunKind::Bold,
            text: "Credits".to_string(),
        }];
        let mut y = bleed + trim_h * 0.58;
        for line in wrap_runs(&title_runs, 18.0, content_w - 40.0, true) {
            draw_line(&mut content, &line, safe_left + 20.0, content_w - 40.0, y, 18.0, "center");
            y -= 28.0;
        }
        let runs = vec![crate::richtext::TextRun {
            kind: RunKind::Plain,
            text: source.book.credits.trim().to_string(),
        }];
        for line in wrap_runs(&runs, 13.0, content_w - 40.0, false) {
            if y < min_y {
                return Err("Credits overflow the print safe area.".to_string());
            }
            draw_line(&mut content, &line, safe_left + 20.0, content_w - 40.0, y, 13.0, "center");
            y -= 19.0;
        }
        let stream_bytes = content.finish();
        pdf.stream(cred_content_id, &stream_bytes);
        let mut page_writer = pdf.page(*page_ids.last().unwrap());
        page_writer.parent(page_tree_id).contents(cred_content_id);
        apply_page_boxes(&mut page_writer, trim_w, trim_h, bleed);
        let mut res = page_writer.resources();
        let mut fonts = res.fonts();
        fonts.pair(Name(b"F1"), font_regular_id);
        fonts.pair(Name(b"F2"), font_bold_id);
        fonts.pair(Name(b"F3"), font_italic_id);
    }

    Ok(pdf.finish())
}

#[allow(dead_code)]
pub(crate) fn save_pdf_to_path(
    db: &Database,
    source: &BookWithPages,
    path: &Path,
) -> Result<(), String> {
    save_pdf_to_path_with_options(db, source, path, PdfExportOptions::default())
}

pub(crate) fn save_pdf_to_path_with_options(
    db: &Database,
    source: &BookWithPages,
    path: &Path,
    options: PdfExportOptions,
) -> Result<(), String> {
    let bytes = build_pdf_with_options(db, source, options)?;
    let parent = path
        .parent()
        .ok_or_else(|| "Choose a valid folder to save the PDF.".to_string())?;
    let tmp = parent.join(format!(".pagemaster-tmp-{}.pdf", uuid::Uuid::new_v4()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| format!("Could not create PDF file: {e}"))?;
    let res = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = res {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Could not write PDF file: {e}"));
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Could not save PDF file: {e}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{self, Database};
    use crate::models::{NewBookInput, PAGE_LAYOUTS, SavePageInput, UpdateBookInput};

    fn tiny_png() -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(16, 16, image::Rgba([200, 90, 60, 255]));
        let mut cursor = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cursor, image::ImageFormat::Png)
            .unwrap();
        cursor.into_inner()
    }

    #[test]
    fn builds_valid_pdf_with_cover_art_all_four_layouts_and_flate2_compression() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();
        let input = NewBookInput {
            title: "Moon Boat".into(),
            author: "Jordan".into(),
            age_band: "4-7".into(),
            page_count: 4,
            trim: crate::models::TRIM_SQUARE_8X8.into(),
        };
        let book = db.create_book(&input).unwrap();
        db.update_book(&UpdateBookInput {
            id: book.book.id.clone(),
            title: "Moon Boat".into(),
            author: "Jordan".into(),
            age_band: "4-7".into(),
            trim: crate::models::TRIM_SQUARE_8X8.into(),
            cover_color: "#2a5c4f".into(),
            cover_alt: "A boat on calm water".into(),
            dedication: "".into(),
            credits: "".into(),
        })
        .unwrap();

        let img_path = dir.path().join("art.png");
        fs::write(&img_path, tiny_png()).unwrap();
        db.set_cover_image(&book.book.id, &img_path).unwrap();

        for (i, p) in book.pages.iter().enumerate() {
            db.save_page(&SavePageInput {
                id: book.book.id.clone(),
                page_id: p.id.clone(),
                original_text: p.text.clone(),
                text: format!("# Chapter {}\nThe **moon** drifted *quietly*.", p.position),
                text_align: "center".into(),
                font_size: "md".into(),
                layout: PAGE_LAYOUTS[i].into(),
                image_alt: "Red square".into(),
                caption: "".into(),
                image_fit: if i == 0 { "cover" } else { "contain" }.into(),
            })
            .unwrap();
            db.set_page_image(&book.book.id, &p.id, &img_path).unwrap();
        }

        let full = db.get_book(&book.book.id).unwrap();
        let bytes = build_pdf(&db, &full).unwrap();
        assert!(bytes.starts_with(b"%PDF-"));
        assert!(bytes.ends_with(b"%%EOF\n") || bytes.windows(5).any(|w| w == b"%%EOF"));
        assert!(bytes.len() > 1000);
        // Verify real flate2 default compression was used (standard 0x78 0x9C zlib header
        // for compressed Image XObjects, not raw stored blocks 0x78 0x01).
        assert!(bytes.windows(2).any(|w| w == [0x78, 0x9C]));
    }

    #[test]
    fn emits_exact_mediabox_for_portrait_and_trade_trims() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();
        let img_path = dir.path().join("wide.png");
        let wide = image::RgbaImage::from_pixel(40, 20, image::Rgba([30, 120, 200, 255]));
        let mut cursor = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(wide)
            .write_to(&mut cursor, image::ImageFormat::Png)
            .unwrap();
        fs::write(&img_path, cursor.into_inner()).unwrap();

        let portrait = db
            .create_book(&NewBookInput {
                title: "Portrait Story".into(),
                author: "Jordan".into(),
                age_band: "4-7".into(),
                page_count: 4,
                trim: crate::models::TRIM_PORTRAIT_85X11.into(),
            })
            .unwrap();
        for (i, p) in portrait.pages.iter().enumerate() {
            db.save_page(&SavePageInput {
                id: portrait.book.id.clone(),
                page_id: p.id.clone(),
                original_text: String::new(),
                text: format!("Portrait page {}.", i + 1),
                text_align: "left".into(),
                font_size: "md".into(),
                layout: "art-top".into(),
                image_alt: "Blue wide".into(),
                caption: "".into(),
                image_fit: "cover".into(),
            })
            .unwrap();
        }
        db.set_page_image(&portrait.book.id, &portrait.pages[0].id, &img_path)
            .unwrap();
        let portrait_pdf = build_pdf(&db, &db.get_book(&portrait.book.id).unwrap()).unwrap();
        let portrait_str = String::from_utf8_lossy(&portrait_pdf);
        assert!(portrait_str.contains("/MediaBox [0 0 612 792]"));

        let trade = db
            .create_book(&NewBookInput {
                title: "Trade Story".into(),
                author: "Jordan".into(),
                age_band: "8-12".into(),
                page_count: 4,
                trim: crate::models::TRIM_TRADE_6X9.into(),
            })
            .unwrap();
        for (i, p) in trade.pages.iter().enumerate() {
            db.save_page(&SavePageInput {
                id: trade.book.id.clone(),
                page_id: p.id.clone(),
                original_text: String::new(),
                text: format!("Trade page {}.", i + 1),
                text_align: "left".into(),
                font_size: "md".into(),
                layout: "text-only".into(),
                image_alt: String::new(),
                caption: String::new(),
                image_fit: "contain".into(),
            })
            .unwrap();
        }
        let trade_pdf = build_pdf(&db, &db.get_book(&trade.book.id).unwrap()).unwrap();
        let trade_str = String::from_utf8_lossy(&trade_pdf);
        assert!(trade_str.contains("/MediaBox [0 0 432 648]"));
    }

    #[test]
    fn formats_catalog_and_adult_age_bands_without_ages_adult() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();

        let kids = db
            .create_book(&NewBookInput {
                title: "Parade Fixture".into(),
                author: "Jordan".into(),
                age_band: "7-9".into(),
                page_count: 4,
                trim: crate::models::TRIM_SQUARE_8X8.into(),
            })
            .unwrap();
        for p in &kids.pages {
            db.save_page_text(&kids.book.id, &p.id, &p.text, &format!("Page {} text.", p.position))
                .unwrap();
        }
        let kids_pdf = build_pdf(&db, &db.get_book(&kids.book.id).unwrap()).unwrap();
        let kids_str = String::from_utf8_lossy(&kids_pdf);
        assert!(kids_str.contains("(Ages)"));
        assert!(kids_str.contains("(7-9)"));

        let adult = db
            .create_book(&NewBookInput {
                title: "Context Fixture".into(),
                author: "Jordan".into(),
                age_band: "Adult".into(),
                page_count: 4,
                trim: crate::models::TRIM_TRADE_6X9.into(),
            })
            .unwrap();
        for p in &adult.pages {
            db.save_page_text(
                &adult.book.id,
                &p.id,
                &p.text,
                &format!("Page {} text.", p.position),
            )
            .unwrap();
        }
        let adult_pdf = build_pdf(&db, &db.get_book(&adult.book.id).unwrap()).unwrap();
        let adult_str = String::from_utf8_lossy(&adult_pdf);
        assert!(adult_str.contains("(Adult)"));
        assert!(!adult_str.contains("(Ages)"));
    }

    #[test]
    fn renders_dedication_credits_and_caption_without_private_reader_notes() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();
        let book = db
            .create_book(&NewBookInput {
                title: "Gift PDF".into(),
                author: "Jordan".into(),
                age_band: "4-7".into(),
                page_count: 4,
                trim: crate::models::TRIM_SQUARE_8X8.into(),
            })
            .unwrap();
        db.update_book(&UpdateBookInput {
            id: book.book.id.clone(),
            title: "Gift PDF".into(),
            author: "Jordan".into(),
            age_band: "4-7".into(),
            trim: crate::models::TRIM_SQUARE_8X8.into(),
            cover_color: "#2a5c4f".into(),
            cover_alt: "".into(),
            dedication: "For Grandpa".into(),
            credits: "ArtByJordan".into(),
        })
        .unwrap();
        let img_path = dir.path().join("art.png");
        fs::write(&img_path, tiny_png()).unwrap();
        for (i, p) in book.pages.iter().enumerate() {
            db.save_page(&SavePageInput {
                id: book.book.id.clone(),
                page_id: p.id.clone(),
                original_text: p.text.clone(),
                text: format!("Page {} text.", p.position),
                text_align: "left".into(),
                font_size: "md".into(),
                layout: "art-top".into(),
                image_alt: "AltOnlyToken".into(),
                caption: if i == 0 { "CaptionToken".into() } else { "".into() },
                image_fit: "contain".into(),
            })
            .unwrap();
            db.set_page_image(&book.book.id, &p.id, &img_path).unwrap();
        }
        db.save_reader_state(&book.book.id, "cover", "SECRET_PRIVATE_NOTE", "[]")
            .unwrap();

        let pdf_bytes = build_pdf(&db, &db.get_book(&book.book.id).unwrap()).unwrap();
        let pdf_str = String::from_utf8_lossy(&pdf_bytes);
        assert!(pdf_str.contains("/Count 7")); // cover + dedication + 4 story + credits
        assert!(pdf_str.contains("(Grandpa)"));
        assert!(pdf_str.contains("(ArtByJordan)"));
        assert!(pdf_str.contains("(CaptionToken)"));
        assert!(!pdf_str.contains("AltOnlyToken"));
        assert!(!pdf_str.contains("SECRET_PRIVATE_NOTE"));
    }

    #[test]
    fn rejects_overflowing_story_dedication_or_credits_instead_of_truncating() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();
        let book = db
            .create_book(&NewBookInput {
                title: "Overflow Check".into(),
                author: "Jordan".into(),
                age_band: "4-7".into(),
                page_count: 4,
                trim: crate::models::TRIM_SQUARE_8X8.into(),
            })
            .unwrap();
        let img_path = dir.path().join("art.png");
        fs::write(&img_path, tiny_png()).unwrap();

        let very_long = "Once upon a time in a quiet green valley there lived a gentle lantern keeper. "
            .repeat(24);
        for (i, p) in book.pages.iter().enumerate() {
            db.save_page(&SavePageInput {
                id: book.book.id.clone(),
                page_id: p.id.clone(),
                original_text: p.text.clone(),
                text: match i {
                    0 | 1 => very_long.clone(),
                    _ => format!("Short page {}.", p.position),
                },
                text_align: "left".into(),
                font_size: if i <= 1 { "lg" } else { "md" }.into(),
                layout: if i == 1 { "full-bleed" } else { "art-top" }.into(),
                image_alt: "Square".into(),
                caption: String::new(),
                image_fit: "contain".into(),
            })
            .unwrap();
            db.set_page_image(&book.book.id, &p.id, &img_path).unwrap();
        }
        // Long dedication (within 400-char cap? use 390 chars on small font/narrow? keep valid metadata,
        // verify story overflow on Page 1 & Page 2 + dedication/credits length validation limits separately).
        let loaded = db.get_book(&book.book.id).unwrap();
        let report = preflight_pdf(&db, &loaded, PdfExportOptions::default()).unwrap();
        assert!(!report.ok_to_export);
        assert!(
            report.overflow_errors.iter().any(|e| e.section == "Page 1"),
            "expected Page 1 overflow, got: {:?}",
            report.overflow_errors
        );
        assert!(
            report.overflow_errors.iter().any(|e| e.section == "Page 2"),
            "expected Page 2 overflow, got: {:?}",
            report.overflow_errors
        );
        let err = build_pdf(&db, &loaded).unwrap_err();
        assert!(err.contains("Page 1") && err.contains("Page 2"), "unexpected error: {err}");

        // Valid-length dedication & credits that still overflow Trade 6×9 safe area.
        let mut ded_book = loaded.clone();
        ded_book.book.trim = crate::models::TRIM_TRADE_6X9.into();
        for p in &mut ded_book.pages {
            p.text = format!("Short page {}.", p.position);
        }
        ded_book.book.dedication = "MMMMMMMMMM ".repeat(35).trim_end().to_string(); // 384 chars (<= 400 cap)
        let ded_report = preflight_pdf(&db, &ded_book, PdfExportOptions::default()).unwrap();
        assert!(!ded_report.ok_to_export);
        assert!(ded_report.overflow_errors.iter().any(|e| e.section == "Dedication"));
        assert!(build_pdf(&db, &ded_book).is_err());

        let mut cred_book = loaded;
        cred_book.book.trim = crate::models::TRIM_TRADE_6X9.into();
        for p in &mut cred_book.pages {
            p.text = format!("Short page {}.", p.position);
        }
        cred_book.book.dedication = String::new();
        cred_book.book.credits = "MMMMMMMMMM ".repeat(54).trim_end().to_string(); // 593 chars (<= 600 cap)
        let cred_report = preflight_pdf(&db, &cred_book, PdfExportOptions::default()).unwrap();
        assert!(!cred_report.ok_to_export);
        assert!(cred_report.overflow_errors.iter().any(|e| e.section == "Credits"));
        assert!(build_pdf(&db, &cred_book).is_err());
    }

    #[test]
    fn computes_effective_dpi_from_cropped_pixels_and_physical_trim_without_1200px_cap() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();
        let book = db
            .create_book(&NewBookInput {
                title: "DPI Check".into(),
                author: "Jordan".into(),
                age_band: "4-7".into(),
                page_count: 4,
                trim: crate::models::TRIM_SQUARE_8X8.into(),
            })
            .unwrap();

        let hi_path = dir.path().join("hi_2400.png");
        let hi_img = image::RgbaImage::from_pixel(2400, 2400, image::Rgba([40, 110, 160, 255]));
        hi_img.save(&hi_path).unwrap();

        let wide_path = dir.path().join("wide_3000x1000.png");
        let wide_img = image::RgbaImage::from_pixel(3000, 1000, image::Rgba([160, 80, 40, 255]));
        wide_img.save(&wide_path).unwrap();

        for p in &book.pages {
            db.save_page(&SavePageInput {
                id: book.book.id.clone(),
                page_id: p.id.clone(),
                original_text: p.text.clone(),
                text: format!("Page {}.", p.position),
                text_align: "left".into(),
                font_size: "md".into(),
                layout: "full-bleed".into(),
                image_alt: "Test art".into(),
                caption: String::new(),
                image_fit: "cover".into(),
            })
            .unwrap();
        }
        db.set_page_image(&book.book.id, &book.pages[0].id, &hi_path)
            .unwrap();
        db.set_page_image(&book.book.id, &book.pages[1].id, &wide_path)
            .unwrap();

        let full = db.get_book(&book.book.id).unwrap();

        // Without bleed on 8×8: 2400×2400 = 300 DPI; cropped 3000×1000 -> 1000×1000 = 125 DPI.
        let report_no_bleed = preflight_pdf(&db, &full, PdfExportOptions { include_bleed: false }).unwrap();
        assert!(report_no_bleed.ok_to_export);
        let p1_dpi = report_no_bleed.images.iter().find(|i| i.section == "Page 1").unwrap();
        assert_eq!(p1_dpi.placed_width_px, 2400);
        assert_eq!(p1_dpi.placed_height_px, 2400);
        assert_eq!(p1_dpi.effective_dpi, 300);
        assert!(!report_no_bleed.warnings.iter().any(|w| w.section == "Page 1"));

        let p2_dpi = report_no_bleed.images.iter().find(|i| i.section == "Page 2").unwrap();
        assert_eq!(p2_dpi.placed_width_px, 1000);
        assert_eq!(p2_dpi.placed_height_px, 1000);
        assert_eq!(p2_dpi.effective_dpi, 125);
        assert!(report_no_bleed
            .warnings
            .iter()
            .any(|w| w.section == "Page 2" && w.code == "very_low_dpi"));

        // With 0.125 in bleed on 8×8 (8.25×8.25 in): 2400 / 8.25 = 290 DPI -> low_dpi warning.
        let report_bleed = preflight_pdf(&db, &full, PdfExportOptions { include_bleed: true }).unwrap();
        let p1_bleed = report_bleed.images.iter().find(|i| i.section == "Page 1").unwrap();
        assert_eq!(p1_bleed.effective_dpi, 290);
        assert!(report_bleed
            .warnings
            .iter()
            .any(|w| w.section == "Page 1" && w.code == "low_dpi"));

        // Confirm the built PDF preserves full 2400×2400 pixels (no 1200 px cap).
        let pdf_bytes = build_pdf_with_options(&db, &full, PdfExportOptions { include_bleed: false }).unwrap();
        let pdf_str = String::from_utf8_lossy(&pdf_bytes);
        assert!(pdf_str.contains("/Width 2400"), "expected embedded /Width 2400");
        assert!(pdf_str.contains("/Height 2400"), "expected embedded /Height 2400");
    }

    #[test]
    fn emits_exact_mediabox_bleedbox_and_trimbox_when_bleed_enabled() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();
        let book = db
            .create_book(&NewBookInput {
                title: "Bleed Boxes".into(),
                author: "Jordan".into(),
                age_band: "4-7".into(),
                page_count: 4,
                trim: crate::models::TRIM_SQUARE_8X8.into(),
            })
            .unwrap();
        for p in &book.pages {
            db.save_page_text(&book.book.id, &p.id, &p.text, &format!("Page {}.", p.position))
                .unwrap();
        }
        let full = db.get_book(&book.book.id).unwrap();

        let with_bleed = build_pdf_with_options(&db, &full, PdfExportOptions { include_bleed: true }).unwrap();
        let bleed_str = String::from_utf8_lossy(&with_bleed);
        assert!(bleed_str.contains("/MediaBox [0 0 594 594]"));
        assert!(bleed_str.contains("/BleedBox [0 0 594 594]"));
        assert!(bleed_str.contains("/TrimBox [9 9 585 585]"));

        let no_bleed = build_pdf_with_options(&db, &full, PdfExportOptions { include_bleed: false }).unwrap();
        let no_bleed_str = String::from_utf8_lossy(&no_bleed);
        assert!(no_bleed_str.contains("/MediaBox [0 0 576 576]"));
        assert!(!no_bleed_str.contains("/BleedBox"));
        assert!(!no_bleed_str.contains("/TrimBox"));
    }

    #[test]
    fn preflight_discloses_static_pdf_when_book_has_narration_audio() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();
        let book = db
            .create_book(&NewBookInput {
                title: "Audio Note Check".into(),
                author: "Jordan".into(),
                age_band: "4-7".into(),
                page_count: 4,
                trim: crate::models::TRIM_SQUARE_8X8.into(),
            })
            .unwrap();
        for p in &book.pages {
            db.save_page_text(&book.book.id, &p.id, &p.text, &format!("Page {}.", p.position))
                .unwrap();
        }
        let wav = b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00".to_vec();
        db.set_page_audio_bytes(&book.book.id, &book.pages[0].id, &wav)
            .unwrap();

        let full = db.get_book(&book.book.id).unwrap();
        let report = preflight_pdf(&db, &full, PdfExportOptions::default()).unwrap();
        assert!(report.ok_to_export);
        assert!(report
            .warnings
            .iter()
            .any(|w| w.code == "static_pdf_audio_note" && w.message.contains("visual-only")));
    }
}
