//! Real EPUB 3 exporter (zero network, pure Rust `zip`).
//!
//! Layout inside `.epub`:
//! - `mimetype` (FIRST entry, CompressionMethod::Stored / uncompressed)
//! - `META-INF/container.xml`
//! - `OEBPS/content.opf`
//! - `OEBPS/nav.xhtml`
//! - `OEBPS/style.css`
//! - `OEBPS/cover.xhtml` (FIRST spine item)
//! - `OEBPS/images/...` (optional cover & per-page PNG/JPG/WebP illustrations)
//! - `OEBPS/page-001.xhtml` ...

use crate::db::{Database, ext_for_mime};
use crate::models::{
    Book, BookWithPages, DEFAULT_COVER_COLOR, Page, age_band_label, validate_cover_color,
};
use crate::publication;
use crate::richtext::{Block, RunKind, TextRun, parse_blocks};
use std::fs::{self, OpenOptions};
use std::io::{Cursor, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn render_runs_xhtml(runs: &[TextRun]) -> String {
    let mut out = String::new();
    for run in runs {
        let escaped = xml_escape(&run.text);
        match run.kind {
            RunKind::Plain => out.push_str(&escaped),
            RunKind::Bold => {
                out.push_str("<strong>");
                out.push_str(&escaped);
                out.push_str("</strong>");
            }
            RunKind::Italic => {
                out.push_str("<em>");
                out.push_str(&escaped);
                out.push_str("</em>");
            }
        }
    }
    out
}

fn render_cover_xhtml(book: &Book, cover_href: Option<&str>) -> String {
    let safe_color = validate_cover_color(&book.cover_color)
        .unwrap_or_else(|_| DEFAULT_COVER_COLOR.to_string());
    let art_block = if let Some(href) = cover_href {
        let alt = xml_escape(if book.cover_alt.trim().is_empty() {
            "Book cover illustration"
        } else {
            book.cover_alt.trim()
        });
        format!("  <figure class=\"cover-art\"><img src=\"{href}\" alt=\"{alt}\" /></figure>\n")
    } else {
        format!("  <div class=\"cover-band\" style=\"background-color: {safe_color};\"></div>\n")
    };

    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<!DOCTYPE html>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" lang=\"en\">\n\
<head>\n\
  <meta charset=\"utf-8\" />\n\
  <title>{} - Cover</title>\n\
  <link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\" />\n\
</head>\n\
<body>\n\
<section class=\"page cover-page\" style=\"border-color: {}; border-left-color: {};\">\n\
{}\
  <h1 class=\"cover-title\">{}</h1>\n\
  <p class=\"cover-author\">by {}</p>\n\
  <p class=\"cover-age\">{}</p>\n\
</section>\n\
</body>\n\
</html>\n",
        xml_escape(&book.title),
        safe_color,
        safe_color,
        art_block,
        xml_escape(&book.title),
        xml_escape(&book.author),
        xml_escape(&age_band_label(&book.age_band)),
    )
}

fn render_page_xhtml(title: &str, page: &Page, image_href: Option<&str>) -> String {
    let align_class = match page.text_align.as_str() {
        "center" => "align-center",
        "right" => "align-right",
        _ => "align-left",
    };
    let size_class = match page.font_size.as_str() {
        "sm" => "size-sm",
        "lg" => "size-lg",
        _ => "size-md",
    };
    let layout_class = match page.layout.as_str() {
        "side-by-side" => "layout-side-by-side",
        "full-bleed" => "layout-full-bleed",
        "text-only" => "layout-text-only",
        _ => "layout-art-top",
    };

    let mut body = String::new();
    if page.layout != "text-only" {
        if let Some(href) = image_href {
            let alt = xml_escape(if page.image_alt.trim().is_empty() {
                "Page illustration"
            } else {
                page.image_alt.trim()
            });
            let fit_class = if page.image_fit == "cover" {
                "fit-cover"
            } else {
                "fit-contain"
            };
            let caption_html = if page.caption.trim().is_empty() {
                String::new()
            } else {
                format!(
                    "<figcaption class=\"page-caption\">{}</figcaption>",
                    xml_escape(page.caption.trim())
                )
            };
            body.push_str(&format!(
                "  <figure class=\"page-art\"><img class=\"{fit_class}\" src=\"{href}\" alt=\"{alt}\" />{caption_html}</figure>\n"
            ));
        }
    }
    body.push_str(&format!(
        "  <div class=\"story-text {align_class} {size_class}\">\n"
    ));
    for block in parse_blocks(&page.text) {
        match block {
            Block::Heading(runs) => {
                body.push_str(&format!("    <h2>{}</h2>\n", render_runs_xhtml(&runs)));
            }
            Block::Paragraph(runs) => {
                body.push_str(&format!("    <p>{}</p>\n", render_runs_xhtml(&runs)));
            }
        }
    }
    body.push_str("  </div>\n");

    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<!DOCTYPE html>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" lang=\"en\">\n\
<head>\n\
  <meta charset=\"utf-8\" />\n\
  <title>{} - Page {}</title>\n\
  <link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\" />\n\
</head>\n\
<body>\n\
<section class=\"page {}\">\n\
{}\
  <footer class=\"page-num\">Page {}</footer>\n\
</section>\n\
</body>\n\
</html>\n",
        xml_escape(title),
        page.position,
        layout_class,
        body,
        page.position
    )
}

pub(crate) fn build_epub(db: &Database, source: &BookWithPages) -> Result<Vec<u8>, String> {
    // Enforce complete plain-text validation before generating the EPUB.
    let _ = publication::from_book(source)?;

    let mut ordered: Vec<&Page> = source.pages.iter().collect();
    ordered.sort_unstable_by_key(|p| p.position);

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        // 1. mimetype MUST be first and uncompressed per EPUB 3 spec.
        zip.start_file("mimetype", stored)
            .map_err(|e| format!("Could not write EPUB mimetype: {e}"))?;
        zip.write_all(b"application/epub+zip")
            .map_err(|e| format!("Could not write EPUB mimetype: {e}"))?;

        // 2. META-INF/container.xml
        zip.start_file("META-INF/container.xml", deflated)
            .map_err(|e| format!("Could not write EPUB container: {e}"))?;
        zip.write_all(
            br#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>
"#,
        )
        .map_err(|e| format!("Could not write EPUB container: {e}"))?;

        // 3. OEBPS/style.css
        zip.start_file("OEBPS/style.css", deflated)
            .map_err(|e| format!("Could not write EPUB stylesheet: {e}"))?;
        zip.write_all(
            br#"body { font-family: Georgia, serif; background: #fffdf8; color: #2b2118; margin: 1.5rem; }
.page { max-width: 38rem; margin: 0 auto; }
.cover-page { border: 3px solid #8c3f1d; border-left-width: 14px; padding: 2rem 1.5rem; text-align: center; background: #fbf5ea; border-radius: 6px; }
.cover-band { height: 2.5rem; margin-bottom: 2rem; border-radius: 4px; }
.cover-art { margin: 0 0 1.5rem; }
.cover-art img { max-width: 100%; max-height: 20rem; border-radius: 6px; }
.cover-title { margin: 0 0 0.65rem; font-size: 2rem; }
.cover-author { margin: 0 0 1rem; font-size: 1.15rem; }
.cover-age { margin: 0; font-style: italic; color: #6c5f50; }
.page-art { margin: 0 0 1.25rem; text-align: center; }
.page-art img { max-width: 100%; max-height: 22rem; border-radius: 6px; }
.fit-contain { object-fit: contain; }
.fit-cover { width: 100%; height: 18rem; object-fit: cover; }
.layout-art-top .page-art { margin-bottom: 1.25rem; }
.layout-side-by-side { display: grid; grid-template-columns: 1fr 1fr; gap: 1.25rem; align-items: start; }
.layout-side-by-side .page-art { margin: 0; }
.layout-side-by-side .page-num { grid-column: 1 / -1; }
.layout-full-bleed { position: relative; }
.layout-full-bleed .page-art { margin: 0; }
.layout-full-bleed .page-art img { width: 100%; max-height: 28rem; object-fit: cover; }
.layout-full-bleed .story-text { margin-top: 0.75rem; padding: 1rem 1.25rem; background: #fffdf8; border: 1px solid #d7cabe; border-radius: 6px; }
.layout-text-only .story-text { padding: 1.5rem 0; }
.story-text h2 { margin: 0 0 0.75rem; font-size: 1.45em; }
.story-text p { margin: 0 0 0.85rem; line-height: 1.65; }
.align-left { text-align: left; }
.align-center { text-align: center; }
.align-right { text-align: right; }
.size-sm { font-size: 0.95rem; }
.size-md { font-size: 1.15rem; }
.size-lg { font-size: 1.4rem; }
.page-num { margin-top: 2rem; font-size: 0.8rem; color: #6c5f50; text-align: center; }
"#,
        )
        .map_err(|e| format!("Could not write EPUB stylesheet: {e}"))?;

        let mut manifest_items = vec![
            r#"    <item id="style" href="style.css" media-type="text/css"/>"#.to_string(),
            r#"    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>"#.to_string(),
            r#"    <item id="cover" href="cover.xhtml" media-type="application/xhtml+xml"/>"#.to_string(),
        ];
        let mut spine_items = vec![r#"    <itemref idref="cover"/>"#.to_string()];
        let mut nav_items = vec![r#"      <li><a href="cover.xhtml">Cover</a></li>"#.to_string()];

        // Cover image + cover.xhtml
        let cover_href = if let Some((mime, img_bytes)) =
            db.read_cover_image_bytes(&source.book.id)?
        {
            let ext = ext_for_mime(&mime).unwrap_or("bin");
            let rel_path = format!("images/cover.{ext}");
            let zip_path = format!("OEBPS/{rel_path}");
            zip.start_file(&zip_path, stored)
                .map_err(|e| format!("Could not embed EPUB cover image: {e}"))?;
            zip.write_all(&img_bytes)
                .map_err(|e| format!("Could not embed EPUB cover image: {e}"))?;
            manifest_items.push(format!(
                "    <item id=\"cover-image\" href=\"{rel_path}\" media-type=\"{mime}\" properties=\"cover-image\"/>"
            ));
            Some(rel_path)
        } else {
            None
        };

        let cover_xhtml = render_cover_xhtml(&source.book, cover_href.as_deref());
        zip.start_file("OEBPS/cover.xhtml", deflated)
            .map_err(|e| format!("Could not write EPUB cover: {e}"))?;
        zip.write_all(cover_xhtml.as_bytes())
            .map_err(|e| format!("Could not write EPUB cover: {e}"))?;

        // Optional dedication page (author metadata only; never private reader notes).
        if !source.book.dedication.trim().is_empty() {
            let ded_xhtml = format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<!DOCTYPE html>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" lang=\"en\">\n\
<head><meta charset=\"utf-8\" /><title>{} - Dedication</title><link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\" /></head>\n\
<body><section class=\"page layout-text-only\"><div class=\"story-text align-center size-md\"><p><em>{}</em></p></div></section></body>\n\
</html>\n",
                xml_escape(&source.book.title),
                xml_escape(source.book.dedication.trim())
            );
            zip.start_file("OEBPS/dedication.xhtml", deflated)
                .map_err(|e| format!("Could not write EPUB dedication: {e}"))?;
            zip.write_all(ded_xhtml.as_bytes())
                .map_err(|e| format!("Could not write EPUB dedication: {e}"))?;
            manifest_items.push(
                r#"    <item id="dedication" href="dedication.xhtml" media-type="application/xhtml+xml"/>"#
                    .to_string(),
            );
            spine_items.push(r#"    <itemref idref="dedication"/>"#.to_string());
            nav_items.push(r#"      <li><a href="dedication.xhtml">Dedication</a></li>"#.to_string());
        }

        // Story pages
        for page in &ordered {
            let page_file = format!("page-{:03}.xhtml", page.position);
            let page_id = format!("p{:03}", page.position);

            let image_href = if page.layout != "text-only" {
                if let Some((mime, img_bytes)) =
                    db.read_page_image_bytes(&source.book.id, &page.id)?
                {
                    let ext = ext_for_mime(&mime).unwrap_or("bin");
                    let rel_path = format!("images/page-{:03}.{ext}", page.position);
                    let zip_path = format!("OEBPS/{rel_path}");
                    zip.start_file(&zip_path, stored)
                        .map_err(|e| format!("Could not embed EPUB image: {e}"))?;
                    zip.write_all(&img_bytes)
                        .map_err(|e| format!("Could not embed EPUB image: {e}"))?;
                    manifest_items.push(format!(
                        "    <item id=\"img{:03}\" href=\"{rel_path}\" media-type=\"{mime}\"/>",
                        page.position
                    ));
                    Some(rel_path)
                } else {
                    None
                }
            } else {
                None
            };

            let xhtml = render_page_xhtml(&source.book.title, page, image_href.as_deref());
            zip.start_file(format!("OEBPS/{page_file}"), deflated)
                .map_err(|e| format!("Could not write EPUB page {}: {e}", page.position))?;
            zip.write_all(xhtml.as_bytes())
                .map_err(|e| format!("Could not write EPUB page {}: {e}", page.position))?;

            manifest_items.push(format!(
                "    <item id=\"{page_id}\" href=\"{page_file}\" media-type=\"application/xhtml+xml\"/>"
            ));
            spine_items.push(format!("    <itemref idref=\"{page_id}\"/>"));
            nav_items.push(format!(
                "      <li><a href=\"{page_file}\">Page {}</a></li>",
                page.position
            ));
        }

        // Optional credits page (author metadata only; never private reader notes).
        if !source.book.credits.trim().is_empty() {
            let cred_xhtml = format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<!DOCTYPE html>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" lang=\"en\">\n\
<head><meta charset=\"utf-8\" /><title>{} - Credits</title><link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\" /></head>\n\
<body><section class=\"page layout-text-only\"><div class=\"story-text align-center size-sm\"><h2>Credits</h2><p>{}</p></div></section></body>\n\
</html>\n",
                xml_escape(&source.book.title),
                xml_escape(source.book.credits.trim())
            );
            zip.start_file("OEBPS/credits.xhtml", deflated)
                .map_err(|e| format!("Could not write EPUB credits: {e}"))?;
            zip.write_all(cred_xhtml.as_bytes())
                .map_err(|e| format!("Could not write EPUB credits: {e}"))?;
            manifest_items.push(
                r#"    <item id="credits" href="credits.xhtml" media-type="application/xhtml+xml"/>"#
                    .to_string(),
            );
            spine_items.push(r#"    <itemref idref="credits"/>"#.to_string());
            nav_items.push(r#"      <li><a href="credits.xhtml">Credits</a></li>"#.to_string());
        }

        // 4. OEBPS/nav.xhtml
        let nav_xhtml = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<!DOCTYPE html>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"en\">\n\
<head><meta charset=\"utf-8\" /><title>{}</title></head>\n\
<body>\n\
  <nav epub:type=\"toc\" id=\"toc\">\n\
    <h1>{}</h1>\n\
    <ol>\n{}\n    </ol>\n\
  </nav>\n\
</body>\n\
</html>\n",
            xml_escape(&source.book.title),
            xml_escape(&source.book.title),
            nav_items.join("\n")
        );
        zip.start_file("OEBPS/nav.xhtml", deflated)
            .map_err(|e| format!("Could not write EPUB nav: {e}"))?;
        zip.write_all(nav_xhtml.as_bytes())
            .map_err(|e| format!("Could not write EPUB nav: {e}"))?;

        // 5. OEBPS/content.opf
        let opf = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<package xmlns=\"http://www.idpf.org/2007/opf\" unique-identifier=\"bookid\" version=\"3.0\">\n\
  <metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n\
    <dc:identifier id=\"bookid\">urn:uuid:{}</dc:identifier>\n\
    <dc:title>{}</dc:title>\n\
    <dc:creator>{}</dc:creator>\n\
    <dc:language>en</dc:language>\n\
  </metadata>\n\
  <manifest>\n{}\n  </manifest>\n\
  <spine>\n{}\n  </spine>\n\
</package>\n",
            xml_escape(&source.book.id),
            xml_escape(&source.book.title),
            xml_escape(&source.book.author),
            manifest_items.join("\n"),
            spine_items.join("\n")
        );
        zip.start_file("OEBPS/content.opf", deflated)
            .map_err(|e| format!("Could not write EPUB manifest: {e}"))?;
        zip.write_all(opf.as_bytes())
            .map_err(|e| format!("Could not write EPUB manifest: {e}"))?;

        zip.finish()
            .map_err(|e| format!("Could not finalize EPUB archive: {e}"))?;
    }

    Ok(cursor.into_inner())
}

pub(crate) fn save_epub_to_path(
    db: &Database,
    source: &BookWithPages,
    path: &Path,
) -> Result<(), String> {
    let bytes = build_epub(db, source)?;
    let parent = path
        .parent()
        .ok_or_else(|| "Choose a valid folder to save the EPUB.".to_string())?;
    let tmp = parent.join(format!(".pagemaster-tmp-{}.epub", uuid::Uuid::new_v4()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| format!("Could not create EPUB file: {e}"))?;
    let res = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = res {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Could not write EPUB file: {e}"));
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Could not save EPUB file: {e}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{self, Database};
    use crate::models::{NewBookInput, PAGE_LAYOUTS, SavePageInput, UpdateBookInput};
    use std::io::Read;
    use zip::ZipArchive;

    fn tiny_png() -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([40, 120, 200, 255]));
        let mut cursor = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cursor, image::ImageFormat::Png)
            .unwrap();
        cursor.into_inner()
    }

    #[test]
    fn builds_valid_epub3_with_cover_layouts_and_text_only_suppression() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();
        let input = NewBookInput {
            title: "Fox & Owl".into(),
            author: "Jordan".into(),
            age_band: "4-7".into(),
            page_count: 4,
            trim: crate::models::TRIM_SQUARE_8X8.into(),
        };
        let book = db.create_book(&input).unwrap();
        db.update_book(&UpdateBookInput {
            id: book.book.id.clone(),
            title: "Fox & Owl".into(),
            author: "Jordan".into(),
            age_band: "4-7".into(),
            trim: crate::models::TRIM_SQUARE_8X8.into(),
            cover_color: "#334b76".into(),
            cover_alt: "Fox and owl cover".into(),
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
                text: format!("# Page {}\n**Bold** and *italic* with 2 < 3.", p.position),
                text_align: "center".into(),
                font_size: "lg".into(),
                layout: PAGE_LAYOUTS[i].into(),
                image_alt: "Blue square".into(),
                caption: "".into(),
                image_fit: if i == 0 { "cover" } else { "contain" }.into(),
            })
            .unwrap();
            // Attach image to page 1 (art-top) and page 4 (text-only) to verify text-only suppresses it.
            if i == 0 || i == 3 {
                db.set_page_image(&book.book.id, &p.id, &img_path).unwrap();
            }
        }

        let full = db.get_book(&book.book.id).unwrap();
        let epub_bytes = build_epub(&db, &full).unwrap();
        let mut archive = ZipArchive::new(Cursor::new(epub_bytes)).unwrap();

        // First entry MUST be uncompressed mimetype.
        {
            let mut mime = archive.by_index(0).unwrap();
            assert_eq!(mime.name(), "mimetype");
            assert_eq!(mime.compression(), CompressionMethod::Stored);
            let mut s = String::new();
            mime.read_to_string(&mut s).unwrap();
            assert_eq!(s, "application/epub+zip");
        }
        assert!(archive.by_name("META-INF/container.xml").is_ok());
        assert!(archive.by_name("OEBPS/cover.xhtml").is_ok());
        assert!(archive.by_name("OEBPS/images/cover.png").is_ok());
        assert!(archive.by_name("OEBPS/images/page-001.png").is_ok());
        assert!(
            archive.by_name("OEBPS/images/page-004.png").is_err(),
            "text-only page must suppress illustration embedding"
        );

        let mut opf = String::new();
        archive
            .by_name("OEBPS/content.opf")
            .unwrap()
            .read_to_string(&mut opf)
            .unwrap();
        assert!(opf.contains(r#"properties="cover-image""#));
        assert!(opf.contains("<spine>\n    <itemref idref=\"cover\"/>"));

        let mut cover = String::new();
        archive
            .by_name("OEBPS/cover.xhtml")
            .unwrap()
            .read_to_string(&mut cover)
            .unwrap();
        assert!(cover.contains("images/cover.png"));
        assert!(cover.contains("#334b76"));
        assert!(cover.contains("Fox &amp; Owl"));

        let mut p1 = String::new();
        archive
            .by_name("OEBPS/page-001.xhtml")
            .unwrap()
            .read_to_string(&mut p1)
            .unwrap();
        assert!(p1.contains("<strong>Bold</strong>"));
        assert!(p1.contains("<em>italic</em>"));
        assert!(p1.contains("2 &lt; 3"));
        assert!(p1.contains("align-center"));
        assert!(p1.contains("layout-art-top"));
        assert!(p1.contains("fit-cover"));
        assert!(p1.contains("images/page-001.png"));

        let mut p4 = String::new();
        archive
            .by_name("OEBPS/page-004.xhtml")
            .unwrap()
            .read_to_string(&mut p4)
            .unwrap();
        assert!(p4.contains("layout-text-only"));
        assert!(!p4.contains("<img"));
    }

    #[test]
    fn formats_catalog_and_adult_age_bands_on_epub_cover() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();

        let kids = db
            .create_book(&NewBookInput {
                title: "Fixture Kids".into(),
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
        let kids_epub = build_epub(&db, &db.get_book(&kids.book.id).unwrap()).unwrap();
        let mut kids_zip = ZipArchive::new(Cursor::new(kids_epub)).unwrap();
        let mut kids_cover = String::new();
        kids_zip
            .by_name("OEBPS/cover.xhtml")
            .unwrap()
            .read_to_string(&mut kids_cover)
            .unwrap();
        assert!(kids_cover.contains(r#"<p class="cover-age">Ages 7-9</p>"#));

        let adult = db
            .create_book(&NewBookInput {
                title: "Fixture Adult".into(),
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
        let adult_epub = build_epub(&db, &db.get_book(&adult.book.id).unwrap()).unwrap();
        let mut adult_zip = ZipArchive::new(Cursor::new(adult_epub)).unwrap();
        let mut adult_cover = String::new();
        adult_zip
            .by_name("OEBPS/cover.xhtml")
            .unwrap()
            .read_to_string(&mut adult_cover)
            .unwrap();
        assert!(adult_cover.contains(r#"<p class="cover-age">Adult</p>"#));
        assert!(!adult_cover.contains("Ages Adult"));
    }

    #[test]
    fn exports_dedication_credits_and_caption_without_private_reader_notes() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db::db_path(dir.path())).unwrap();
        let book = db
            .create_book(&NewBookInput {
                title: "Gift Book".into(),
                author: "Jordan".into(),
                age_band: "4-7".into(),
                page_count: 4,
                trim: crate::models::TRIM_SQUARE_8X8.into(),
            })
            .unwrap();
        db.update_book(&UpdateBookInput {
            id: book.book.id.clone(),
            title: "Gift Book".into(),
            author: "Jordan".into(),
            age_band: "4-7".into(),
            trim: crate::models::TRIM_SQUARE_8X8.into(),
            cover_color: "#2a5c4f".into(),
            cover_alt: "".into(),
            dedication: "For Grandma May".into(),
            credits: "Illustrated by Jordan".into(),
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
                image_alt: "Alt description only".into(),
                caption: if i == 0 { "Visible plate caption".into() } else { "".into() },
                image_fit: "contain".into(),
            })
            .unwrap();
            if i == 0 || i == 1 {
                db.set_page_image(&book.book.id, &p.id, &img_path).unwrap();
            }
        }
        db.save_reader_state(&book.book.id, "cover", "SECRET_PRIVATE_NOTE", "[]")
            .unwrap();

        let epub_bytes = build_epub(&db, &db.get_book(&book.book.id).unwrap()).unwrap();
        let mut zip = ZipArchive::new(Cursor::new(epub_bytes)).unwrap();
        let mut ded = String::new();
        zip.by_name("OEBPS/dedication.xhtml").unwrap().read_to_string(&mut ded).unwrap();
        assert!(ded.contains("For Grandma May"));
        let mut cred = String::new();
        zip.by_name("OEBPS/credits.xhtml").unwrap().read_to_string(&mut cred).unwrap();
        assert!(cred.contains("Illustrated by Jordan"));
        let mut p1 = String::new();
        zip.by_name("OEBPS/page-001.xhtml").unwrap().read_to_string(&mut p1).unwrap();
        assert!(p1.contains("Visible plate caption"));
        assert!(!p1.contains("SECRET_PRIVATE_NOTE"));
        let mut p2 = String::new();
        zip.by_name("OEBPS/page-002.xhtml").unwrap().read_to_string(&mut p2).unwrap();
        assert!(!p2.contains("<figcaption"));
    }
}
