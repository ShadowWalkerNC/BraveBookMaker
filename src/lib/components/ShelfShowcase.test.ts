import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount, type Component } from "svelte";
import type { Book, BookWithPages } from "../types";

vi.mock("svelte", () =>
  vi.importActual<typeof import("svelte")>("../../../node_modules/svelte/src/index-client.js"),
);
vi.mock("svelte/internal/init-operations", () =>
  vi.importActual("../../../node_modules/svelte/src/internal/init-operations.js"),
);

vi.mock("../api", () => ({
  listBooks: vi.fn(),
  readCoverImage: vi.fn(),
  deleteBook: vi.fn(),
  exportPdf: vi.fn(),
  exportEpub: vi.fn(),
  importBackup: vi.fn(),
}));

import * as api from "../api";
import BookCard from "./BookCard.svelte";
import Shelf from "./Shelf.svelte";
import SpineShelf from "./SpineShelf.svelte";

const mockedApi = vi.mocked(api);
const mounted: Array<{ app: ReturnType<typeof mount>; host: HTMLElement }> = [];

function makeBook(overrides: Partial<Book> = {}): Book {
  return {
    id: "book-1",
    title: "Mossy Brook",
    author: "Nate",
    age_band: "4-7",
    page_count: 8,
    written_pages: 4,
    trim: "square-8x8",
    cover_color: "#334b76",
    cover_image: null,
    cover_alt: "",
    is_sample: false,
    created_at: "100",
    updated_at: "200",
    ...overrides,
  };
}

function mountComponent<Props extends Record<string, any>>(
  Comp: Component<Props, any, any>,
  props: Props,
) {
  const host = document.createElement("div");
  document.body.appendChild(host);
  const app = mount(Comp, { target: host, props });
  flushSync();
  mounted.push({ app, host });
  return host;
}

beforeEach(() => {
  vi.clearAllMocks();
});

afterEach(() => {
  while (mounted.length > 0) {
    const entry = mounted.pop()!;
    unmount(entry.app);
    entry.host.remove();
  }
});

describe("BookCard cover showcase and progress", () => {
  it("renders cloth-bound fallback with cover_color when coverUri is null, and completion progress bar", () => {
    const book = makeBook({ written_pages: 6, page_count: 8, cover_color: "#7a3647" });
    const host = mountComponent(BookCard, {
      book,
      coverUri: null,
      trimLabel: "Square 8×8 in",
      deleting: false,
      exporting: false,
      onOpen: vi.fn(),
      onEdit: vi.fn(),
      onExportPdf: vi.fn(),
      onExportEpub: vi.fn(),
      onDelete: vi.fn(),
    });

    const coverBox = host.querySelector(".book-card-cover") as HTMLElement;
    expect(coverBox.getAttribute("style")).toContain("--cover-color: #7a3647");
    expect(coverBox.querySelector("img")).toBeNull();
    expect(coverBox.querySelector(".cover-cloth-card")).not.toBeNull();

    const bar = host.querySelector('[role="progressbar"]')!;
    expect(bar.getAttribute("aria-valuenow")).toBe("6");
    expect(bar.getAttribute("aria-valuemax")).toBe("8");
    const fill = bar.querySelector(".progress-fill") as HTMLElement;
    expect(fill.getAttribute("style")).toContain("width: 75%");
  });

  it("renders cover thumbnail image when coverUri is provided", () => {
    const book = makeBook({ cover_image: "cover.png", cover_alt: "Blue brook cover" });
    const host = mountComponent(BookCard, {
      book,
      coverUri: "data:image/png;base64,BOOKCOVER",
      trimLabel: "Square 8×8 in",
      deleting: false,
      exporting: false,
      onOpen: vi.fn(),
      onEdit: vi.fn(),
      onExportPdf: vi.fn(),
      onExportEpub: vi.fn(),
      onDelete: vi.fn(),
    });

    const img = host.querySelector(".book-card-cover img") as HTMLImageElement;
    expect(img).not.toBeNull();
    expect(img.src).toBe("data:image/png;base64,BOOKCOVER");
    expect(img.alt).toBe("Blue brook cover");
    expect(host.querySelector(".cover-cloth-card")).toBeNull();
  });
});

describe("SpineShelf cover showcase", () => {
  it("applies book.cover_color to spines and switches between cloth fallback and cover thumbnail in details", () => {
    const books = [
      makeBook({ id: "b1", title: "Cloth Book", cover_color: "#2a5c4f", cover_image: null }),
      makeBook({
        id: "b2",
        title: "Illustrated Book",
        cover_color: "#4e3f6b",
        cover_image: "cover.png",
        cover_alt: "Purple sky cover",
        written_pages: 8,
        page_count: 8,
      }),
    ];

    const host = mountComponent(SpineShelf, {
      books,
      coverUris: { b2: "data:image/png;base64,SPINE2" },
      deletingId: null,
      exportingId: null,
      onOpen: vi.fn(),
      onEdit: vi.fn(),
      onExportPdf: vi.fn(),
      onExportEpub: vi.fn(),
      onDelete: vi.fn(),
    });

    const spines = host.querySelectorAll("button.book-spine");
    expect(spines.length).toBe(2);
    expect(spines[0].getAttribute("style")).toContain("--spine-color: #2a5c4f");
    expect(spines[1].getAttribute("style")).toContain("--spine-color: #4e3f6b");

    // First book selected by default -> cloth mini fallback
    expect(host.querySelector(".spine-cover-thumb .cover-cloth-mini")).not.toBeNull();
    expect(host.querySelector(".spine-cover-thumb img")).toBeNull();

    // Select second book -> thumbnail image and 100% progress bar
    (spines[1] as HTMLButtonElement).click();
    flushSync();

    const img = host.querySelector(".spine-cover-thumb img") as HTMLImageElement;
    expect(img).not.toBeNull();
    expect(img.src).toBe("data:image/png;base64,SPINE2");
    expect(img.alt).toBe("Purple sky cover");
    expect(host.querySelector(".spine-details .progress-fill.is-complete")).not.toBeNull();
  });
});

describe("Shelf cover loading and Import Backup wiring", () => {
  it("fetches cover URIs for books with cover_image and wires Import Backup", async () => {
    const initialBooks = [
      makeBook({ id: "b1", title: "Book One", cover_image: "c1.png", cover_alt: "Cover one" }),
      makeBook({ id: "b2", title: "Book Two", cover_image: null }),
    ];
    const importedBookWithPages: BookWithPages = {
      book: makeBook({ id: "b3", title: "Imported Tale", cover_color: "#6b5825" }),
      pages: [],
    };

    mockedApi.listBooks.mockResolvedValue(initialBooks);
    mockedApi.readCoverImage.mockResolvedValue("data:image/png;base64,C1");
    mockedApi.importBackup.mockResolvedValue(importedBookWithPages);

    const host = mountComponent(Shelf, {
      viewMode: "list",
      onViewModeChange: vi.fn(),
      onOpen: vi.fn(),
      onEdit: vi.fn(),
      onNew: vi.fn(),
    });

    await vi.waitFor(() => {
      flushSync();
      expect(host.querySelectorAll(".book-card").length).toBe(2);
      const firstImg = host.querySelector(".book-card-cover img") as HTMLImageElement | null;
      expect(firstImg?.src).toBe("data:image/png;base64,C1");
    });

    // Only fetched cover for b1 (where cover_image !== null)
    expect(mockedApi.readCoverImage).toHaveBeenCalledTimes(1);
    expect(mockedApi.readCoverImage).toHaveBeenCalledWith("b1");

    const importBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Import Backup"),
    )!;
    expect(importBtn).toBeDefined();
    importBtn.click();

    await vi.waitFor(() => {
      flushSync();
      expect(mockedApi.importBackup).toHaveBeenCalledTimes(1);
      expect(host.querySelectorAll(".book-card").length).toBe(3);
      expect(host.textContent).toContain("Imported Tale");
    });
  });
});
