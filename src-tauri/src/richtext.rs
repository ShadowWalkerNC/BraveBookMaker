//! Minimal, safe story markup tokenizer shared by EPUB and PDF exporters.
//! Supports `# Heading`, `**bold**`, and `*italic*` without passing raw HTML.

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum RunKind {
    Plain,
    Bold,
    Italic,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TextRun {
    pub kind: RunKind,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Block {
    Heading(Vec<TextRun>),
    Paragraph(Vec<TextRun>),
}

pub(crate) fn parse_blocks(input: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    for raw_line in input.lines() {
        let trimmed = raw_line.trim_end();
        if trimmed.trim().is_empty() {
            continue;
        }
        if let Some(heading) = trimmed.strip_prefix("# ") {
            let content = heading.trim();
            if !content.is_empty() {
                blocks.push(Block::Heading(parse_inline(content)));
            }
        } else {
            blocks.push(Block::Paragraph(parse_inline(trimmed)));
        }
    }
    blocks
}

pub(crate) fn parse_inline(text: &str) -> Vec<TextRun> {
    let mut runs = Vec::new();
    let mut buf = String::new();
    let bytes = text.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        // Bold: **...**
        if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            if let Some(rel_end) = text[i + 2..].find("**") {
                let inner = &text[i + 2..i + 2 + rel_end];
                if !inner.is_empty() {
                    if !buf.is_empty() {
                        runs.push(TextRun {
                            kind: RunKind::Plain,
                            text: std::mem::take(&mut buf),
                        });
                    }
                    runs.push(TextRun {
                        kind: RunKind::Bold,
                        text: inner.to_string(),
                    });
                    i += 2 + rel_end + 2;
                    continue;
                }
            }
        }
        // Italic: *...*
        if bytes[i] == b'*' {
            if let Some(rel_end) = text[i + 1..].find('*') {
                let inner = &text[i + 1..i + 1 + rel_end];
                if !inner.is_empty() && !inner.starts_with(' ') {
                    if !buf.is_empty() {
                        runs.push(TextRun {
                            kind: RunKind::Plain,
                            text: std::mem::take(&mut buf),
                        });
                    }
                    runs.push(TextRun {
                        kind: RunKind::Italic,
                        text: inner.to_string(),
                    });
                    i += 1 + rel_end + 1;
                    continue;
                }
            }
        }
        let ch = text[i..].chars().next().unwrap();
        buf.push(ch);
        i += ch.len_utf8();
    }

    if !buf.is_empty() {
        runs.push(TextRun {
            kind: RunKind::Plain,
            text: buf,
        });
    }
    runs
}
