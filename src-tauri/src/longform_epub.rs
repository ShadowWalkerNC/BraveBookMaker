//! Static EPUB inspection. No extraction, renderer, database, network or mutation.
use percent_encoding::percent_decode_str;
use quick_xml::{
    events::{BytesStart, Event},
    Reader,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Cursor, Read},
};
use zip::ZipArchive;

pub(crate) const ARCHIVE_MAX: usize = 72 * 1024 * 1024;
const ENTRY_MAX: u64 = 64 * 1024 * 1024;
const EXPANDED_MAX: u64 = 256 * 1024 * 1024;
const XML_MAX: u64 = 8 * 1024 * 1024;
const ENTRIES_MAX: usize = 4096;
const RATIO_MAX: u64 = 200;
const XML_NODES_MAX: usize = 150_000;
const DEPTH_MAX: usize = 64;
const ART_PER_CHAPTER: usize = 512;
const ART_MARKERS_MAX: usize = 4096;
const ART_META_MAX: usize = 4 * 1024 * 1024;
const ART_FIELD_MAX: usize = 2048;
const TEXT_BYTES_MAX: usize = 32 * 1024 * 1024;
const TEXT_BLOCKS_MAX: usize = 100_000;
const MANIFEST_META_MAX: usize = 8 * 1024 * 1024;
type Result<T> = std::result::Result<T, String>;
pub(crate) fn digest_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn err(s: &str) -> String {
    s.to_owned()
}

#[derive(Debug, Serialize)]
pub struct Edition {
    pub original_sha256: String,
    pub original_bytes: usize,
    pub title: Option<String>,
    pub creators: Vec<String>,
    pub language: Option<String>,
    pub rights_statement: Option<String>,
    pub edition_identifier: Option<String>,
    /// An edition's metadata is not an age assessment or a rights clearance.
    pub age_suggestion: Option<String>,
    pub chapters: Vec<Chapter>,
    pub artwork: Vec<Artwork>,
}
#[derive(Debug, Serialize)]
pub struct Chapter {
    pub manifest_id: String,
    pub path: String,
    pub linear: bool,
    pub heading: Option<String>,
    pub text_blocks: Vec<String>,
    pub stripped_external_links: usize,
    pub art: Vec<ArtReference>,
}
#[derive(Debug, Serialize)]
pub struct Artwork {
    pub path: String,
    pub media_type: String,
}
#[derive(Debug, Serialize)]
pub struct ArtReference {
    pub path: String,
    pub alt: Option<String>,
    pub after_text_blocks: usize,
}

fn u16_at(b: &[u8], at: usize) -> Result<usize> {
    let s = b
        .get(at..at + 2)
        .ok_or_else(|| err("Truncated ZIP structure"))?;
    Ok(u16::from_le_bytes([s[0], s[1]]) as usize)
}
fn u32_at(b: &[u8], at: usize) -> Result<usize> {
    let s = b
        .get(at..at + 4)
        .ok_or_else(|| err("Truncated ZIP structure"))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize)
}
/// ZIP 2.6 deduplicates central entries by name internally. Check ordinary
/// central-directory record count/names *before* opening it. ZIP64, split
/// archives, appended bytes and prefixed archives are unsupported here.
/// Actual content/decompression/CRC validation remains the ZIP crate's job.
fn central_preflight(b: &[u8]) -> Result<usize> {
    if !(22..=ARCHIVE_MAX).contains(&b.len()) {
        return Err(err("EPUB archive size outside supported limits"));
    }
    let mut ends = (b.len().saturating_sub(65_557)..=b.len() - 22)
        .rev()
        .filter(|&i| {
            b.get(i..i + 4) == Some(b"PK\x05\x06")
                && u16_at(b, i + 20)
                    .ok()
                    .is_some_and(|c| i + 22 + c == b.len())
        });
    let end = ends.next().ok_or_else(|| err("ZIP end record missing"))?;
    if ends.next().is_some() {
        return Err(err("Ambiguous ZIP end records"));
    }
    let count = u16_at(b, end + 10)?;
    if u16_at(b, end + 4)? != 0
        || u16_at(b, end + 6)? != 0
        || u16_at(b, end + 8)? != count
        || count == 0
        || count > ENTRIES_MAX
    {
        return Err(err("Unsupported split ZIP or entry count"));
    }
    let size = u32_at(b, end + 12)?;
    let start = u32_at(b, end + 16)?;
    if start.checked_add(size) != Some(end) || b.get(..4) != Some(b"PK\x03\x04") {
        return Err(err("Unsupported ZIP directory layout"));
    }
    let mut pos = start;
    let mut names = BTreeSet::new();
    for _ in 0..count {
        if b.get(pos..pos + 4) != Some(b"PK\x01\x02") || pos + 46 > end {
            return Err(err("Invalid ZIP central directory"));
        }
        let len = u16_at(b, pos + 28)?;
        let extra = u16_at(b, pos + 30)?;
        let comment = u16_at(b, pos + 32)?;
        let after = pos
            .checked_add(46 + len + extra + comment)
            .filter(|&n| n <= end)
            .ok_or_else(|| err("Invalid ZIP directory length"))?;
        if u16_at(b, pos + 34)? != 0 {
            return Err(err("Split archive not supported"));
        }
        let name = b
            .get(pos + 46..pos + 46 + len)
            .ok_or_else(|| err("Missing ZIP entry name"))?;
        let text = std::str::from_utf8(name).map_err(|_| err("ZIP paths must be UTF-8"))?;
        let key = zip_path(text)?.to_ascii_lowercase();
        if !names.insert(key) {
            return Err(err("Duplicate or colliding ZIP entry"));
        }
        let local = u32_at(b, pos + 42)?;
        if local >= start || b.get(local..local + 4) != Some(b"PK\x03\x04") {
            return Err(err("Invalid local ZIP header"));
        }
        let n = u16_at(b, local + 26)?;
        if b.get(local + 30..local + 30 + n) != Some(name) {
            return Err(err("ZIP local and central names differ"));
        }
        pos = after;
    }
    if pos != end {
        return Err(err("ZIP directory count mismatch"));
    }
    Ok(count)
}
fn part_safe(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && !s.ends_with(['.', ' '])
        && !s.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '\\' | ':' | '?' | '#' | '%' | '*' | '<' | '>' | '|' | '"'
                )
        })
}
fn zip_path(raw: &str) -> Result<String> {
    let p = raw.strip_suffix('/').unwrap_or(raw);
    if p.is_empty() || !p.split('/').all(part_safe) {
        return Err(err("Unsafe ZIP path"));
    }
    Ok(p.to_owned())
}
fn resolve(base: &str, reference: &str, allow_fragment: bool) -> Result<String> {
    if reference.is_empty() || reference.trim() != reference || reference.contains('?') {
        return Err(err("Unsupported EPUB reference"));
    }
    let (raw, fragment) = reference
        .split_once('#')
        .map_or((reference, None), |(a, b)| (a, Some(b)));
    if fragment.is_some() && !allow_fragment {
        return Err(err("Manifest path cannot contain fragment"));
    }
    if raw.is_empty() && fragment.is_some() {
        return Ok(base.to_owned());
    }
    // Validate percent syntax before decoding. Only relative internal paths.
    let v = raw.as_bytes();
    let mut i = 0;
    while i < v.len() {
        if v[i] == b'%' {
            if i + 2 >= v.len() || !v[i + 1].is_ascii_hexdigit() || !v[i + 2].is_ascii_hexdigit() {
                return Err(err("Invalid percent encoding"));
            }
            let pair = &raw[i + 1..i + 3];
            if pair.eq_ignore_ascii_case("2f") || pair.eq_ignore_ascii_case("5c") {
                return Err(err("Encoded separator rejected"));
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    let decoded = percent_decode_str(raw)
        .decode_utf8()
        .map_err(|_| err("Reference encoding must be UTF-8"))?;
    if decoded.starts_with('/') || decoded.contains('\\') || decoded.contains(':') {
        return Err(err("External or absolute EPUB reference"));
    }
    let mut parts: Vec<&str> = base
        .rsplit_once('/')
        .map_or(Vec::new(), |(dir, _)| dir.split('/').collect());
    for s in decoded.split('/') {
        match s {
            "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(err("EPUB path escapes archive"));
                }
            }
            _ if part_safe(s) => parts.push(s),
            _ => return Err(err("Unsafe EPUB reference")),
        }
    }
    if parts.is_empty() {
        return Err(err("Empty EPUB path"));
    }
    Ok(parts.join("/"))
}
struct Archive<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    files: BTreeSet<String>,
}
impl<'a> Archive<'a> {
    fn open(b: &'a [u8]) -> Result<Self> {
        let count = central_preflight(b)?;
        let mut zip = ZipArchive::new(Cursor::new(b)).map_err(|e| e.to_string())?;
        if zip.len() != count || zip.offset() != 0 {
            return Err(err("ZIP entry mismatch"));
        }
        let mut files = BTreeSet::new();
        let mut total = 0u64;
        for i in 0..zip.len() {
            let f = zip.by_index(i).map_err(|e| e.to_string())?;
            let p = zip_path(f.name())?;
            if f.is_symlink() || f.encrypted() || f.enclosed_name().is_none() {
                return Err(err("Unsupported archive link, encrypted entry or path"));
            }
            if let Some(mode) = f.unix_mode() {
                let kind = mode & 0o170000;
                if kind != 0 && kind != 0o100000 && kind != 0o040000 {
                    return Err(err("Nonregular archive entry"));
                }
            }
            if f.size() > ENTRY_MAX
                || f.size() > f.compressed_size().saturating_mul(RATIO_MAX).max(4096)
            {
                return Err(err("ZIP expansion limit exceeded"));
            }
            total = total
                .checked_add(f.size())
                .filter(|n| *n <= EXPANDED_MAX)
                .ok_or_else(|| err("ZIP aggregate expansion limit exceeded"))?;
            if !f.is_dir() {
                files.insert(p);
            }
        }
        let mut a = Self { zip, files };
        if a.read("mimetype", 128)? != b"application/epub+zip" {
            return Err(err("Not an EPUB mimetype"));
        }
        Ok(a)
    }
    fn read(&mut self, p: &str, max: u64) -> Result<Vec<u8>> {
        if !self.files.contains(p) {
            return Err(err("Referenced EPUB entry missing"));
        }
        let f = self.zip.by_name(p).map_err(|e| e.to_string())?;
        let expected = f.size();
        if expected > max {
            return Err(err("EPUB entry exceeds inspection limit"));
        }
        let mut v = Vec::new();
        f.take(max + 1)
            .read_to_end(&mut v)
            .map_err(|_| err("Unreadable or corrupt EPUB entry"))?;
        if v.len() as u64 != expected {
            return Err(err("ZIP size mismatch"));
        }
        Ok(v)
    }
    fn xml(&mut self, p: &str, html: bool) -> Result<Node> {
        xml(&self.read(p, XML_MAX)?, html)
    }
}

#[derive(Debug)]
enum Child {
    Text(String),
    Element(Node),
}
#[derive(Debug)]
struct Node {
    name: String,
    attrs: BTreeMap<String, String>,
    children: Vec<Child>,
}
impl Node {
    fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.get(k).map(String::as_str)
    }
    fn elements(&self) -> impl Iterator<Item = &Node> {
        self.children.iter().filter_map(|c| match c {
            Child::Element(n) => Some(n),
            _ => None,
        })
    }
    fn child(&self, k: &str) -> Result<&Node> {
        let mut nodes = self.elements().filter(|n| n.name == k);
        let n = nodes
            .next()
            .ok_or_else(|| err("Required XML element missing"))?;
        if nodes.next().is_some() {
            return Err(err("Duplicate required XML element"));
        }
        Ok(n)
    }
    fn text(&self, out: &mut String) {
        for c in &self.children {
            match c {
                Child::Text(s) => out.push_str(s),
                Child::Element(n) => n.text(out),
            }
        }
    }
    fn normalized_text(&self) -> String {
        let mut t = String::new();
        self.text(&mut t);
        normalize(&t)
    }
}
fn normalize(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn node(e: &BytesStart<'_>) -> Result<Node> {
    let name = e.local_name().as_ref().to_owned();
    let mut attrs = BTreeMap::new();
    for a in e.attributes() {
        let a = a.map_err(|e| e.to_string())?;
        let key = a.key.as_ref().to_owned();
        let value = a
            .normalized_value(quick_xml::XmlVersion::default())
            .map_err(|e| e.to_string())?
            .into_owned();
        if attrs.insert(key, value).is_some() {
            return Err(err("Duplicate XML attribute"));
        }
    }
    Ok(Node {
        name,
        attrs,
        children: Vec::new(),
    })
}
fn place(n: Node, stack: &mut [Node], root: &mut Option<Node>) -> Result<()> {
    if let Some(parent) = stack.last_mut() {
        parent.children.push(Child::Element(n));
    } else if root.replace(n).is_some() {
        return Err(err("Multiple XML roots"));
    }
    Ok(())
}
fn text_child(stack: &mut [Node], s: &str) -> Result<()> {
    if s.chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(err("Invalid XML text character"));
    }
    if let Some(n) = stack.last_mut() {
        n.children.push(Child::Text(s.to_owned()));
    } else if !s.trim().is_empty() {
        return Err(err("XML text outside root"));
    }
    Ok(())
}
fn xml(bytes: &[u8], html: bool) -> Result<Node> {
    let text = std::str::from_utf8(bytes).map_err(|_| err("Only UTF-8 EPUB XML supported"))?;
    let mut r = Reader::from_str(text);
    let mut stack: Vec<Node> = Vec::new();
    let mut root = None;
    let mut nodes = 0;
    loop {
        nodes += 1;
        if nodes > XML_NODES_MAX {
            return Err(err("XML event limit exceeded"));
        }
        match r.read_event().map_err(|e| e.to_string())? {
            Event::Start(e) => {
                if stack.len() >= DEPTH_MAX {
                    return Err(err("XML nesting limit exceeded"));
                }
                stack.push(node(&e)?);
            }
            Event::Empty(e) => place(node(&e)?, &mut stack, &mut root)?,
            Event::End(_) => {
                let n = stack.pop().ok_or_else(|| err("Unmatched XML close"))?;
                place(n, &mut stack, &mut root)?;
            }
            Event::Text(e) => text_child(&mut stack, &e.xml10_content())?,
            Event::CData(e) => text_child(&mut stack, &e.xml10_content())?,
            Event::GeneralRef(e) => {
                let s = if let Some(c) = e.resolve_char_ref().map_err(|e| e.to_string())? {
                    c.to_string()
                } else {
                    match e.xml10_content().as_ref() {
                        "amp" => "&",
                        "lt" => "<",
                        "gt" => ">",
                        "apos" => "'",
                        "quot" => "\"",
                        _ => return Err(err("Unsupported XML entity")),
                    }
                    .to_owned()
                };
                text_child(&mut stack, &s)?;
            }
            Event::DocType(e) if html && e.xml10_content().trim().eq_ignore_ascii_case("html") => {}
            Event::Decl(_) | Event::Comment(_) => {}
            Event::PI(_) | Event::DocType(_) => {
                return Err(err("DTD or processing instruction rejected"))
            }
            Event::Eof => break,
        }
    }
    if !stack.is_empty() {
        return Err(err("Unclosed XML root"));
    }
    root.ok_or_else(|| err("Missing XML root"))
}

#[derive(Clone)]
struct Item {
    path: String,
    media: String,
}
fn metadata(n: &Node, k: &str) -> Vec<String> {
    n.elements()
        .filter(|x| x.name == k)
        .map(Node::normalized_text)
        .filter(|s| !s.is_empty())
        .collect()
}
fn one(n: &Node, k: &str) -> Option<String> {
    metadata(n, k).into_iter().next()
}
fn attr<'a>(n: &'a Node, k: &str) -> Result<&'a str> {
    n.attr(k)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| err("Required EPUB attribute missing"))
}
fn is_art(media: &str) -> bool {
    matches!(
        media,
        "image/jpeg" | "image/png" | "image/gif" | "image/webp" | "image/svg+xml"
    )
}

#[derive(Default)]
struct ExtractionBudget { art:usize, art_bytes:usize, blocks:usize, text_bytes:usize }
impl ExtractionBudget {
    fn art(&mut self, chapter_markers:usize, path:&str, alt:Option<&str>)->Result<()> {
        let alt_len=alt.map_or(0,str::len);
        let bytes=path.len().saturating_add(alt_len);
        if path.len()>ART_FIELD_MAX || alt_len>ART_FIELD_MAX || chapter_markers>=ART_PER_CHAPTER
            || self.art>=ART_MARKERS_MAX || self.art_bytes.saturating_add(bytes)>ART_META_MAX {
            return Err(err("EPUB extracted artwork metadata exceeds safe limits"));
        }
        self.art+=1; self.art_bytes+=bytes; Ok(())
    }
    fn text(&mut self,n:usize)->Result<()> {
        if self.blocks>=TEXT_BLOCKS_MAX || self.text_bytes.saturating_add(n)>TEXT_BYTES_MAX {
            return Err(err("EPUB extracted text exceeds safe limits"));
        }
        self.blocks+=1; self.text_bytes+=n; Ok(())
    }
}
struct Extract<'a> {
    path: &'a str,
    manifest: &'a BTreeMap<String, String>,
    budget: &'a mut ExtractionBudget,
    blocks: Vec<String>,
    art: Vec<ArtReference>,
    pending: String,
    stripped_external_links: usize,
}
impl Extract<'_> {
    fn flush(&mut self) -> Result<()> {
        let t = normalize(&self.pending);
        self.pending.clear();
        if !t.is_empty() {
            self.budget.text(t.len())?;
            self.blocks.push(t);
        }
        Ok(())
    }
    /// Only the common raster-cover SVG wrapper is recognized. Never return
    /// the SVG markup. All other SVG shapes, styling or animation are held.
    fn raster_cover(&mut self, n: &Node) -> Result<()> {
        if n.attr("xmlns") != Some("http://www.w3.org/2000/svg")
            || n.attrs.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "xmlns"
                        | "xmlns:xlink"
                        | "height"
                        | "width"
                        | "preserveAspectRatio"
                        | "version"
                        | "viewBox"
                )
            })
            || n.attr("xmlns:xlink")
                .is_some_and(|v| v != "http://www.w3.org/1999/xlink")
            || n.children
                .iter()
                .any(|c| matches!(c,Child::Text(s) if !s.trim().is_empty()))
        {
            return Err(err("Unsupported SVG cover wrapper"));
        }
        let mut children = n.elements();
        let image = children
            .next()
            .ok_or_else(|| err("SVG cover image missing"))?;
        if children.next().is_some()
            || image.name != "image"
            || image
                .attrs
                .keys()
                .any(|k| !matches!(k.as_str(), "width" | "height" | "href" | "xlink:href"))
            || image
                .children
                .iter()
                .any(|c| !matches!(c,Child::Text(s) if s.trim().is_empty()))
        {
            return Err(err("Unsupported SVG cover image"));
        }
        let href = match (image.attr("href"), image.attr("xlink:href")) {
            (Some(h), None) => h,
            (None, Some(h)) if n.attr("xmlns:xlink") == Some("http://www.w3.org/1999/xlink") => h,
            _ => return Err(err("Ambiguous SVG cover reference")),
        };
        let path = resolve(self.path, href, false)?;
        if !self.manifest.get(&path).is_some_and(|m| {
            matches!(
                m.as_str(),
                "image/jpeg" | "image/png" | "image/gif" | "image/webp"
            )
        }) {
            return Err(err(
                "SVG wrapper does not reference an admitted raster image",
            ));
        }
        self.flush()?;
        self.budget.art(self.art.len(), &path, None)?;
        self.art.push(ArtReference {
            path,
            alt: None,
            after_text_blocks: self.blocks.len(),
        });
        Ok(())
    }
    fn inert_anchor(&mut self, href: &str) -> Result<bool> {
        // Only ordinary HTTP(S) anchors can become inert labels. Other schemes
        // and malformed URLs are not silently accepted. URL is not returned.
        let lower = href.to_ascii_lowercase();
        if !lower.starts_with("https://") && !lower.starts_with("http://") {
            return Ok(false);
        }
        if href
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
        {
            return Err(err("Malformed external anchor"));
        }
        for (i, b) in href.as_bytes().iter().enumerate() {
            if *b == b'%'
                && href
                    .as_bytes()
                    .get(i + 1..i + 3)
                    .is_none_or(|p| !p.iter().all(u8::is_ascii_hexdigit))
            {
                return Err(err("Malformed external anchor encoding"));
            }
        }
        let parsed = url::Url::parse(href).map_err(|_| err("Malformed external anchor"))?;
        if !matches!(parsed.scheme(), "https" | "http")
            || parsed.host().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return Err(err("Unsupported external anchor"));
        }
        self.stripped_external_links += 1;
        Ok(true)
    }
    fn walk(&mut self, n: &Node) -> Result<()> {
        if n.name == "svg" {
            return self.raster_cover(n);
        }
        if matches!(
            n.name.to_ascii_lowercase().as_str(),
            "script"
                | "iframe"
                | "object"
                | "embed"
                | "form"
                | "svg"
                | "math"
                | "audio"
                | "video"
                | "base"
        ) {
            return Err(err("Active or unsupported HTML element"));
        }
        for (k, v) in &n.attrs {
            let k = k.to_ascii_lowercase();
            if k.starts_with("on")
                || matches!(
                    k.as_str(),
                    "srcset" | "srcdoc" | "xml:base" | "action" | "formaction"
                )
            {
                return Err(err("Active or unsupported HTML attribute"));
            }
            if matches!(
                k.as_str(),
                "href" | "src" | "poster" | "data" | "xlink:href"
            ) {
                if n.name == "a" && k == "href" && self.inert_anchor(v)? {
                    continue;
                }
                let p = resolve(self.path, v, true)?;
                if p != self.path && !self.manifest.contains_key(&p) {
                    return Err(err("HTML reference not admitted in EPUB manifest"));
                }
            }
        }
        if matches!(n.name.as_str(), "head" | "style") {
            for child in n.elements() {
                self.walk_check(child)?;
            }
            return Ok(());
        }
        let block = matches!(
            n.name.as_str(),
            "p" | "div"
                | "section"
                | "article"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "li"
                | "blockquote"
                | "pre"
                | "br"
                | "tr"
                | "hr"
                | "figure"
        );
        if block {
            self.flush()?;
        }
        if n.name == "img" {
            self.flush()?;
            let p = resolve(self.path, attr(n, "src")?, false)?;
            if !self.manifest.get(&p).is_some_and(|m| is_art(m)) {
                return Err(err("Image is not an admitted artwork resource"));
            }
            self.budget.art(self.art.len(), &p, n.attr("alt"))?;
            self.art.push(ArtReference {
                path: p,
                alt: n.attr("alt").map(str::to_owned),
                after_text_blocks: self.blocks.len(),
            });
            return Ok(());
        }
        for c in &n.children {
            match c {
                Child::Text(s) => self.pending.push_str(s),
                Child::Element(child) => self.walk(child)?,
            }
        }
        if block {
            self.flush()?;
        }
        Ok(())
    }
    fn walk_check(&mut self, n: &Node) -> Result<()> {
        // Validate head links/active tags without including metadata text in body.
        let blocks = self.blocks.len();
        let art = self.art.len();
        let old = std::mem::take(&mut self.pending);
        self.walk(n)?;
        self.blocks.truncate(blocks);
        self.art.truncate(art);
        self.pending = old;
        Ok(())
    }
}
fn first_heading(n: &Node) -> Option<String> {
    if matches!(n.name.as_str(), "h1" | "h2" | "h3") {
        let t = n.normalized_text();
        if !t.is_empty() {
            return Some(t);
        }
    }
    n.elements().find_map(first_heading)
}

/// Metadata-only shelf listing. Validate archive identity and parse only
/// container/OPF, never chapter content, images or external sources.
#[derive(Debug,Serialize,serde::Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct CatalogMetadata {
    pub sha256:String, pub bytes:usize, pub title:Option<String>,
    pub creators:Vec<String>, pub language:Option<String>,
    pub identifier:Option<String>, pub rights_statement:Option<String>,
    pub age_suggestion:Option<String>,
}
impl CatalogMetadata {
    /// Enforce the same source and stored-metadata shape at every boundary.
    pub fn validate(&self)->Result<()> {
        if self.sha256.len()!=64 || !self.sha256.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f'))
            || !(22..=ARCHIVE_MAX).contains(&self.bytes) || self.age_suggestion.is_some() {
            return Err(err("Invalid shelf metadata source identity"));
        }
        let fields=self.title.iter().chain(self.language.iter()).chain(self.identifier.iter())
            .chain(self.rights_statement.iter()).chain(self.creators.iter());
        let total=fields.clone().map(String::len).fold(0usize,usize::saturating_add);
        if total>64*1024 || self.creators.len()>64 {
            return Err(err("Shelf metadata exceeds beta limits"));
        }
        if fields.into_iter().any(|s|s.is_empty()||normalize(s)!=*s) {
            return Err(err("Shelf source text is not normalized"));
        }
        Ok(())
    }
}
pub fn catalog_metadata(bytes:&[u8])->Result<CatalogMetadata>{
    let mut a=Archive::open(bytes)?;
    let container=a.xml("META-INF/container.xml",false)?;
    if container.name!="container"{return Err(err("Invalid EPUB container root"))}
    let root=container.child("rootfiles")?.child("rootfile")?;
    if attr(root,"media-type")?!="application/oebps-package+xml"{return Err(err("Unsupported package media type"))}
    let opf=resolve("",attr(root,"full-path")?,false)?;
    let package=a.xml(&opf,false)?;
    if package.name!="package"{return Err(err("Invalid OPF root"))}
    let n=package.child("metadata")?;
    let (title,creators,language,identifier,rights_statement)=(one(n,"title"),metadata(n,"creator"),one(n,"language"),one(n,"identifier"),one(n,"rights"));
    let meta=CatalogMetadata{sha256:digest_hex(bytes),bytes:bytes.len(),title,creators,language,identifier,rights_statement,age_suggestion:None};
    meta.validate()?;
    Ok(meta)
}

/// Inspect original EPUB bytes without extraction or alteration. A rejected
/// archive is never partially admitted. Returned strings are plain text only;
/// never use them with raw-HTML APIs. Artwork is metadata, not rendered bytes.
pub fn inspect_epub(bytes: &[u8]) -> Result<Edition> {
    let mut a = Archive::open(bytes)?;
    let container = a.xml("META-INF/container.xml", false)?;
    if container.name != "container" {
        return Err(err("Invalid EPUB container root"));
    }
    let roots = container.child("rootfiles")?;
    let root = roots.child("rootfile")?;
    if attr(root, "media-type")? != "application/oebps-package+xml" {
        return Err(err("Unsupported package media type"));
    }
    let opf = resolve("", attr(root, "full-path")?, false)?;
    let package = a.xml(&opf, false)?;
    if package.name != "package" {
        return Err(err("Invalid OPF root"));
    }
    let metadata_node = package.child("metadata")?;
    let mut items = BTreeMap::new();
    let mut by_path = BTreeMap::new();
    let mut manifest_bytes=0usize;
    for n in package.child("manifest")?.elements() {
        if n.name != "item" {
            return Err(err("Unexpected manifest element"));
        }
        let id = attr(n, "id")?.to_owned();
        let path = resolve(&opf, attr(n, "href")?, false)?;
        let media = attr(n, "media-type")?.to_owned();
        manifest_bytes=manifest_bytes.saturating_add(id.len()).saturating_add(path.len()).saturating_add(media.len());
        if path.len()>ART_FIELD_MAX || id.len()>ART_FIELD_MAX || media.len()>ART_FIELD_MAX || manifest_bytes>MANIFEST_META_MAX {
            return Err(err("EPUB manifest metadata exceeds safe limits"));
        }
        if !a.files.contains(&path)
            || items.contains_key(&id)
            || by_path.insert(path.clone(), media.clone()).is_some()
        {
            return Err(err("Missing or duplicate manifest resource"));
        }
        if n.attr("properties").is_some_and(|p| {
            p.split_whitespace()
                .any(|x| matches!(x, "scripted" | "remote-resources"))
        }) {
            return Err(err("Active or remote EPUB item"));
        }
        items.insert(id, Item { path, media });
    }
    let mut chapters = Vec::new();
    let mut budget=ExtractionBudget::default();
    let mut seen = BTreeSet::new();
    for n in package.child("spine")?.elements() {
        if n.name != "itemref" {
            return Err(err("Unexpected spine element"));
        }
        let id = attr(n, "idref")?;
        if !seen.insert(id.to_owned()) {
            return Err(err("Duplicate spine reference"));
        }
        let item = items
            .get(id)
            .ok_or_else(|| err("Spine ID not in manifest"))?;
        if item.media != "application/xhtml+xml" {
            return Err(err("Only XHTML spine items supported"));
        }
        let linear = match n.attr("linear") {
            None | Some("yes") => true,
            Some("no") => false,
            _ => return Err(err("Invalid spine linear attribute")),
        };
        let html = a.xml(&item.path, true)?;
        if html.name != "html" {
            return Err(err("Chapter must be XHTML"));
        }
        let body = html.child("body")?;
        let heading = first_heading(body);
        let mut extract = Extract {
            path: &item.path,
            manifest: &by_path,
            budget: &mut budget,
            blocks: Vec::new(),
            art: Vec::new(),
            pending: String::new(),
            stripped_external_links: 0,
        };
        extract.walk(&html)?;
        extract.flush()?;
        if extract.blocks.is_empty() && extract.art.is_empty() {
            return Err(err("Chapter has no readable text or art"));
        }
        chapters.push(Chapter {
            manifest_id: id.to_owned(),
            path: item.path.clone(),
            linear,
            heading,
            text_blocks: extract.blocks,
            stripped_external_links: extract.stripped_external_links,
            art: extract.art,
        });
    }
    if chapters.is_empty() {
        return Err(err("EPUB spine empty"));
    }
    let artwork = by_path
        .into_iter()
        .filter(|(_, m)| is_art(m))
        .map(|(path, media_type)| Artwork { path, media_type })
        .collect();
    Ok(Edition {
        original_sha256: digest_hex(bytes),
        original_bytes: bytes.len(),
        title: one(metadata_node, "title"),
        creators: metadata(metadata_node, "creator"),
        language: one(metadata_node, "language"),
        rights_statement: one(metadata_node, "rights"),
        edition_identifier: one(metadata_node, "identifier"),
        age_suggestion: None,
        chapters,
        artwork,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};
    const CONTAINER: &str = r#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OPS/book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
    const OPF: &str = r#"<package xmlns="http://www.idpf.org/2007/opf"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Fictional test edition</dc:title><dc:creator>Test Writer</dc:creator><dc:identifier>synthetic:test</dc:identifier></metadata><manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/><item id="b" href="b.xhtml" media-type="application/xhtml+xml"/><item id="art" href="images/a.png" media-type="image/png"/></manifest><spine><itemref idref="b"/><itemref idref="a"/></spine></package>"#;
    fn fixture(opf: &str, a: &str, b: &str, art: bool, extra: Option<&str>) -> Vec<u8> {
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        let o = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for (name, data) in [
            ("mimetype", b"application/epub+zip".as_slice()),
            ("META-INF/container.xml", CONTAINER.as_bytes()),
            ("OPS/book.opf", opf.as_bytes()),
            ("OPS/a.xhtml", a.as_bytes()),
            ("OPS/b.xhtml", b.as_bytes()),
        ] {
            w.start_file(name, o).unwrap();
            w.write_all(data).unwrap();
        }
        if art {
            w.start_file("OPS/images/a.png", o).unwrap();
            w.write_all(b"synthetic metadata-only").unwrap();
        }
        if let Some(name) = extra {
            w.start_file(name, o).unwrap();
            w.write_all(b"unsafe").unwrap();
        }
        w.finish().unwrap().into_inner()
    }
    const A:&str="<html><head><title>Not reading text</title></head><body><h1>First listed</h1><p>One &amp; two</p><img src=\"images/a.png\" alt=\"Drawing\"/><p>After art</p></body></html>";
    const B: &str = "<html><body><h1>Spine first</h1><p>Opening</p></body></html>";
    #[test]
    fn actual_repeated_art_markers_at_boundary() {
        let chapter = |n| format!("<html><body>{}</body></html>",
            "<img src=\"images/a.png\" alt=\"repeat\"/>".repeat(n));
        let at=inspect_epub(&fixture(OPF,A,&chapter(ART_PER_CHAPTER),true,None)).unwrap();
        assert_eq!(at.chapters[0].art.len(),ART_PER_CHAPTER);
        let over=inspect_epub(&fixture(OPF,A,&chapter(ART_PER_CHAPTER+1),true,None)).unwrap_err();
        assert!(over.contains("artwork metadata"));
        let too_long=format!("<html><body><img src=\"images/a.png\" alt=\"{}\"/></body></html>","x".repeat(ART_FIELD_MAX+1));
        assert!(inspect_epub(&fixture(OPF,A,&too_long,true,None)).unwrap_err().contains("artwork metadata"));
    }
    #[test]
    fn ordered_text_and_art_no_repagination() {
        let long = format!(
            "<html><body><h1>Spine first</h1>{}</body></html>",
            (0..100)
                .map(|i| format!("<p>Paragraph {i}</p>"))
                .collect::<String>()
        );
        let bytes = fixture(OPF, A, &long, true, None);
        let before = bytes.clone();
        let e = inspect_epub(&bytes).unwrap();
        assert_eq!(bytes, before);
        assert_eq!(e.original_sha256, digest_hex(&bytes));
        assert_eq!(e.original_bytes, bytes.len());
        assert_eq!(e.title.as_deref(), Some("Fictional test edition"));
        assert!(e.age_suggestion.is_none() && e.rights_statement.is_none());
        assert_eq!(e.chapters[0].manifest_id, "b");
        assert_eq!(e.chapters[0].text_blocks.len(), 101);
        assert_eq!(e.chapters[0].text_blocks[100], "Paragraph 99");
        assert_eq!(
            e.chapters[1].text_blocks,
            ["First listed", "One & two", "After art"]
        );
        assert_eq!(e.chapters[1].art[0].after_text_blocks, 2);
        assert_eq!(e.artwork[0].path, "OPS/images/a.png");
    }
    #[test]
    fn missing_resources_ids_and_external_rejected() {
        assert!(inspect_epub(&fixture(OPF, A, B, false, None)).is_err());
        assert!(inspect_epub(&fixture(
            &OPF.replace("id=\"b\"", "id=\"a\""),
            A,
            B,
            true,
            None
        ))
        .is_err());
        assert!(inspect_epub(&fixture(
            &OPF.replace("idref=\"b\"", "idref=\"missing\""),
            A,
            B,
            true,
            None
        ))
        .is_err());
        assert!(inspect_epub(&fixture(
            &OPF.replace("a.xhtml", "https://example.invalid/a"),
            A,
            B,
            true,
            None
        ))
        .is_err());
        assert!(inspect_epub(&fixture(
            OPF,
            &A.replace("images/a.png", "../escape.png"),
            B,
            true,
            None
        ))
        .is_err());
        assert!(inspect_epub(&fixture(
            OPF,
            &A.replace("images/a.png", "%2E%2E/%2E%2E/escape"),
            B,
            true,
            None
        ))
        .is_err());
        assert!(inspect_epub(&fixture(OPF, A, B, true, Some("../bad"))).is_err());
    }
    #[test]
    fn active_and_duplicate_zip_rejected() {
        assert!(inspect_epub(&fixture(
            OPF,
            &A.replace("<p>After art", "<script>alert(1)</script><p>After art"),
            B,
            true,
            None
        ))
        .is_err());
        assert!(inspect_epub(&fixture(
            OPF,
            &A.replace("<img ", "<img onload=\"x\" "),
            B,
            true,
            None
        ))
        .is_err());
        assert!(inspect_epub(&fixture(OPF, A, B, true, Some("OPS/A.xhtml"))).is_err());
        // Duplicate raw central name + local name, rather than relying on
        // ZipWriter's own duplicate-name rejection.
        let mut bytes = fixture(OPF, A, B, true, Some("OPS/c.xhtml"));
        for i in 0..bytes.len() - 11 {
            if bytes.get(i..i + 11) == Some(b"OPS/c.xhtml") {
                bytes[i + 4] = b'a';
            }
        }
        assert!(inspect_epub(&bytes).is_err());
    }
    #[test]
    fn inert_raster_cover_and_active_svg_denials() {
        let wrap = r#"<html><body><svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" height="100%" width="100%" viewBox="0 0 100 200"><image height="200" width="100" xlink:href="images/a.png"/></svg></body></html>"#;
        let e = inspect_epub(&fixture(OPF, wrap, B, true, None)).unwrap();
        assert_eq!(e.chapters[1].art[0].path, "OPS/images/a.png");
        assert!(e.chapters[1].text_blocks.is_empty());
        for bad in [
            wrap.replace("images/a.png", "https://example.invalid/cover.png"),
            wrap.replace("<image", "<foreignObject/><image"),
            wrap.replace("<image", "<script/><image"),
            wrap.replace("<image", "<image onload=\"x\""),
            wrap.replace("<image", "<image style=\"fill:red\""),
            wrap.replace("xlink:href=", "href=\"images/a.png\" xlink:href="),
        ] {
            assert!(inspect_epub(&fixture(OPF, &bad, B, true, None)).is_err());
        }
    }
    #[test]
    fn zip_symlink_ratio_and_entry_count_bounds() {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let o = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file("mimetype", o).unwrap();
        zip.write_all(b"application/epub+zip").unwrap();
        zip.add_symlink("link", "mimetype", o).unwrap();
        assert!(inspect_epub(&zip.finish().unwrap().into_inner()).is_err());
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("mimetype", o).unwrap();
        zip.write_all(b"application/epub+zip").unwrap();
        zip.start_file(
            "huge",
            SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
        )
        .unwrap();
        zip.write_all(&vec![b'x'; 2_000_000]).unwrap();
        assert!(Archive::open(&zip.finish().unwrap().into_inner()).is_err());
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..=ENTRIES_MAX {
            zip.start_file(format!("entry-{i}"), o).unwrap();
        }
        assert!(central_preflight(&zip.finish().unwrap().into_inner()).is_err());
    }
    #[test]
    fn only_inert_external_http_anchor_text_is_retained() {
        let label="<html><body><p>Go to <a href=\"https://example.invalid/path?q=1\">the site</a>.</p></body></html>";
        let e = inspect_epub(&fixture(OPF, label, B, true, None)).unwrap();
        assert_eq!(e.chapters[1].text_blocks, ["Go to the site."]);
        assert_eq!(e.chapters[1].stripped_external_links, 1);
        assert!(!format!("{e:?}").contains("example.invalid"));
        for bad in [
            "javascript:alert(1)",
            "data:text/plain,x",
            "ftp://example.invalid/",
            "//example.invalid",
            "https://",
            "https://name:pass@example.invalid",
            "https://example.invalid/%zz",
        ] {
            let page = label.replace("https://example.invalid/path?q=1", bad);
            assert!(
                inspect_epub(&fixture(OPF, &page, B, true, None)).is_err(),
                "{bad}"
            );
        }
        assert!(inspect_epub(&fixture(
            OPF,
            &A.replace("images/a.png", "http://example.invalid/art.png"),
            B,
            true,
            None
        ))
        .is_err());
    }
}

#[cfg(test)]
#[test]
fn extracted_metadata_budgets_reject_repeated_references() {
    let mut b=ExtractionBudget::default();
    let path="x".repeat(ART_FIELD_MAX);
    let alt="y".repeat(ART_FIELD_MAX);
    for n in 0..(ART_META_MAX/(ART_FIELD_MAX*2)) {
        b.art(n%ART_PER_CHAPTER,&path,Some(&alt)).unwrap();
    }
    assert!(b.art(0,&path,Some(&alt)).is_err());
    assert!(ExtractionBudget::default().art(ART_PER_CHAPTER,"a",None).is_err());
    assert!(ExtractionBudget::default().art(0,&"x".repeat(ART_FIELD_MAX+1),None).is_err());
    let mut count=ExtractionBudget::default();
    for n in 0..ART_MARKERS_MAX {count.art(n%ART_PER_CHAPTER,"a",None).unwrap();}
    assert!(count.art(0,"a",None).is_err());
    let mut text=ExtractionBudget::default();
    text.text(TEXT_BYTES_MAX).unwrap(); assert!(text.text(1).is_err());
}
