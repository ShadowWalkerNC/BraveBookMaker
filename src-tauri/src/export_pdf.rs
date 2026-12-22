//! Real PDF 1.4 exporter (8×8 in / 576×576 pt square pages, zero network).
//! Uses `pdf-writer` with built-in Type 1 Helvetica fonts, `flate2` zlib
//! compression for RGB page/cover illustrations composited over warm white (`#fffdf8`),
//! and support for all 4 story page layouts (`art-top`, `side-by-side`, `full-bleed`, `text-only`).

use crate::db::Database;
use crate::models::{BookWithPages, Page};
use crate::publication;
use crate::richtext::{Block, RunKind, parse_blocks};
use flate2::{Compression, write::ZlibEncoder};
use image::GenericImageView;
use pdf_writer::{Content, Filter, Name, Pdf, Rect, Ref, Str};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

const PAGE_PT: f32 = 576.0; // 8 × 72 pt
const MARGIN_PT: f32 = 54.0;
const CONTENT_W: f32 = PAGE_PT - MARGIN_PT * 2.0;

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

fn draw_blocks(
    content: &mut Content,
    blocks: &[Block],
    left_x: f32,
    max_w: f32,
    mut y: f32,
    min_y: f32,
    base_size: f32,
    align: &str,
) {
    content.set_fill_rgb(0.17, 0.13, 0.09);
    for block in blocks {
        match block {
            Block::Heading(runs) => {
                let h_size = base_size + 5.0;
                for line in wrap_runs(runs, h_size, max_w, true) {
                    if y < min_y {
                        return;
                    }
                    draw_line(content, &line, left_x, max_w, y, h_size, align);
                    y -= h_size * 1.35;
                }
                y -= 8.0;
            }
            Block::Paragraph(runs) => {
                for line in wrap_runs(runs, base_size, max_w, false) {
                    if y < min_y {
                        return;
                    }
                    draw_line(content, &line, left_x, max_w, y, base_size, align);
                    y -= base_size * 1.48;
                }
                y -= base_size * 0.55;
            }
        }
    }
}

fn compress_rgb(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let img = image::load_from_memory(bytes)
        .map_err(|e| format!("Could not decode image for PDF export: {e}"))?;
    let (w, h) = img.dimensions();
    let max_dim = 1200_u32;
    let img = if w > max_dim || h > max_dim {
        img.resize(max_dim, max_dim, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let (rw, rh) = rgba.dimensions();
    let mut rgb = Vec::with_capacity((rw * rh * 3) as usize);
    // Composite alpha over warm cream #fffdf8 (255, 253, 248).
    for px in rgba.pixels() {
        let a = px[3] as u32;
        let inv = 255 - a;
        let r = ((px[0] as u32 * a + 255 * inv) / 255) as u8;
        let g = ((px[1] as u32 * a + 253 * inv) / 255) as u8;
        let b = ((px[2] as u32 * a + 248 * inv) / 255) as u8;
        rgb.push(r);
        rgb.push(g);
        rgb.push(b);
    }

    let zdata = flate2_compress(&rgb)?;
    Ok((rw, rh, zdata))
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

fn embed_image_xobject(
    pdf: &mut Pdf,
    alloc: &mut impl FnMut() -> Ref,
    raw: &[u8],
) -> Result<(Ref, f32, f32), String> {
    let (iw, ih, zdata) = compress_rgb(raw)?;
    let img_id = alloc();
    let mut img_stream = pdf.image_xobject(img_id, &zdata);
    img_stream
        .width(iw as i32)
        .height(ih as i32)
        .color_space()
        .device_rgb();
    img_stream
        .bits_per_component(8)
        .filter(Filter::FlateDecode);
    drop(img_stream);
    Ok((img_id, iw as f32, ih as f32))
}

pub(crate) fn build_pdf(db: &Database, source: &BookWithPages) -> Result<Vec<u8>, String> {
    let _ = publication::from_book(source)?;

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

    let mut page_ids = Vec::with_capacity(ordered.len() + 1);
    for _ in 0..=ordered.len() {
        page_ids.push(alloc());
    }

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
        let cover_img_entry =
            if let Some((_mime, raw)) = db.read_cover_image_bytes(&source.book.id)? {
                Some(embed_image_xobject(&mut pdf, &mut alloc, &raw)?)
            } else {
                None
            };

        let (cr, cg, cb) = parse_hex_rgb(&source.book.cover_color);
        let cover_content_id = alloc();
        let mut content = Content::new();

        // Warm cream background
        content.set_fill_rgb(0.98, 0.96, 0.92);
        content.rect(0.0, 0.0, PAGE_PT, PAGE_PT);
        content.fill_nonzero();

        // Cloth-bound accent spine bar & cover border in cover_color
        content.set_fill_rgb(cr, cg, cb);
        content.rect(28.0, 28.0, 14.0, PAGE_PT - 56.0);
        content.fill_nonzero();
        content.set_stroke_rgb(cr, cg, cb);
        content.set_line_width(3.0);
        content.rect(28.0, 28.0, PAGE_PT - 56.0, PAGE_PT - 56.0);
        content.stroke();

        let text_left_x = MARGIN_PT + 10.0;
        let text_max_w = CONTENT_W - 20.0;

        let mut y = if let Some((_img_id, iw, ih)) = cover_img_entry {
            let max_w = text_max_w - 24.0;
            let max_h = 220.0_f32;
            let scale = (max_w / iw).min(max_h / ih);
            let draw_w = iw * scale;
            let draw_h = ih * scale;
            let x = text_left_x + (text_max_w - draw_w) / 2.0;
            let top_y = 510.0_f32;
            let bottom_y = top_y - draw_h;
            content.save_state();
            content.transform([draw_w, 0.0, 0.0, draw_h, x, bottom_y]);
            content.x_object(Name(b"Im1"));
            content.restore_state();
            bottom_y - 34.0
        } else {
            // Cloth accent header band when there is no cover image
            content.set_fill_rgb(cr, cg, cb);
            content.rect(MARGIN_PT + 16.0, 444.0, CONTENT_W - 32.0, 56.0);
            content.fill_nonzero();
            365.0
        };

        content.set_fill_rgb(0.17, 0.13, 0.09);
        let title_runs = vec![crate::richtext::TextRun {
            kind: RunKind::Bold,
            text: source.book.title.clone(),
        }];
        let title_size = if cover_img_entry.is_some() { 26.0 } else { 30.0 };
        let title_step = if cover_img_entry.is_some() { 32.0 } else { 38.0 };
        for line in wrap_runs(&title_runs, title_size, text_max_w, true) {
            if y < 130.0 {
                break;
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
            if y < 96.0 {
                break;
            }
            draw_line(&mut content, &line, text_left_x, text_max_w, y, 16.0, "center");
            y -= 22.0;
        }

        let age_runs = vec![crate::richtext::TextRun {
            kind: RunKind::Italic,
            text: format!("Ages {}", source.book.age_band),
        }];
        for line in wrap_runs(&age_runs, 13.0, text_max_w, false) {
            draw_line(&mut content, &line, text_left_x, text_max_w, 60.0, 13.0, "center");
        }

        let stream_bytes = content.finish();
        pdf.stream(cover_content_id, &stream_bytes);
        let mut page_writer = pdf.page(page_ids[0]);
        page_writer
            .parent(page_tree_id)
            .media_box(Rect::new(0.0, 0.0, PAGE_PT, PAGE_PT))
            .contents(cover_content_id);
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

    // Story pages
    for (idx, page) in ordered.iter().enumerate() {
        let img_entry = if page.layout != "text-only" {
            if let Some((_mime, raw)) = db.read_page_image_bytes(&source.book.id, &page.id)? {
                Some(embed_image_xobject(&mut pdf, &mut alloc, &raw)?)
            } else {
                None
            }
        } else {
            None
        };

        let content_id = alloc();
        let mut content = Content::new();
        content.set_fill_rgb(1.0, 0.992, 0.973);
        content.rect(0.0, 0.0, PAGE_PT, PAGE_PT);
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
                if let Some((_img_id, iw, ih)) = img_entry {
                    let col_gap = 24.0_f32;
                    let img_col_w = (CONTENT_W - col_gap) * 0.48;
                    let text_col_w = CONTENT_W - col_gap - img_col_w;
                    let text_left_x = MARGIN_PT + img_col_w + col_gap;

                    let max_h = PAGE_PT - MARGIN_PT * 2.0 - 40.0;
                    let scale = (img_col_w / iw).min(max_h / ih);
                    let draw_w = iw * scale;
                    let draw_h = ih * scale;
                    let img_x = MARGIN_PT + (img_col_w - draw_w) / 2.0;
                    let top_y = PAGE_PT - MARGIN_PT - 12.0;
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
                        PAGE_PT - MARGIN_PT - 12.0,
                        60.0,
                        base_size,
                        &page.text_align,
                    );
                } else {
                    draw_blocks(
                        &mut content,
                        &blocks,
                        MARGIN_PT,
                        CONTENT_W,
                        PAGE_PT - MARGIN_PT - 28.0,
                        60.0,
                        base_size,
                        &page.text_align,
                    );
                }
            }
            "full-bleed" => {
                if let Some((_img_id, iw, ih)) = img_entry {
                    // Cover-scale full-bleed illustration clipped to 576×576 MediaBox.
                    let scale = (PAGE_PT / iw).max(PAGE_PT / ih);
                    let draw_w = iw * scale;
                    let draw_h = ih * scale;
                    let img_x = (PAGE_PT - draw_w) / 2.0;
                    let img_y = (PAGE_PT - draw_h) / 2.0;

                    content.save_state();
                    content.rect(0.0, 0.0, PAGE_PT, PAGE_PT);
                    content.clip_nonzero();
                    content.end_path();
                    content.transform([draw_w, 0.0, 0.0, draw_h, img_x, img_y]);
                    content.x_object(Name(b"Im1"));
                    content.restore_state();
                    rendered_xobject = true;

                    let card_x = MARGIN_PT - 8.0;
                    let card_w = CONTENT_W + 16.0;
                    let inner_left_x = MARGIN_PT + 6.0;
                    let inner_w = CONTENT_W - 12.0;
                    let text_h = measure_blocks_height(&blocks, inner_w, base_size);
                    let card_y = 20.0_f32;
                    let card_h = (text_h + 52.0).clamp(84.0, PAGE_PT * 0.45);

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
                    );
                } else {
                    draw_blocks(
                        &mut content,
                        &blocks,
                        MARGIN_PT,
                        CONTENT_W,
                        PAGE_PT - MARGIN_PT - 28.0,
                        60.0,
                        base_size,
                        &page.text_align,
                    );
                }
            }
            "text-only" => {
                draw_blocks(
                    &mut content,
                    &blocks,
                    MARGIN_PT,
                    CONTENT_W,
                    PAGE_PT - MARGIN_PT - 28.0,
                    60.0,
                    base_size,
                    &page.text_align,
                );
            }
            _ => {
                // "art-top" (default)
                let mut y = PAGE_PT - MARGIN_PT;
                if let Some((_img_id, iw, ih)) = img_entry {
                    let max_h = 250.0_f32;
                    let scale = (CONTENT_W / iw).min(max_h / ih);
                    let draw_w = iw * scale;
                    let draw_h = ih * scale;
                    let x = MARGIN_PT + (CONTENT_W - draw_w) / 2.0;
                    let bottom_y = y - draw_h;
                    content.save_state();
                    content.transform([draw_w, 0.0, 0.0, draw_h, x, bottom_y]);
                    content.x_object(Name(b"Im1"));
                    content.restore_state();
                    rendered_xobject = true;
                    y = bottom_y - 26.0;
                } else {
                    y -= 28.0;
                }
                draw_blocks(
                    &mut content,
                    &blocks,
                    MARGIN_PT,
                    CONTENT_W,
                    y,
                    60.0,
                    base_size,
                    &page.text_align,
                );
            }
        }

        // Page number footer
        content.set_fill_rgb(0.42, 0.37, 0.31);
        let footer = vec![WordSpan {
            font: FontKey::Regular,
            text: format!("{}", page.position),
            width: approx_width(&format!("{}", page.position), 11.0, FontKey::Regular),
        }];
        draw_line(
            &mut content,
            &footer,
            MARGIN_PT,
            CONTENT_W,
            30.0,
            11.0,
            "center",
        );

        let stream_bytes = content.finish();
        pdf.stream(content_id, &stream_bytes);

        let mut page_writer = pdf.page(page_ids[idx + 1]);
        page_writer
            .parent(page_tree_id)
            .media_box(Rect::new(0.0, 0.0, PAGE_PT, PAGE_PT))
            .contents(content_id);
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

    Ok(pdf.finish())
}

pub(crate) fn save_pdf_to_path(
    db: &Database,
    source: &BookWithPages,
    path: &Path,
) -> Result<(), String> {
    let bytes = build_pdf(db, source)?;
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
        };
        let book = db.create_book(&input).unwrap();
        db.update_book(&UpdateBookInput {
            id: book.book.id.clone(),
            title: "Moon Boat".into(),
            author: "Jordan".into(),
            age_band: "4-7".into(),
            cover_color: "#2a5c4f".into(),
            cover_alt: "A boat on calm water".into(),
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
}
