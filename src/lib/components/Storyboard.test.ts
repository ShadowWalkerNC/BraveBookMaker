import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import type { Book, BookWithPages, Page } from "../types";
import { COVER_COLORS, PAGE_LAYOUTS } from "../types";

vi.mock("svelte", () =>
  vi.importActual<typeof import("svelte")>("../../../node_modules/svelte/src/index-client.js"),
);
vi.mock("svelte/internal/init-operations", () =>
  vi.importActual("../../../node_modules/svelte/src/internal/init-operations.js"),
);

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(() => Promise.resolve(() => {})),
}));

vi.mock("../api", () => ({
  getBook: vi.fn(),
  savePage: vi.fn(),
  updateBook: vi.fn(),
  pickCoverImage: vi.fn(),
  removeCoverImage: vi.fn(),
  readCoverImage: vi.fn(),
  pickPageImage: vi.fn(),
  removePageImage: vi.fn(),
  readPageImage: vi.fn(),
  pickPageAudio: vi.fn(),
  savePageAudioBytes: vi.fn(),
  removePageAudio: vi.fn(),
  readPageAudio: vi.fn(),
  listOfflineVoices: vi.fn(),
  generatePageTts: vi.fn(),
  addPage: vi.fn(),
  deletePage: vi.fn(),
  reorderPage: vi.fn(),
  movePage: vi.fn(),
  pickManuscriptText: vi.fn(),
  applyManuscriptPages: vi.fn(),
  pickArtBatch: vi.fn(),
  assignArtFromTray: vi.fn(),
  clearArtTray: vi.fn(() => Promise.resolve()),
  exportPdf: vi.fn(),
  preflightPdf: vi.fn(),
  getStudioConfig: vi.fn(() =>
    Promise.resolve({
      enabled: false,
      provider: "disabled",
      model: "",
      character_sheet: "",
      default_rights: "unverified-private",
      content_notice: "",
      updated_at: "0",
    }),
  ),
  saveStudioConfig: vi.fn(),
  listScenePrompts: vi.fn(() => Promise.resolve([])),
  saveScenePrompt: vi.fn(),
  estimateIllustrationJob: vi.fn(),
  listNarrationStatus: vi.fn(() => Promise.resolve([])),
  reviewSceneReferenceBoard: vi.fn(() => Promise.reject(new Error("Review only"))),
  exportEpub: vi.fn(),
  exportBackup: vi.fn(),
  setDirtyState: vi.fn(() => Promise.resolve()),
  confirmClose: vi.fn(() => Promise.resolve()),
}));

import * as api from "../api";
import Storyboard from "./Storyboard.svelte";

const mockedApi = vi.mocked(api);

const mounted: Array<{ app: ReturnType<typeof mount>; host: HTMLElement }> = [];

function makeBook(overrides: Partial<Book> = {}): Book {
  return {
    id: "book-1",
    title: "Starry Meadow",
    author: "Nate",
    age_band: "4-7",
    page_count: 4,
    written_pages: 4,
    trim: "square-8x8",
    cover_color: "#8c3f1d",
    cover_image: null,
    cover_alt: "",
    dedication: "",
    credits: "",
    is_sample: false,
    created_at: "100",
    updated_at: "200",
    ...overrides,
  };
}

function makePages(count = 4, overrides: Partial<Page> = {}): Page[] {
  return Array.from({ length: count }, (_, idx) => ({
    id: `page-${idx + 1}`,
    position: idx + 1,
    text: `Story page ${idx + 1}.`,
    text_align: "left" as const,
    font_size: "md" as const,
    layout: "art-top" as const,
    image_file: null,
    image_alt: "",
    caption: "",
    image_fit: "contain" as const,
    audio_file: null,
    ...overrides,
  }));
}

async function mountStoryboard(bookWithPages: BookWithPages) {
  mockedApi.getBook.mockResolvedValue(bookWithPages);
  const host = document.createElement("div");
  document.body.appendChild(host);

  const onBack = vi.fn();
  const onRead = vi.fn();
  const app = mount(Storyboard, {
    target: host,
    props: { bookId: bookWithPages.book.id, onBack, onRead },
  });
  mounted.push({ app, host });

  await vi.waitFor(() => {
    flushSync();
    expect(host.querySelector(".builder-title")).not.toBeNull();
  });

  return { host, onBack, onRead };
}

beforeEach(() => {
  vi.clearAllMocks();
  HTMLElement.prototype.scrollIntoView = vi.fn();
  mockedApi.setDirtyState.mockResolvedValue(undefined);
  mockedApi.readCoverImage.mockResolvedValue(null);
  mockedApi.readPageImage.mockResolvedValue(null);
  mockedApi.readPageAudio.mockResolvedValue(null);
  mockedApi.listOfflineVoices.mockResolvedValue([]);
});

afterEach(() => {
  while (mounted.length > 0) {
    const entry = mounted.pop()!;
    unmount(entry.app);
    entry.host.remove();
  }
});

describe("Storyboard", () => {
  it("switches all 4 page layouts live on .builder-spread and saves selected layout", async () => {
    const pages = makePages(4);
    const { host } = await mountStoryboard({ book: makeBook(), pages });

    const spread = host.querySelector(".builder-spread")!;
    const select = host.querySelector("#page-layout") as HTMLSelectElement;
    expect(spread.classList.contains("layout-art-top")).toBe(true);

    for (const layout of PAGE_LAYOUTS) {
      select.value = layout;
      select.dispatchEvent(new Event("change", { bubbles: true }));
      flushSync();
      expect(spread.classList.contains(`layout-${layout}`)).toBe(true);
    }

    // Choose side-by-side and save
    select.value = "side-by-side";
    select.dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();

    const savedPage: Page = { ...pages[0], layout: "side-by-side" };
    mockedApi.savePage.mockResolvedValue(savedPage);

    const saveBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Save page"),
    )!;
    saveBtn.click();

    await vi.waitFor(() => {
      expect(mockedApi.savePage).toHaveBeenCalledWith(
        expect.objectContaining({
          id: "book-1",
          page_id: "page-1",
          layout: "side-by-side",
        }),
      );
    });
  });

  it("hides Cover & Settings for sample books and validates/saves cover settings in dialog", async () => {
    const sample = await mountStoryboard({
      book: makeBook({ id: "sample-1", is_sample: true }),
      pages: makePages(4),
    });
    expect(
      Array.from(sample.host.querySelectorAll("button")).find((b) =>
        b.textContent?.includes("Cover & Settings"),
      ),
    ).toBeUndefined();

    // Unmount sample and mount editable book
    const { host } = await mountStoryboard({
      book: makeBook(),
      pages: makePages(4),
    });

    const trigger = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Cover & Settings"),
    )!;
    expect(trigger).toBeDefined();
    trigger.click();
    flushSync();

    const dialog = host.querySelector('[role="dialog"]')!;
    expect(dialog).not.toBeNull();
    expect(dialog.getAttribute("aria-modal")).toBe("true");

    const swatches = dialog.querySelectorAll("button.color-swatch");
    expect(swatches.length).toBe(COVER_COLORS.length);

    // Trigger validation error with empty title and markup cover alt
    const titleInput = dialog.querySelector("#cover-book-title") as HTMLInputElement;
    const altInput = dialog.querySelector("#cover-image-alt") as HTMLInputElement;
    const form = dialog.querySelector("form.cover-modal-form") as HTMLFormElement;

    titleInput.value = "   ";
    titleInput.dispatchEvent(new Event("input", { bubbles: true }));
    altInput.value = "<script>bad</script>";
    altInput.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();

    form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    flushSync();

    expect(mockedApi.updateBook).not.toHaveBeenCalled();
    expect(titleInput.getAttribute("aria-invalid")).toBe("true");
    expect(dialog.querySelector("#cover-title-error")?.textContent).toContain("Title is required");
    expect(dialog.querySelector("#cover-alt-error")?.textContent).toContain("plain text");

    // Fix inputs, pick second color swatch, and save
    titleInput.value = "Lantern Meadow";
    titleInput.dispatchEvent(new Event("input", { bubbles: true }));
    altInput.value = "A glowing lantern on green cloth";
    altInput.dispatchEvent(new Event("input", { bubbles: true }));
    (swatches[1] as HTMLButtonElement).click();
    flushSync();

    const updatedBook = makeBook({
      title: "Lantern Meadow",
      cover_color: COVER_COLORS[1],
      cover_alt: "A glowing lantern on green cloth",
    });
    mockedApi.updateBook.mockResolvedValue(updatedBook);

    form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));

    await vi.waitFor(() => {
      flushSync();
      expect(mockedApi.updateBook).toHaveBeenCalledWith({
        id: "book-1",
        title: "Lantern Meadow",
        author: "Nate",
        age_band: "4-7",
        trim: "square-8x8",
        cover_color: COVER_COLORS[1],
        cover_alt: "A glowing lantern on green cloth",
        dedication: "",
        credits: "",
      });
      const submitBtn = dialog.querySelector('button[type="submit"]')!;
      expect(submitBtn.textContent).toContain("Saved");
    });
  });

  it("focuses the WYSIWYG editor and marks .input-invalid when saving an empty page", async () => {
    const pages = makePages(4);
    pages[0] = { ...pages[0], text: "" };
    const { host } = await mountStoryboard({
      book: makeBook({ written_pages: 3 }),
      pages,
    });

    const saveBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Save page"),
    )!;
    saveBtn.click();
    flushSync();

    const editor = host.querySelector("#storyboard-draft") as HTMLDivElement;
    expect(mockedApi.savePage).not.toHaveBeenCalled();
    expect(host.querySelector("#story-field-error")?.textContent).toContain("Page 1 is empty");
    expect(editor.classList.contains("input-invalid")).toBe(true);
    expect(editor.getAttribute("aria-invalid")).toBe("true");
    expect(document.activeElement).toBe(editor);
  });

  it("toggles Fit / Fill image_fit and saves it with the page", async () => {
    const pages = makePages(4);
    pages[0] = { ...pages[0], image_file: "p1.png", image_alt: "Owl", image_fit: "contain" };
    mockedApi.readPageImage.mockResolvedValue("data:image/png;base64,ART");
    const { host } = await mountStoryboard({ book: makeBook(), pages });

    await vi.waitFor(() => {
      flushSync();
      expect(host.querySelector(".art-frame img")).not.toBeNull();
    });
    const img = host.querySelector(".art-frame img")!;
    expect(img.classList.contains("fit-contain")).toBe(true);

    const fillBtn = Array.from(host.querySelectorAll("button")).find(
      (b) => b.textContent?.trim() === "Fill",
    )!;
    fillBtn.click();
    flushSync();
    expect(img.classList.contains("fit-cover")).toBe(true);

    mockedApi.savePage.mockResolvedValue({ ...pages[0], image_fit: "cover" });
    const saveBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Save page"),
    )!;
    saveBtn.click();

    await vi.waitFor(() => {
      expect(mockedApi.savePage).toHaveBeenCalledWith(
        expect.objectContaining({
          id: "book-1",
          page_id: "page-1",
          image_fit: "cover",
        }),
      );
    });
  });

  it("supports Undo/Redo toolbar buttons and resets history on page switch", async () => {
    const pages = makePages(4);
    const { host } = await mountStoryboard({ book: makeBook(), pages });

    const undoBtn = host.querySelector('button[aria-label="Undo"]') as HTMLButtonElement;
    const redoBtn = host.querySelector('button[aria-label="Redo"]') as HTMLButtonElement;
    const editor = host.querySelector("#storyboard-draft") as HTMLDivElement;

    expect(undoBtn.disabled).toBe(true);
    expect(redoBtn.disabled).toBe(true);

    editor.textContent = "Updated first line.";
    editor.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();

    expect(undoBtn.disabled).toBe(false);
    expect(redoBtn.disabled).toBe(true);

    undoBtn.click();
    flushSync();
    expect(editor.textContent).toBe("Story page 1.");
    expect(undoBtn.disabled).toBe(true);
    expect(redoBtn.disabled).toBe(false);

    redoBtn.click();
    flushSync();
    expect(editor.textContent).toBe("Updated first line.");
  });

  it("imports and removes page narration audio via the Read-Aloud Narration bar", async () => {
    const pages = makePages(4);
    mockedApi.pickPageAudio.mockResolvedValue({ ...pages[0], audio_file: "p1-audio.wav" });
    mockedApi.readPageAudio.mockResolvedValue("data:audio/wav;base64,UklGRg==");
    mockedApi.removePageAudio.mockResolvedValue({ ...pages[0], audio_file: null });

    const { host } = await mountStoryboard({ book: makeBook(), pages });
    const importBtn = Array.from(host.querySelectorAll("button")).find(
      (b) => b.textContent?.trim() === "Import Audio",
    )!;
    expect(importBtn).toBeDefined();
    importBtn.click();

    await vi.waitFor(() => {
      flushSync();
      expect(mockedApi.pickPageAudio).toHaveBeenCalledWith("book-1", "page-1");
      expect(host.querySelector(".narration-bar audio")?.getAttribute("src")).toBe(
        "data:audio/wav;base64,UklGRg==",
      );
    });

    const removeBtn = Array.from(host.querySelectorAll("button")).find(
      (b) => b.textContent?.trim() === "Remove Audio",
    )!;
    removeBtn.click();

    await vi.waitFor(() => {
      flushSync();
      expect(mockedApi.removePageAudio).toHaveBeenCalledWith("book-1", "page-1");
      expect(host.querySelector(".narration-bar audio")).toBeNull();
    });
  });

  it("generates offline narration audio via selected Windows voice", async () => {
    const pages = makePages(4);
    mockedApi.listOfflineVoices.mockResolvedValue([
      { name: "Microsoft David Desktop", culture: "en-US", gender: "Male" },
      { name: "Microsoft Zira Desktop", culture: "en-US", gender: "Female" },
    ]);
    mockedApi.generatePageTts.mockResolvedValue({ ...pages[0], audio_file: "p1-audio.wav" });
    mockedApi.readPageAudio.mockResolvedValue("data:audio/wav;base64,UklGRg==");

    const { host } = await mountStoryboard({ book: makeBook(), pages });
    await vi.waitFor(() => {
      flushSync();
      expect(host.querySelector('select[aria-label="Offline voice"]')).not.toBeNull();
    });

    const voiceSelect = host.querySelector('select[aria-label="Offline voice"]') as HTMLSelectElement;
    voiceSelect.value = "Microsoft Zira Desktop";
    voiceSelect.dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();

    const genBtn = Array.from(host.querySelectorAll("button")).find(
      (b) => b.textContent?.trim() === "Generate Voice",
    )!;
    genBtn.click();

    await vi.waitFor(() => {
      flushSync();
      expect(mockedApi.generatePageTts).toHaveBeenCalledWith(
        "book-1",
        "page-1",
        "Microsoft Zira Desktop",
        0,
      );
      expect(host.querySelector(".narration-bar audio")?.getAttribute("src")).toBe(
        "data:audio/wav;base64,UklGRg==",
      );
    });
  });

  it("calls exportBackup when the Backup button is clicked", async () => {
    mockedApi.exportBackup.mockResolvedValue("starry-meadow.pagemaster");
    const { host } = await mountStoryboard({
      book: makeBook(),
      pages: makePages(4),
    });

    const backupBtn = Array.from(host.querySelectorAll("button")).find(
      (b) => b.textContent?.trim() === "Backup",
    )!;
    expect(backupBtn).toBeDefined();
    backupBtn.click();

    await vi.waitFor(() => {
      expect(mockedApi.exportBackup).toHaveBeenCalledWith("book-1");
    });
  });

  it("imports pasted manuscript verbatim atomically and requires art-replace confirmation", async () => {
    const pages = makePages(4, { text: "" });
    pages[0] = { ...pages[0], image_file: "existing.png" };
    const initial: BookWithPages = { book: makeBook({ written_pages: 0 }), pages };
    const updatedAfterApply: BookWithPages = {
      book: makeBook({ written_pages: 2 }),
      pages: [
        { ...pages[0], text: "First page verbatim." },
        { ...pages[1], text: "Second page verbatim!" },
        pages[2],
        pages[3],
      ],
    };
    mockedApi.applyManuscriptPages.mockResolvedValue(updatedAfterApply);
    mockedApi.pickArtBatch.mockResolvedValue([
      { tray_id: "tok-1", name: "p1-new.png", preview_data_uri: "data:image/png;base64,AA==" },
    ]);
    mockedApi.assignArtFromTray.mockResolvedValue(updatedAfterApply);
    const { host } = await mountStoryboard(initial);

    const openBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Import Story & Art"),
    ) as HTMLButtonElement;
    openBtn.click();
    flushSync();

    const textarea = host.querySelector("#intake-manuscript-text") as HTMLTextAreaElement;
    textarea.value = "First page verbatim.\n\nSecond page verbatim!";
    textarea.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();

    const applyBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Apply manuscript to book"),
    ) as HTMLButtonElement;
    expect(applyBtn.disabled).toBe(false);
    applyBtn.click();

    await vi.waitFor(() => {
      flushSync();
      expect(mockedApi.applyManuscriptPages).toHaveBeenCalledWith("book-1", [
        "First page verbatim.",
        "Second page verbatim!",
      ]);
      expect(mockedApi.clearArtTray).toHaveBeenCalledWith("book-1");
    });

    // Reopen and verify replacing existing Page 1 image asks for explicit confirmation.
    openBtn.click();
    flushSync();
    const artTab = Array.from(host.querySelectorAll('[role="tab"]')).find((b) =>
      b.textContent?.includes("Art Tray"),
    ) as HTMLButtonElement;
    artTab.click();
    flushSync();

    const pickBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("+ Pick artwork files"),
    ) as HTMLButtonElement;
    pickBtn.click();

    await vi.waitFor(() => {
      flushSync();
      expect(mockedApi.pickArtBatch).toHaveBeenCalledWith("book-1");
      expect(host.textContent).toContain("p1-new.png");
    });

    const assignBtn = Array.from(host.querySelectorAll(".intake-art-row button")).find(
      (b) => b.textContent?.trim() === "Assign",
    ) as HTMLButtonElement;
    assignBtn.click();
    flushSync();
    expect(mockedApi.assignArtFromTray).not.toHaveBeenCalled();

    const confirmBtn = Array.from(host.querySelectorAll(".intake-art-row button")).find(
      (b) => b.textContent?.trim() === "Confirm replace",
    ) as HTMLButtonElement;
    confirmBtn.click();

    await vi.waitFor(() => {
      expect(mockedApi.assignArtFromTray).toHaveBeenCalledWith("book-1", "tok-1", "page-1");
    });
  });

  it("moves pages via drag-and-drop onto page chips while keeping Move buttons", async () => {
    const pages = makePages(4);
    const reordered: BookWithPages = {
      book: makeBook(),
      pages: [pages[1], pages[2], { ...pages[0], position: 3 }, pages[3]],
    };
    mockedApi.movePage.mockResolvedValue(reordered);

    const { host } = await mountStoryboard({ book: makeBook(), pages });
    const chips = host.querySelectorAll(".page-strip .page-chip");
    expect(chips.length).toBe(4);
    expect(host.querySelector('button[aria-label="Move current page right"]')).not.toBeNull();

    chips[0].dispatchEvent(new Event("dragstart", { bubbles: true }));
    chips[2].dispatchEvent(new Event("dragover", { bubbles: true, cancelable: true }));
    chips[2].dispatchEvent(new Event("drop", { bubbles: true, cancelable: true }));

    await vi.waitFor(() => {
      expect(mockedApi.movePage).toHaveBeenCalledWith("book-1", "page-1", 3);
    });
  });

  it("blocks Save Print PDF on overflow and jumps to the overflowing page", async () => {
    mockedApi.preflightPdf.mockResolvedValue({
      ok_to_export: false,
      trim: "square-8x8",
      trim_width_in: 8,
      trim_height_in: 8,
      include_bleed: false,
      bleed_in: 0,
      safe_margin_in: 0.75,
      overflow_errors: [
        {
          section: "Page 3",
          page_position: 3,
          code: "text_overflow",
          message: "Page 3 overflows by 2 line(s). Shorten the text.",
        },
      ],
      warnings: [],
      images: [],
    });

    const { host } = await mountStoryboard({ book: makeBook(), pages: makePages(4) });
    const exportBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Export PDF"),
    ) as HTMLButtonElement;
    exportBtn.click();

    await vi.waitFor(() => {
      flushSync();
      expect(mockedApi.preflightPdf).toHaveBeenCalledWith("book-1", false);
      expect(host.textContent).toContain("Page 3 overflows by 2 line(s).");
    });

    const savePdfBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Save Print PDF"),
    ) as HTMLButtonElement;
    expect(savePdfBtn.disabled).toBe(true);

    const jumpBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Go to Page 3"),
    ) as HTMLButtonElement;
    jumpBtn.click();
    flushSync();

    expect(host.textContent).toContain("Page 3 Illustration");
    expect(mockedApi.exportPdf).not.toHaveBeenCalled();
  });

  it("toggles 0.125 in bleed to re-run preflight and passes includeBleed on Save Print PDF", async () => {
    mockedApi.preflightPdf
      .mockResolvedValueOnce({
        ok_to_export: true,
        trim: "square-8x8",
        trim_width_in: 8,
        trim_height_in: 8,
        include_bleed: false,
        bleed_in: 0,
        safe_margin_in: 0.75,
        overflow_errors: [],
        warnings: [],
        images: [],
      })
      .mockResolvedValueOnce({
        ok_to_export: true,
        trim: "square-8x8",
        trim_width_in: 8,
        trim_height_in: 8,
        include_bleed: true,
        bleed_in: 0.125,
        safe_margin_in: 0.75,
        overflow_errors: [],
        warnings: [
          {
            section: "Page 1",
            page_position: 1,
            code: "low_dpi",
            message: "Page 1 artwork is 290 DPI at 8.25×8.25 in.",
          },
        ],
        images: [],
      });
    mockedApi.exportPdf.mockResolvedValue("starry.pdf");

    const { host } = await mountStoryboard({ book: makeBook(), pages: makePages(4) });
    const exportBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Export PDF"),
    ) as HTMLButtonElement;
    exportBtn.click();

    await vi.waitFor(() => {
      flushSync();
      expect(host.textContent).toContain("Ready for print");
    });

    const bleedCheckbox = host.querySelector(
      '.preflight-bleed-toggle input[type="checkbox"]',
    ) as HTMLInputElement;
    bleedCheckbox.click();

    await vi.waitFor(() => {
      flushSync();
      expect(mockedApi.preflightPdf).toHaveBeenLastCalledWith("book-1", true);
      expect(host.textContent).toContain("290 DPI");
    });

    const savePdfBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Save Print PDF"),
    ) as HTMLButtonElement;
    expect(savePdfBtn.disabled).toBe(false);
    savePdfBtn.click();

    await vi.waitFor(() => {
      expect(mockedApi.exportPdf).toHaveBeenCalledWith("book-1", true);
    });
  });

  it("renders alt text and visible caption in separate labeled fields across layouts", async () => {
    const { host } = await mountStoryboard({ book: makeBook(), pages: makePages(4) });
    const meta = host.querySelector(".art-meta-fields");
    expect(meta).not.toBeNull();
    const fields = meta!.querySelectorAll(".alt-field");
    expect(fields.length).toBe(2);
    const altLabel = fields[0].querySelector('label[for="page-image-alt"]');
    const capLabel = fields[1].querySelector('label[for="page-caption"]');
    expect(altLabel?.textContent).toContain("Image description (alt text)");
    expect(capLabel?.textContent).toContain("Visible caption (optional)");
    expect(fields[0].querySelector("#page-image-alt")).not.toBeNull();
    expect(fields[1].querySelector("#page-caption")).not.toBeNull();

    const layoutSelect = host.querySelector("#page-layout") as HTMLSelectElement;
    for (const layout of ["side-by-side", "full-bleed"]) {
      layoutSelect.value = layout;
      layoutSelect.dispatchEvent(new Event("change", { bubbles: true }));
      flushSync();
      expect(host.querySelectorAll(".art-meta-fields .alt-field").length).toBe(2);
    }
  });

  it("shows stale narration warning and passes selected speech speed to generatePageTts", async () => {
    const pages = makePages(4);
    pages[0].audio_file = "page-1-audio.wav";
    mockedApi.listOfflineVoices.mockResolvedValue([
      { name: "Microsoft David Desktop", culture: "en-US", gender: "Male" },
    ]);
    mockedApi.readPageAudio.mockResolvedValue("data:audio/wav;base64,UklGRg==");
    mockedApi.listNarrationStatus.mockResolvedValue([
      {
        page_id: "page-1",
        position: 1,
        has_audio: true,
        source_kind: "recorded",
        voice_name: "",
        speech_rate: 0,
        is_stale: true,
        freshness: "stale",
      },
    ]);
    mockedApi.generatePageTts.mockResolvedValue({ ...pages[0], audio_file: "page-1-new.wav" });

    const { host } = await mountStoryboard({ book: makeBook(), pages });
    await vi.waitFor(() => {
      flushSync();
      expect(host.textContent).toContain("Narration may be out of date");
      expect(host.textContent).toContain("1/4 narrated");
    });

    const speedSelect = host.querySelector('select[aria-label="Narration speed"]') as HTMLSelectElement;
    speedSelect.value = "-1";
    speedSelect.dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();

    const genBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Generate Voice"),
    ) as HTMLButtonElement;
    genBtn.click();

    await vi.waitFor(() => {
      expect(mockedApi.generatePageTts).toHaveBeenCalledWith(
        "book-1",
        "page-1",
        "Microsoft David Desktop",
        -1,
      );
    });
  });

  it("defaults optional illustration provider off, saves config/scene note, and previews usage estimate", async () => {
    mockedApi.saveStudioConfig.mockResolvedValue({
      enabled: true,
      provider: "local-deterministic-preview",
      model: "deterministic-preview-v1",
      character_sheet: "Red scarf",
      default_rights: "synthetic-preview-not-for-publication",
      content_notice: "Private review",
      updated_at: "123",
    });
    mockedApi.saveScenePrompt.mockResolvedValue({
      target_key: "page:page-1",
      prompt_text: "Morning light through oak trees",
      updated_at: "123",
    });
    mockedApi.estimateIllustrationJob.mockResolvedValue({
      provider: "local-deterministic-preview",
      model: "deterministic-preview-v1",
      target_count: 1,
      requires_network: false,
      estimated_cost_usd_cents: 0,
      price_verified: true,
      summary: "1 preview image(s) · $0.00 (local deterministic composition preview, zero network)",
      consent_label: "Confirm running local deterministic preview",
    });

    const { host } = await mountStoryboard({ book: makeBook(), pages: makePages(4) });
    const toggleBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Art Direction & Provider"),
    ) as HTMLButtonElement;
    toggleBtn.click();
    flushSync();

    const enabledBox = host.querySelector('.studio-panel input[type="checkbox"]') as HTMLInputElement;
    expect(enabledBox.checked).toBe(false);

    const sceneInput = host.querySelector("#page-scene-prompt") as HTMLTextAreaElement;
    sceneInput.value = "Morning light through oak trees";
    sceneInput.dispatchEvent(new Event("input", { bubbles: true }));
    const saveNoteBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Save scene note"),
    ) as HTMLButtonElement;
    saveNoteBtn.click();
    await vi.waitFor(() => {
      expect(mockedApi.saveScenePrompt).toHaveBeenCalledWith(
        "book-1",
        "page-1",
        "Morning light through oak trees",
      );
    });

    enabledBox.click();
    const providerSelect = host.querySelector("#studio-provider") as HTMLSelectElement;
    providerSelect.value = "local-deterministic-preview";
    providerSelect.dispatchEvent(new Event("change", { bubbles: true }));
    const saveCfgBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Save provider settings"),
    ) as HTMLButtonElement;
    await vi.waitFor(() => {
      flushSync();
      expect(saveCfgBtn.disabled).toBe(false);
    });
    saveCfgBtn.click();
    await vi.waitFor(() => {
      expect(mockedApi.saveStudioConfig).toHaveBeenCalled();
    });

    const estBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Preview usage estimate"),
    ) as HTMLButtonElement;
    await vi.waitFor(() => {
      flushSync();
      expect(estBtn.disabled).toBe(false);
    });
    estBtn.click();
    await vi.waitFor(() => {
      flushSync();
      expect(host.textContent).toContain("$0.00");
    });
  });

  it("shows unverified narration notice, defaults rights to unverified-private, and discloses backup exclusions", async () => {
    const pages = makePages(4);
    pages[0].audio_file = "page-1-legacy.wav";
    mockedApi.readPageAudio.mockResolvedValue("data:audio/wav;base64,UklGRg==");
    mockedApi.listNarrationStatus.mockResolvedValue([
      {
        page_id: "page-1",
        position: 1,
        has_audio: true,
        source_kind: "unverified",
        voice_name: "",
        speech_rate: 0,
        is_stale: false,
        freshness: "unverified",
      },
    ]);

    const { host } = await mountStoryboard({ book: makeBook(), pages });
    await vi.waitFor(() => {
      flushSync();
      expect(host.textContent).toContain("Narration status is unverified");
      expect(host.textContent).not.toContain("Narration may be out of date");
    });

    const backupBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.trim() === "Backup",
    ) as HTMLButtonElement;
    expect(backupBtn).toBeTruthy();
    expect(backupBtn.title.toLowerCase()).not.toContain("lossless");
    expect(backupBtn.title.toLowerCase()).toContain("excludes");

    const toggleBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Art Direction & Provider"),
    ) as HTMLButtonElement;
    toggleBtn.click();
    flushSync();
    const rightsSelect = host.querySelector("#studio-rights") as HTMLSelectElement;
    expect(rightsSelect.value).toBe("unverified-private");
  });

  it("compact_builder_tabs_and_keyboard_navigation", async () => {
    const { host } = await mountStoryboard({ book: makeBook(), pages: makePages(4) });
    const toolTablist = host.querySelector(
      '[role="tablist"][aria-label="Builder workspace tools"]',
    ) as HTMLElement | null;
    expect(toolTablist).toBeTruthy();

    const tabs = Array.from(toolTablist!.querySelectorAll('[role="tab"]')) as HTMLButtonElement[];
    expect(tabs.length).toBe(3);
    expect(tabs[0].getAttribute("aria-selected")).toBe("true");
    expect(tabs[1].getAttribute("aria-selected")).toBe("false");
    expect(tabs[2].getAttribute("aria-selected")).toBe("false");

    const spreadPanel = host.querySelector("#builder-panel-spread") as HTMLElement;
    const studioPanel = host.querySelector("#builder-panel-studio") as HTMLElement;
    const narrationPanel = host.querySelector("#builder-panel-narration") as HTMLElement;
    expect(spreadPanel.hidden).toBe(false);
    expect(studioPanel.hidden).toBe(true);
    expect(narrationPanel.hidden).toBe(true);

    // ArrowRight / End / Home keyboard navigation on tool tablist
    tabs[0].dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
    flushSync();
    expect(tabs[1].getAttribute("aria-selected")).toBe("true");
    expect(studioPanel.hidden).toBe(false);
    expect(spreadPanel.hidden).toBe(true);

    tabs[1].dispatchEvent(new KeyboardEvent("keydown", { key: "End", bubbles: true }));
    flushSync();
    expect(tabs[2].getAttribute("aria-selected")).toBe("true");
    expect(narrationPanel.hidden).toBe(false);

    tabs[2].dispatchEvent(new KeyboardEvent("keydown", { key: "Home", bubbles: true }));
    flushSync();
    expect(tabs[0].getAttribute("aria-selected")).toBe("true");
    expect(spreadPanel.hidden).toBe(false);

    // Alt+ArrowRight / Alt+ArrowLeft navigates pages when clean
    window.dispatchEvent(
      new KeyboardEvent("keydown", { key: "ArrowRight", altKey: true, bubbles: true }),
    );
    flushSync();
    const pageChips = Array.from(
      host.querySelectorAll('.page-strip [role="tab"]'),
    ) as HTMLButtonElement[];
    expect(pageChips[1].getAttribute("aria-selected")).toBe("true");

    window.dispatchEvent(
      new KeyboardEvent("keydown", { key: "ArrowLeft", altKey: true, bubbles: true }),
    );
    flushSync();
    expect(pageChips[0].getAttribute("aria-selected")).toBe("true");
  });

  it("keyboard_navigation_blocks_unsaved_edits_and_preserves_assets", async () => {
    const pages = makePages(4);
    pages[0].image_file = "page-1-orig.png";
    pages[0].audio_file = "page-1-orig.wav";
    mockedApi.readPageImage.mockResolvedValue("data:image/png;base64,iVBORw0KGgo=");
    mockedApi.readPageAudio.mockResolvedValue("data:audio/wav;base64,UklGRg==");

    const { host } = await mountStoryboard({ book: makeBook(), pages });
    const editor = host.querySelector('[contenteditable="true"]') as HTMLElement;
    editor.innerHTML = "<p>Unsaved human edit</p>";
    editor.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();

    // Alt+ArrowRight must NOT silently discard unsaved edits or assets
    window.dispatchEvent(
      new KeyboardEvent("keydown", { key: "ArrowRight", altKey: true, bubbles: true }),
    );
    flushSync();
    expect(host.textContent).toContain("Unsaved changes on Page 1");

    const keepBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Keep editing"),
    ) as HTMLButtonElement;
    keepBtn.click();
    flushSync();

    const pageChips = Array.from(
      host.querySelectorAll('.page-strip [role="tab"]'),
    ) as HTMLButtonElement[];
    expect(pageChips[0].getAttribute("aria-selected")).toBe("true");
    expect(editor.textContent).toContain("Unsaved human edit");
    expect(host.querySelector('img[src^="data:image/png"]')).toBeTruthy();
  });

  it("save_reopen_preserves_portable_manuscript_text_progress_and_error_feedback", async () => {
    // Fictional authored-style manuscript; no external file or private book.
    const manuscript = "The small lantern shone beside the window.\n\n“Come in,” Mira said. “There’s room for one more.”";
    const pages = makePages(4);
    pages[0].text = "";
    pages[0].image_file = "fictional-page-01.jpg";
    pages[0].audio_file = "fictional-page-01.wav";
    mockedApi.readPageImage.mockResolvedValue("data:image/jpeg;base64,/9j/4AAQ");
    mockedApi.readPageAudio.mockResolvedValue("data:audio/wav;base64,UklGRg==");

    const { host } = await mountStoryboard({ book: makeBook(), pages });
    // Empty save produces explicit alert + aria-invalid
    const saveBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Save page"),
    ) as HTMLButtonElement;
    saveBtn.click();
    flushSync();
    expect(host.querySelector("#story-field-error")?.textContent).toBeTruthy();
    expect(host.querySelector('[contenteditable="true"]')?.getAttribute("aria-invalid")).toBe("true");

    // Enter verbatim fictional two-paragraph text + alt + caption and save
    const editor = host.querySelector('[contenteditable="true"]') as HTMLElement;
    editor.textContent = manuscript;
    editor.dispatchEvent(new Event("input", { bubbles: true }));
    const altInput = host.querySelector("#page-image-alt") as HTMLInputElement;
    altInput.value = "A lantern beside a window";
    altInput.dispatchEvent(new Event("input", { bubbles: true }));
    const capInput = host.querySelector("#page-caption") as HTMLInputElement;
    capInput.value = "Fictional opening illustration";
    capInput.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();

    const savedPage: Page = {
      ...pages[0],
      text: manuscript,
      image_alt: "A lantern beside a window",
      caption: "Fictional opening illustration",
    };
    mockedApi.savePage.mockResolvedValue(savedPage);
    saveBtn.click();

    await vi.waitFor(() => {
      flushSync();
      expect(host.textContent).toContain("Saved");
      expect(host.textContent).toContain("1/4 art");
      expect(host.textContent).toContain("1/4 audio");
    });

    expect(mockedApi.savePage).toHaveBeenCalledWith(expect.objectContaining({
      text: manuscript, image_alt: "A lantern beside a window", caption: "Fictional opening illustration",
    }));

    // Simulate close & reopen (remount with saved state; afterEach unmounts both cleanly)
    host.remove();
    const reopenedPages = [savedPage, ...pages.slice(1)];
    const reopened = await mountStoryboard({
      book: makeBook({ written_pages: 1 }),
      pages: reopenedPages,
    });
    await vi.waitFor(() => {
      flushSync();
      const reEditor = reopened.host.querySelector('[contenteditable="true"]') as HTMLElement;
      const paraTexts = Array.from(reEditor.querySelectorAll("p")).map((p) => p.textContent?.trim());
      const expectedParas = manuscript.split(/\n\s*\n/).map((s) => s.trim());
      expect(paraTexts).toEqual(expectedParas);
      expect((reopened.host.querySelector("#page-image-alt") as HTMLInputElement).value).toBe(
        "A lantern beside a window",
      );
      expect((reopened.host.querySelector("#page-caption") as HTMLInputElement).value).toBe(
        "Fictional opening illustration",
      );
      expect(reopened.host.textContent).toContain("1/4 art");
      expect(reopened.host.textContent).toContain("1/4 audio");
    });
  });

  it("refreshes narration status after saving a recorded clip so stale badge clears", async () => {
    const origMediaDevices = Object.getOwnPropertyDescriptor(navigator, "mediaDevices");
    const origMediaRecorder = Object.getOwnPropertyDescriptor(globalThis, "MediaRecorder");

    try {
      const stopTrack = vi.fn();
      Object.defineProperty(navigator, "mediaDevices", {
        configurable: true,
        value: {
          getUserMedia: vi.fn(async () => ({ getTracks: () => [{ stop: stopTrack }] })),
        },
      });

      class FakeMediaRecorder {
        static isTypeSupported = () => true;
        mimeType = "audio/webm";
        ondataavailable: ((ev: { data: Blob }) => void) | null = null;
        onstop: (() => void) | null = null;
        start() {}
        stop() {
          this.ondataavailable?.({
            data: new Blob([new Uint8Array([1, 2, 3, 4])], { type: "audio/webm" }),
          });
          this.onstop?.();
        }
      }
      Object.defineProperty(globalThis, "MediaRecorder", {
        configurable: true,
        writable: true,
        value: FakeMediaRecorder,
      });

      const pages = makePages(4);
      pages[0].audio_file = "old-rec.wav";
      let statusCall = 0;
      mockedApi.listNarrationStatus.mockImplementation(async () => {
        statusCall += 1;
        if (statusCall === 1) {
          return [
            {
              page_id: "page-1",
              position: 1,
              has_audio: true,
              source_kind: "recorded",
              voice_name: "",
              speech_rate: 0,
              is_stale: true,
              freshness: "stale",
            },
          ];
        }
        return [
          {
            page_id: "page-1",
            position: 1,
            has_audio: true,
            source_kind: "recorded",
            voice_name: "",
            speech_rate: 0,
            is_stale: false,
            freshness: "current",
          },
        ];
      });
      mockedApi.readPageAudio.mockResolvedValue("data:audio/webm;base64,AQIDBA==");
      mockedApi.savePageAudioBytes.mockResolvedValue({
        ...pages[0],
        audio_file: "page-1-rec.webm",
      });

      const { host } = await mountStoryboard({ book: makeBook(), pages });
      await vi.waitFor(() => {
        flushSync();
        expect(host.textContent).toContain("! Stale audio");
      });

      const narrationTab = host.querySelector("#builder-tab-narration") as HTMLButtonElement;
      narrationTab.click();
      flushSync();

      const recordBtn = Array.from(host.querySelectorAll("#builder-panel-narration button")).find(
        (b) => b.textContent?.includes("Record"),
      ) as HTMLButtonElement;
      recordBtn.click();
      await vi.waitFor(() => {
        flushSync();
        expect(recordBtn.textContent).toContain("Stop");
      });

      recordBtn.click();
      await vi.waitFor(() => {
        flushSync();
        expect(mockedApi.savePageAudioBytes).toHaveBeenCalledWith(
          "book-1",
          "page-1",
          expect.any(String),
        );
        expect(statusCall).toBeGreaterThanOrEqual(2);
        expect(host.textContent).not.toContain("! Stale audio");
        expect(host.textContent).not.toContain("Narration may be out of date");
      });
    } finally {
      if (origMediaDevices) {
        Object.defineProperty(navigator, "mediaDevices", origMediaDevices);
      } else {
        Reflect.deleteProperty(navigator, "mediaDevices");
      }
      if (origMediaRecorder) {
        Object.defineProperty(globalThis, "MediaRecorder", origMediaRecorder);
      } else {
        Reflect.deleteProperty(globalThis, "MediaRecorder");
      }
    }
  });

  it("does not leak generated voice audioUri onto another page when user switches pages mid-TTS", async () => {
    const pages = makePages(4);
    pages[0].text = "Synthetic sentence one.";
    pages[1].text = "Synthetic sentence two.";
    mockedApi.listOfflineVoices.mockResolvedValue([
      { name: "Microsoft David Desktop", culture: "en-US", gender: "Male" },
    ]);
    mockedApi.listNarrationStatus.mockResolvedValue([]);
    let resolveTts!: (p: Page) => void;
    mockedApi.generatePageTts.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveTts = resolve;
        }),
    );
    mockedApi.readPageAudio.mockResolvedValue("data:audio/wav;base64,PAGE1_TTS");

    const { host } = await mountStoryboard({ book: makeBook(), pages });
    const narrationTab = host.querySelector("#builder-tab-narration") as HTMLButtonElement;
    narrationTab.click();
    flushSync();

    await vi.waitFor(() => {
      flushSync();
      const genBtn = Array.from(host.querySelectorAll("#builder-panel-narration button")).find(
        (b) => b.textContent?.includes("Generate Voice"),
      );
      expect(genBtn).toBeTruthy();
    });

    const genBtn = Array.from(host.querySelectorAll("#builder-panel-narration button")).find(
      (b) => b.textContent?.includes("Generate Voice"),
    ) as HTMLButtonElement;
    genBtn.click();
    flushSync();

    // User switches to Page 2 while Page 1 TTS synthesis is still pending
    const pageChips = Array.from(
      host.querySelectorAll('.page-strip [role="tab"]'),
    ) as HTMLButtonElement[];
    pageChips[1].click();
    flushSync();
    expect(pageChips[1].getAttribute("aria-selected")).toBe("true");

    const statusCallsBefore = mockedApi.listNarrationStatus.mock.calls.length;

    // Now Page 1 TTS resolves
    resolveTts({ ...pages[0], audio_file: "page-1-tts.wav" });
    await vi.waitFor(() => {
      flushSync();
      expect(mockedApi.listNarrationStatus.mock.calls.length).toBeGreaterThan(statusCallsBefore);
    });
    await new Promise((r) => setTimeout(r, 10));
    flushSync();

    // Page 2 has NO audio and must NOT display Page 1's generated audio preview
    const previewAudio = host.querySelector(
      '#builder-panel-narration audio[aria-label="Page narration preview"]',
    ) as HTMLAudioElement | null;
    expect(previewAudio).toBeNull();
  });
});

it("distinguishes pending offline voice discovery from an error and recovers on Retry", async()=>{
  let rejectDiscovery!: (reason:unknown)=>void;
  mockedApi.listOfflineVoices.mockImplementationOnce(()=>new Promise((_resolve,reject)=>{rejectDiscovery=reject;}));
  const {host}=await mountStoryboard({book:makeBook(),pages:makePages(1)});
  host.querySelector<HTMLButtonElement>("#builder-tab-narration")!.click();flushSync();
  const panel=host.querySelector("#builder-panel-narration")!;
  expect(panel.textContent).toContain("Checking offline system voices");
  expect(panel.textContent).not.toContain("No offline system voices detected");
  rejectDiscovery(new Error("Synthetic discovery failure"));
  await vi.waitFor(()=>{flushSync();expect(panel.textContent).toContain("Could not check offline system voices");});
  expect(panel.textContent).not.toContain("No offline system voices detected");
  expect(panel.querySelector('select[aria-label="Offline voice"]')).toBeNull();
  expect(panel.textContent).toContain("Import Audio");
  mockedApi.listOfflineVoices.mockResolvedValueOnce([{name:"Synthetic local voice",culture:"en-US",gender:"Unknown"}]);
  Array.from(panel.querySelectorAll("button")).find(b=>b.textContent?.trim()==="Retry voices")!.click();flushSync();
  await vi.waitFor(()=>{flushSync();expect(panel.querySelector('select[aria-label="Offline voice"]')).not.toBeNull();});
  expect((panel.querySelector('select[aria-label="Offline voice"]') as HTMLSelectElement).value).toBe("Synthetic local voice");
  expect(panel.textContent).toContain("Generate Voice");
  expect(panel.textContent).not.toContain("Could not check offline system voices");
  expect(mockedApi.listOfflineVoices).toHaveBeenCalledTimes(2);
});
it("uses no-voice wording only after an explicitly empty discovery result",async()=>{
  mockedApi.listOfflineVoices.mockResolvedValueOnce([]);
  const {host}=await mountStoryboard({book:makeBook(),pages:makePages(1)});
  host.querySelector<HTMLButtonElement>("#builder-tab-narration")!.click();flushSync();
  const panel=host.querySelector("#builder-panel-narration")!;
  await vi.waitFor(()=>{flushSync();expect(panel.textContent).toContain("No offline system voices detected");});
  expect(panel.textContent).not.toContain("Could not check offline system voices");
  expect(panel.textContent).toContain("Retry voices");
  expect(panel.querySelector('select[aria-label="Offline voice"]')).toBeNull();
});
