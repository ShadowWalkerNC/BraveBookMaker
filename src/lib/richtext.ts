/**
 * Pure, safe story-text tokenizer shared by the Book Builder preview and Reader.
 * Supports `# Heading`, `**bold**`, and `*italic*` without using `{@html}`.
 */

export type RunKind = "plain" | "bold" | "italic";

export interface TextRun {
  kind: RunKind;
  text: string;
}

export type StoryBlock =
  | { type: "heading"; runs: TextRun[] }
  | { type: "paragraph"; runs: TextRun[] };

export function parseInline(text: string): TextRun[] {
  const runs: TextRun[] = [];
  let buf = "";
  let i = 0;

  while (i < text.length) {
    if (text[i] === "*" && text[i + 1] === "*") {
      const end = text.indexOf("**", i + 2);
      if (end > i + 2) {
        if (buf) {
          runs.push({ kind: "plain", text: buf });
          buf = "";
        }
        runs.push({ kind: "bold", text: text.slice(i + 2, end) });
        i = end + 2;
        continue;
      }
    }
    if (text[i] === "*") {
      const end = text.indexOf("*", i + 1);
      if (end > i + 1 && text[i + 1] !== " ") {
        if (buf) {
          runs.push({ kind: "plain", text: buf });
          buf = "";
        }
        runs.push({ kind: "italic", text: text.slice(i + 1, end) });
        i = end + 1;
        continue;
      }
    }
    buf += text[i];
    i += 1;
  }

  if (buf) {
    runs.push({ kind: "plain", text: buf });
  }
  return runs;
}

export function parseStoryBlocks(input: string): StoryBlock[] {
  const blocks: StoryBlock[] = [];
  for (const rawLine of input.split(/\r?\n/)) {
    const trimmed = rawLine.trimEnd();
    if (!trimmed.trim()) continue;
    if (trimmed.startsWith("# ")) {
      const content = trimmed.slice(2).trim();
      if (content) {
        blocks.push({ type: "heading", runs: parseInline(content) });
      }
    } else {
      blocks.push({ type: "paragraph", runs: parseInline(trimmed) });
    }
  }
  return blocks;
}

interface InlineSegment {
  text: string;
  kind: RunKind;
}

const BLOCK_TAGS = new Set(["P", "DIV", "H1", "H2", "H3", "H4", "H5", "H6", "LI", "BLOCKQUOTE"]);
const HEADING_TAGS = new Set(["H1", "H2", "H3", "H4", "H5", "H6"]);

function effectiveKind(bold: boolean, italic: boolean): RunKind {
  // Rust/TS parseInline is flat (non-nested), so flatten bold+italic to bold
  // rather than emitting nested *** markers that would leak literal asterisks.
  if (bold) return "bold";
  if (italic) return "italic";
  return "plain";
}

function collectInlineLines(
  node: Node,
  bold: boolean,
  italic: boolean,
  lines: InlineSegment[][],
): void {
  if (node.nodeType === 3) {
    const raw = (node.textContent ?? "")
      .replace(/\u200B/g, "")
      .replace(/\u00A0/g, " ");
    if (!raw) return;
    const parts = raw.split(/\r?\n/);
    const kind = effectiveKind(bold, italic);
    for (let i = 0; i < parts.length; i += 1) {
      if (i > 0) {
        lines.push([]);
      }
      if (parts[i]) {
        lines[lines.length - 1].push({ text: parts[i], kind });
      }
    }
    return;
  }

  if (node.nodeType !== 1) return;
  const el = node as HTMLElement;
  const tag = el.tagName.toUpperCase();

  if (tag === "BR") {
    lines.push([]);
    return;
  }

  let nextBold = bold;
  let nextItalic = italic;
  if (tag === "B" || tag === "STRONG") nextBold = true;
  if (tag === "I" || tag === "EM") nextItalic = true;
  if (el.style) {
    const fw = el.style.fontWeight;
    if (fw === "bold" || fw === "bolder" || (fw !== "" && Number(fw) >= 600)) {
      nextBold = true;
    }
    if (el.style.fontStyle === "italic") {
      nextItalic = true;
    }
  }

  for (let i = 0; i < el.childNodes.length; i += 1) {
    collectInlineLines(el.childNodes[i], nextBold, nextItalic, lines);
  }
}

function serializeInlineSegments(segments: InlineSegment[]): string {
  const merged: InlineSegment[] = [];
  for (const seg of segments) {
    if (!seg.text) continue;
    const prev = merged[merged.length - 1];
    if (prev && prev.kind === seg.kind) {
      prev.text += seg.text;
    } else {
      merged.push({ text: seg.text, kind: seg.kind });
    }
  }

  let out = "";
  for (const seg of merged) {
    if (seg.kind === "plain") {
      out += seg.text;
      continue;
    }
    const leadingMatch = seg.text.match(/^\s+/);
    const trailingMatch = seg.text.match(/\s+$/);
    const leading = leadingMatch ? leadingMatch[0] : "";
    const trailing = trailingMatch ? trailingMatch[0] : "";
    const core = seg.text.slice(leading.length, seg.text.length - trailing.length);
    if (!core) {
      out += seg.text;
      continue;
    }
    // Strip any stray literal asterisks inside formatted text if needed? No, preserve text unless empty;
    // since flat markers are used, bold -> **core**, italic -> *core*.
    const marker = seg.kind === "bold" ? "**" : "*";
    out += `${leading}${marker}${core}${marker}${trailing}`;
  }
  return out;
}

function hasBlockChild(el: HTMLElement): boolean {
  for (let i = 0; i < el.childNodes.length; i += 1) {
    const child = el.childNodes[i];
    if (child.nodeType === 1 && BLOCK_TAGS.has((child as HTMLElement).tagName.toUpperCase())) {
      return true;
    }
  }
  return false;
}

function serializeBlockElement(el: HTMLElement, outLines: string[]): void {
  const tag = el.tagName.toUpperCase();
  if (hasBlockChild(el)) {
    walkChildrenForBlocks(el, outLines);
    return;
  }

  const lines: InlineSegment[][] = [[]];
  for (let i = 0; i < el.childNodes.length; i += 1) {
    collectInlineLines(el.childNodes[i], false, false, lines);
  }

  // Browsers place a trailing sentinel <br> inside editable blocks (e.g. <p><br></p> or <p>Hi<br></p>).
  const lastChild = el.lastChild;
  if (
    lastChild &&
    lastChild.nodeType === 1 &&
    (lastChild as HTMLElement).tagName.toUpperCase() === "BR" &&
    lines.length > 1 &&
    lines[lines.length - 1].length === 0
  ) {
    lines.pop();
  }

  const isHeading = HEADING_TAGS.has(tag);
  for (const segs of lines) {
    const text = serializeInlineSegments(segs).trimEnd();
    if (isHeading) {
      const trimmed = text.trim();
      outLines.push(trimmed ? `# ${trimmed}` : "");
    } else {
      outLines.push(text);
    }
  }
}

function walkChildrenForBlocks(container: HTMLElement, outLines: string[]): void {
  let inlineAcc: InlineSegment[][] = [[]];
  let hasInlineAcc = false;

  const flushInlineAcc = () => {
    if (!hasInlineAcc) return;
    for (const segs of inlineAcc) {
      outLines.push(serializeInlineSegments(segs).trimEnd());
    }
    inlineAcc = [[]];
    hasInlineAcc = false;
  };

  for (let i = 0; i < container.childNodes.length; i += 1) {
    const child = container.childNodes[i];
    if (child.nodeType === 1) {
      const el = child as HTMLElement;
      const tag = el.tagName.toUpperCase();
      if (BLOCK_TAGS.has(tag)) {
        flushInlineAcc();
        serializeBlockElement(el, outLines);
        continue;
      }
      if (tag === "BR") {
        // Trailing sentinel <br> at the very end of the container after text
        const isLast = i === container.childNodes.length - 1;
        if (isLast && hasInlineAcc && inlineAcc[inlineAcc.length - 1].length > 0) {
          continue;
        }
        hasInlineAcc = true;
        inlineAcc.push([]);
        continue;
      }
    }
    hasInlineAcc = true;
    collectInlineLines(child, false, false, inlineAcc);
  }
  flushInlineAcc();
}

/**
 * Serialize a contenteditable DOM tree back into Pagemaster's canonical
 * `# Heading` / `**bold**` / `*italic*` story format.
 */
export function serializeStoryDom(root: HTMLElement): string {
  const outLines: string[] = [];
  walkChildrenForBlocks(root, outLines);

  // Drop trailing empty lines created by browser sentinel <br> or empty trailing block
  // only when the whole document has no non-whitespace content, or keep internal blank lines.
  while (outLines.length > 0 && outLines[outLines.length - 1] === "") {
    outLines.pop();
  }
  return outLines.join("\n");
}
