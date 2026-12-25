// @vitest-environment node
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

// PR1 accessibility contract, enforced against the shipped stylesheet:
// 18px body text, 48px primary actions, visible focus.
const css = readFileSync(
  join(dirname(fileURLToPath(import.meta.url)), "..", "app.css"),
  "utf8",
);

describe("accessibility stylesheet contract", () => {
  it("sets 18px body text", () => {
    expect(css).toMatch(/html\s*\{[^}]*font-size:\s*18px/s);
    expect(css).toMatch(/body\s*\{[^}]*font-size:\s*1rem/s);
  });

  it("gives primary actions a 48px minimum", () => {
    expect(css).toMatch(/\.btn\s*\{[^}]*min-height:\s*48px/s);
    expect(css).toMatch(/\.field input,\s*\.field select\s*\{[^}]*min-height:\s*48px/s);
  });

  it("shows a visible focus indicator", () => {
    expect(css).toMatch(/:focus-visible\s*\{[^}]*outline:\s*3px solid/s);
    expect(css).toMatch(/\.skip-link/);
  });

  it("reflows narrow viewports (200% zoom)", () => {
    expect(css).toMatch(/@media\s*\(max-width:\s*40rem\)/);
    expect(css).toMatch(/repeat\(auto-fill,\s*minmax\(16rem,\s*1fr\)\)/);
  });
});

// Must-fix slice 1 stylesheet contract: reachable reader controls, flat cover
// uses the book cover color, 3D hint never blocks page turns.
describe("must-fix slice 1 stylesheet contract", () => {
  it("sticks the reader control bar to the viewport top", () => {
    expect(css).toMatch(/\.reader-nav\s*\{[^}]*position:\s*sticky/s);
    expect(css).toMatch(/\.reader-nav\s*\{[^}]*top:\s*0\.5rem/s);
  });

  it("paints the flat cover with the book cover color", () => {
    expect(css).toMatch(/\.reader-cover\s*\{[^}]*background:\s*var\(--cover-color/s);
    expect(css).toMatch(/\.reader-cover-title\s*\{[^}]*color:\s*#fffdf8/s);
  });

  it("floats the 3D page-turn hint without intercepting input", () => {
    expect(css).toMatch(/\.reader3d-hint\s*\{[^}]*pointer-events:\s*none/s);
  });

  it("keeps general full-bleed art edge-to-edge and Quiet Page uncropped, with accurate covers and heading focus", () => {
    // The general full-bleed style remains available outside the accessible
    // Quiet Page reading view. Anchor the selector to avoid matching its override.
    expect(css).toMatch(
      /^\.reader-layout-full-bleed\.has-art\s+\.reader-art\s*\{[^}]*position:\s*absolute/sm,
    );
    expect(css).toMatch(
      /^\.reader-layout-full-bleed\.has-art\s+\.reader-art img\s*\{[^}]*object-fit:\s*cover/sm,
    );
    // Quiet Page must keep all original art, prose, and captions visible.
    expect(css).toMatch(
      /^\.quiet-sheet\.reader-layout-full-bleed\.has-art\s*\{[^}]*overflow:\s*visible/sm,
    );
    expect(css).toMatch(
      /^\.quiet-sheet\.reader-layout-full-bleed\.has-art\s+\.reader-art\s*\{[^}]*position:\s*static/sm,
    );
    expect(css).toMatch(
      /^\.quiet-sheet\.reader-layout-full-bleed\.has-art\s+\.reader-art img\s*\{[^}]*object-fit:\s*contain/sm,
    );
    expect(css).toMatch(
      /^\.quiet-sheet\.reader-layout-full-bleed\.has-art\s+\.reader-art figcaption\s*\{[^}]*display:\s*block/sm,
    );
    expect(css).toMatch(/\.book-card-cover\s*\{[^}]*aspect-ratio:\s*var\(--trim-aspect/s);
    expect(css).toMatch(/\.cover-preview-card\s*\{[^}]*aspect-ratio:\s*var\(--trim-aspect/s);
    expect(css).toMatch(/h2\[tabindex="-1"\]:focus\s*\{[^}]*outline:\s*none/s);
  });

  it("separates alt text and visible caption fields in art-top without overlapping grid cells", () => {
    expect(css).not.toMatch(/\.builder-spread\.layout-art-top\s+\.alt-field\s*\{[^}]*grid-row:\s*2/s);
    expect(css).toMatch(
      /\.builder-spread\.layout-art-top\s+\.art-meta-fields\s*\{[^}]*grid-column:\s*2;\s*grid-row:\s*2/s,
    );
    expect(css).toMatch(
      /\.art-meta-fields\s*\{[^}]*grid-template-columns:\s*repeat\(auto-fit,\s*minmax\(12rem,\s*1fr\)\)/s,
    );
    expect(css).toMatch(/@media\s*\(max-width:\s*40rem\)\s*\{[\s\S]*\.art-meta-fields[\s\S]*grid-template-columns:\s*1fr/);
  });
});

// Compact Builder physically clipped Save when a minimum-size editor exceeded
// its flex allocation. CSS contract (not browser geometry): only editable
// content may shrink and scroll; the action footer is an independent row.
it("reserves the compact builder Save row and bounds only the editor",()=>{
  const compact=css.slice(css.lastIndexOf("@media (max-height:760px)"));
  expect(compact).toMatch(/\.is-builder \.builder-tabpanel \.editor-body\s*\{[^}]*min-height:\s*0[^}]*overflow:\s*hidden/s);
  expect(compact).toMatch(/\.is-builder \.builder-tabpanel \.wysiwyg-editor\s*\{[^}]*min-height:\s*0[^}]*overflow-y:\s*auto/s);
  expect(compact).toMatch(/\.is-builder \.builder-tabpanel \.editor-footer\s*\{[^}]*flex-shrink:\s*0/s);
  expect(compact).toMatch(/\.is-builder \.builder-tabpanel \.editor-footer \.btn\s*\{[^}]*min-height:\s*32px/s);
});
