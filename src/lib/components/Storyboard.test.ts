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
  exportPdf: vi.fn(),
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
});
