import { describe, expect, it } from "vitest";
import { parseStoryBlocks, serializeStoryDom } from "./richtext";

function buildDomFromMarkdown(markdown: string): HTMLDivElement {
  const root = document.createElement("div");
  for (const block of parseStoryBlocks(markdown)) {
    const el = document.createElement(block.type === "heading" ? "h3" : "p");
    for (const run of block.runs) {
      if (run.kind === "plain") {
        el.appendChild(document.createTextNode(run.text));
      } else {
        const mark = document.createElement(run.kind === "bold" ? "strong" : "em");
        mark.textContent = run.text;
        el.appendChild(mark);
      }
    }
    root.appendChild(el);
  }
  return root;
}

describe("parseStoryBlocks", () => {
  it("parses headings, bold, and italic without dropping plain text", () => {
    const blocks = parseStoryBlocks("# Chapter One\nOnce upon a **brave** *day*.");
    expect(blocks).toEqual([
      { type: "heading", runs: [{ kind: "plain", text: "Chapter One" }] },
      {
        type: "paragraph",
        runs: [
          { kind: "plain", text: "Once upon a " },
          { kind: "bold", text: "brave" },
          { kind: "plain", text: " " },
          { kind: "italic", text: "day" },
          { kind: "plain", text: "." },
        ],
      },
    ]);
  });

  it("keeps math expressions and literal angle brackets as plain text", () => {
    const blocks = parseStoryBlocks("2 < 3 and x < y\n<script>literal</script>");
    expect(blocks).toEqual([
      { type: "paragraph", runs: [{ kind: "plain", text: "2 < 3 and x < y" }] },
      { type: "paragraph", runs: [{ kind: "plain", text: "<script>literal</script>" }] },
    ]);
  });
});

describe("serializeStoryDom", () => {
  it("serializes headings, paragraphs, bold, italic, div, and br cleanly", () => {
    const root = document.createElement("div");
    root.innerHTML =
      "<h3>Chapter One</h3>" +
      "<p>Hello <strong>bold</strong> and <b>b</b>, <em>italic</em> and <i>i</i>.</p>" +
      "<div>Line one<br>Line two<br></div>";

    expect(serializeStoryDom(root)).toBe(
      "# Chapter One\nHello **bold** and **b**, *italic* and *i*.\nLine one\nLine two",
    );
  });

  it("flattens nested strong/em without leaking stray asterisks", () => {
    const root = document.createElement("div");
    root.innerHTML =
      "<p><strong><em>Both bold and italic</em></strong> and <em><b>also both</b></em>.</p>";

    const serialized = serializeStoryDom(root);
    expect(serialized).toBe("**Both bold and italic** and **also both**.");
    expect(serialized).not.toContain("***");
    const reparsed = parseStoryBlocks(serialized);
    expect(reparsed).toEqual([
      {
        type: "paragraph",
        runs: [
          { kind: "bold", text: "Both bold and italic" },
          { kind: "plain", text: " and " },
          { kind: "bold", text: "also both" },
          { kind: "plain", text: "." },
        ],
      },
    ]);
  });

  it("normalizes leading and trailing spaces outside inline markers", () => {
    const root = document.createElement("div");
    root.innerHTML = "<p>Once<strong> upon </strong>a<em> quiet </em>night.</p>";

    expect(serializeStoryDom(root)).toBe("Once **upon** a *quiet* night.");
  });

  it("round-trips with parseStoryBlocks across headings, inline marks, and plain text", () => {
    const samples = [
      "# Morning Light\nThe **little** fox *ran* home.\n2 < 3 stones on the path.",
      "# Chapter Two\n**Bold start** and *soft ending*.",
      "Single plain paragraph without heading.",
    ];
    for (const sample of samples) {
      const dom = buildDomFromMarkdown(sample);
      const serialized = serializeStoryDom(dom);
      expect(serialized).toBe(sample);
      expect(parseStoryBlocks(serialized)).toEqual(parseStoryBlocks(sample));
    }
  });
});
