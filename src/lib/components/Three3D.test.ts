import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import type { Book, BookWithPages } from "../types";

vi.mock("svelte", () =>
  vi.importActual<typeof import("svelte")>("../../../node_modules/svelte/src/index-client.js"),
);
vi.mock("svelte/internal/init-operations", () =>
  vi.importActual("../../../node_modules/svelte/src/internal/init-operations.js"),
);

vi.mock("../api", () => ({
  listBooks: vi.fn(),
  getBook: vi.fn(),
  readCoverImage: vi.fn(),
  readPageImage: vi.fn(),
  readPageAudio: vi.fn(),
  listNarrationStatus: vi.fn(() => Promise.resolve([])),
  getReaderState: vi.fn(() => Promise.resolve([])),
  saveReaderState: vi.fn(() =>
    Promise.resolve({ page_key: "cover", note_text: "", ink_json: "[]", updated_at: "1" }),
  ),
  deleteBook: vi.fn(),
  exportPdf: vi.fn(),
  exportEpub: vi.fn(),
  importBackup: vi.fn(),
}));

import * as api from "../api";
import Reader from "./Reader.svelte";
import Shelf from "./Shelf.svelte";

const mockedApi = vi.mocked(api);
const mounted: Array<{ app: ReturnType<typeof mount>; host: HTMLElement }> = [];

function makeBook(overrides: Partial<Book> = {}): Book {
  return {
    id: "book-3d",
    title: "Pinecone Express",
    author: "Nate",
    age_band: "4-7",
    page_count: 4,
    written_pages: 4,
    trim: "square-8x8",
    cover_color: "#2a5c4f",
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

beforeEach(() => {
  vi.clearAllMocks();
  mockedApi.readCoverImage.mockResolvedValue(null);
  mockedApi.readPageImage.mockResolvedValue(null);
  mockedApi.readPageAudio.mockResolvedValue(null);
});

afterEach(() => {
  while (mounted.length > 0) {
    const entry = mounted.pop()!;
    unmount(entry.app);
    entry.host.remove();
  }
});

describe("Three.js 3D Shelf & Reader fallbacks", () => {
  it("switches Shelf to 3D Shelf mode and falls back gracefully to SpineShelf when WebGL is unavailable", async () => {
    const book = makeBook();
    mockedApi.listBooks.mockResolvedValue([book]);
    const onViewModeChange = vi.fn();
    const host = document.createElement("div");
    document.body.appendChild(host);
    const app = mount(Shelf, {
      target: host,
      props: {
        viewMode: "3d",
        onViewModeChange,
        onOpen: vi.fn(),
        onEdit: vi.fn(),
        onNew: vi.fn(),
      },
    });
    mounted.push({ app, host });

    await vi.waitFor(() => {
      flushSync();
      expect(host.querySelector(".shelf3d-fallback-note")).not.toBeNull();
      expect(host.querySelector(".spine-shelf")).not.toBeNull();
    });

    const threeBtn = Array.from(host.querySelectorAll("button")).find(
      (b) => b.textContent?.trim() === "3D Shelf",
    )!;
    expect(threeBtn.getAttribute("aria-pressed")).toBe("true");
  });

  it("toggles Reader between Quiet Page and 3D Page-Flip with graceful FlatReader fallback", async () => {
    const full: BookWithPages = {
      book: makeBook(),
      pages: [
        {
          id: "p1",
          position: 1,
          text: "Choo choo through the pines.",
          text_align: "left",
          font_size: "md",
          layout: "art-top",
          image_file: null,
          image_alt: "",
          caption: "",
          image_fit: "contain",
          audio_file: null,
        },
      ],
    };
    mockedApi.getBook.mockResolvedValue(full);

    const host = document.createElement("div");
    document.body.appendChild(host);
    const app = mount(Reader, {
      target: host,
      props: { bookId: "book-3d", onBack: vi.fn() },
    });
    mounted.push({ app, host });

    await vi.waitFor(() => {
      flushSync();
      expect(host.querySelector(".reader-mode-bar")).not.toBeNull();
      expect(host.querySelector(".reader-cover")).not.toBeNull();
    });

    const flipBtn = Array.from(host.querySelectorAll(".reader-mode-bar button")).find(
      (b) => b.textContent?.trim() === "3D Page-Flip",
    ) as HTMLButtonElement;
    flipBtn.click();
    flushSync();

    expect(flipBtn.getAttribute("aria-pressed")).toBe("true");
    expect(host.querySelector(".shelf3d-fallback-note")).not.toBeNull();
    expect(host.querySelector(".reader-cover")).not.toBeNull();
    const quietButtons = Array.from(host.querySelectorAll("button")).filter(
      (b) => b.textContent?.trim() === "Quiet Page",
    );
    expect(quietButtons.length).toBe(1);
  });

  it("preserves page position when switching between Quiet Page and 3D Page-Flip", async () => {
    const full: BookWithPages = {
      book: makeBook(),
      pages: [
        {
          id: "p1",
          position: 1,
          text: "Choo choo through the pines.",
          text_align: "left",
          font_size: "md",
          layout: "art-top",
          image_file: null,
          image_alt: "",
          caption: "",
          image_fit: "contain",
          audio_file: null,
        },
        {
          id: "p2",
          position: 2,
          text: "Over the trestle bridge.",
          text_align: "left",
          font_size: "md",
          layout: "text-only",
          image_file: null,
          image_alt: "",
          caption: "",
          image_fit: "contain",
          audio_file: null,
        },
      ],
    };
    mockedApi.getBook.mockResolvedValue(full);

    const host = document.createElement("div");
    document.body.appendChild(host);
    const app = mount(Reader, {
      target: host,
      props: { bookId: "book-3d", onBack: vi.fn() },
    });
    mounted.push({ app, host });

    await vi.waitFor(() => {
      flushSync();
      expect(host.querySelector(".reader-cover")).not.toBeNull();
    });

    const count = () => host.querySelector(".reader-count")?.textContent?.trim();
    const nextBtn = () =>
      host.querySelectorAll(".reader-nav button")[1] as HTMLButtonElement;
    const modeBtn = (label: string) =>
      Array.from(host.querySelectorAll(".reader-mode-bar button")).find(
        (b) => b.textContent?.trim() === label,
      ) as HTMLButtonElement;

    nextBtn().click();
    flushSync();
    expect(count()).toBe("Page 1 of 2");

    // 3D falls back to FlatReader in jsdom, but position must survive the switch.
    modeBtn("3D Page-Flip").click();
    flushSync();
    expect(count()).toBe("Page 1 of 2");

    nextBtn().click();
    flushSync();
    expect(count()).toBe("Page 2 of 2");

    modeBtn("Quiet Page").click();
    flushSync();
    expect(count()).toBe("Page 2 of 2");
  });
});
