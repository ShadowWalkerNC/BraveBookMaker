import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import type { BundleInspectionReport } from "../types";

vi.mock("svelte", () =>
  vi.importActual<typeof import("svelte")>("../../../node_modules/svelte/src/index-client.js"),
);
vi.mock("svelte/internal/init-operations", () =>
  vi.importActual("../../../node_modules/svelte/src/internal/init-operations.js"),
);

vi.mock("../api", () => ({
  pickAndInspectContentBundle: vi.fn(),
  commitContentBundle: vi.fn(),
  discardContentBundle: vi.fn(),
}));

import * as api from "../api";
import ContentBundleModal from "./ContentBundleModal.svelte";

const mockedApi = vi.mocked(api);
const mounted: Array<{ app: ReturnType<typeof mount>; host: HTMLElement }> = [];

function makeReport(overrides: Partial<BundleInspectionReport> = {}): BundleInspectionReport {
  return {
    bundle_token: "tok-123",
    bundle_sha256: "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
    source_label: "page-manifest.json",
    title: "Test Bundle Story",
    author: "Test Author",
    raw_audience: "7–9",
    resolved_age_band: "7-9",
    trim: "square-8x8",
    content_notice: "Private review fixture",
    rights_status: "unverified-private",
    rights_warning: "Rights are unverified by default (private local import only).",
    is_publication_cleared: false,
    duplicate_of_existing_book: false,
    existing_duplicate_book_ids: [],
    page_count: 1,
    cover_present: true,
    cover_filename: "cover.png",
    cover_sha256: "1111111111111111",
    cover_thumbnail_data_uri: "data:image/png;base64,iVBORw0KGgo=",
    cover_dimensions: [64, 64],
    matched_image_pages: [1],
    missing_image_pages: [],
    matched_audio_pages: [],
    missing_audio_pages: [1],
    duplicate_image_errors: [],
    validation_errors: [],
    manuscript_split_notice: null,
    is_complete_illustrated_book: true,
    can_commit: true,
    pages: [
      {
        position: 1,
        text_bytes: 12,
        text_preview: "Hello world.",
        has_art_note: true,
        image_filename: "01.png",
        image_sha256: "2222222222222222",
        image_thumbnail_data_uri: "data:image/png;base64,iVBORw0KGgo=",
        image_dimensions: [64, 64],
        audio_filename: null,
        audio_sha256: null,
      },
    ],
    ...overrides,
  };
}

function mountModal(onImported = vi.fn(), onClose = vi.fn()) {
  const host = document.createElement("div");
  document.body.appendChild(host);
  const app = mount(ContentBundleModal, { target: host, props: { onImported, onClose } });
  flushSync();
  mounted.push({ app, host });
  return { host, onImported, onClose };
}

beforeEach(() => {
  vi.clearAllMocks();
  // jsdom does not implement the browser top-layer API; simulate the
  // open/close attribute only. Real modality and layout need visual QA.
  Object.defineProperty(HTMLDialogElement.prototype, "showModal", { configurable: true, value: function(this: HTMLDialogElement) { this.setAttribute("open", ""); } });
  Object.defineProperty(HTMLDialogElement.prototype, "close", { configurable: true, value: function(this: HTMLDialogElement) { this.removeAttribute("open"); } });
});

afterEach(() => {
  for (const item of mounted.splice(0)) {
    unmount(item.app);
    item.host.remove();
  }
});

describe("ContentBundleModal", () => {
  it("opens a native dialog with a single content region and persistent independent actions", async () => {
    mockedApi.pickAndInspectContentBundle.mockResolvedValue(makeReport());
    const { host } = mountModal();
    const dialog = host.querySelector("dialog[open]") as HTMLDialogElement;
    expect(dialog).not.toBeNull();
    expect(dialog.getAttribute("aria-labelledby")).toBe("bundle-modal-title");
    expect(document.activeElement?.id).toBe("bundle-modal-title");
    const body = dialog.querySelector(".bundle-modal-body")!;
    const footer = dialog.querySelector(".bundle-modal-footer")!;
    expect(body.parentElement).toBe(dialog);
    expect(footer.parentElement).toBe(dialog);
    expect(body.contains(footer)).toBe(false);
    (Array.from(body.querySelectorAll("button")).find(b => b.textContent?.includes("Choose Bundle Folder"))!).click();
    await vi.waitFor(() => {
      flushSync();
      expect(body.querySelector(".bundle-page-list")).not.toBeNull();
      expect(footer.querySelector('[data-testid="confirm-rights"]')).not.toBeNull();
      expect(footer.textContent).toContain("Import as New Book");
    });
  });

  it("prevents escape and close during an in-flight commit, while preserving explicit confirmation", async () => {
    mockedApi.pickAndInspectContentBundle.mockResolvedValue(makeReport());
    let finish!: (book: any) => void;
    mockedApi.commitContentBundle.mockReturnValue(new Promise(r => finish = r));
    const { host, onClose, onImported } = mountModal();
    const dialog = host.querySelector("dialog")!;
    (Array.from(host.querySelectorAll("button")).find(b => b.textContent?.includes("Choose Bundle Folder"))!).click();
    const importButton = () => Array.from(host.querySelectorAll("button")).find(b => b.textContent?.includes("Import as New Book"))!;
    await vi.waitFor(() => { flushSync(); expect(importButton().disabled).toBe(true); });
    (host.querySelector('[data-testid="confirm-rights"]') as HTMLInputElement).click();
    flushSync();
    importButton().click();
    flushSync();
    expect(mockedApi.commitContentBundle).toHaveBeenCalledTimes(1);
    const cancel = new Event("cancel", { cancelable: true });
    dialog.dispatchEvent(cancel);
    expect(cancel.defaultPrevented).toBe(true);
    expect(onClose).not.toHaveBeenCalled();
    expect(Array.from(host.querySelectorAll("button")).filter(b => /Close|Cancel|Importing/.test(b.textContent ?? "")).every(b => b.disabled)).toBe(true);
    finish({ book: { id: "new" }, pages: [] });
    await vi.waitFor(() => expect(onImported).toHaveBeenCalledTimes(1));
  });

  it("restores opener focus and safely cancels through the dialog cancel event", async () => {
    const opener = document.createElement("button");
    document.body.appendChild(opener);
    opener.focus();
    try {
      const { host, onClose } = mountModal();
      const cancel = new Event("cancel", { cancelable: true });
      host.querySelector("dialog")!.dispatchEvent(cancel);
      expect(cancel.defaultPrevented).toBe(true);
      await vi.waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
      expect(document.activeElement).toBe(opener);
    } finally { opener.remove(); }
  });

  it("shows supplied source credits without implying publication clearance", async () => {
    mockedApi.pickAndInspectContentBundle.mockResolvedValue(makeReport({
      credits: "Historical author and edition attribution",
      dedication: "For the reader",
      cover_alt: "Original cover description",
    }));
    const { host } = mountModal();
    const pickBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Choose Bundle Folder"),
    ) as HTMLButtonElement;
    pickBtn.click();
    await vi.waitFor(() => {
      flushSync();
      expect(host.textContent).toContain("Historical author and edition attribution");
      expect(host.textContent).toContain("For the reader");
      expect(host.textContent).toContain("Original cover description");
      expect(host.textContent).toContain("Publication cleared: No");
    });
  });

  it("shows decoded thumbnails, rights warnings, and requires confirmation before commit", async () => {
    const rep = makeReport();
    mockedApi.pickAndInspectContentBundle.mockResolvedValue(rep);
    mockedApi.commitContentBundle.mockResolvedValue({
      book: { id: "b-new", title: rep.title } as any,
      pages: [],
    });

    const { host, onImported } = mountModal();
    const pickBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Choose Bundle Folder"),
    ) as HTMLButtonElement;
    pickBtn.click();

    await vi.waitFor(() => {
      flushSync();
      expect(host.textContent).toContain("Test Bundle Story");
      expect(host.textContent).toContain("unverified-private");
      expect(host.querySelectorAll("img.bundle-thumb").length).toBe(2);
    });

    const importBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Import as New Book"),
    ) as HTMLButtonElement;
    expect(importBtn.disabled).toBe(true);

    const confirmBox = host.querySelector('.bundle-confirm input[type="checkbox"]') as HTMLInputElement;
    confirmBox.click();
    flushSync();
    expect(importBtn.disabled).toBe(false);

    importBtn.click();
    await vi.waitFor(() => {
      expect(mockedApi.commitContentBundle).toHaveBeenCalledWith(
        rep.bundle_token,
        rep.bundle_sha256,
        true,
        false,
        false,
      );
      expect(onImported).toHaveBeenCalledTimes(1);
    });
  });

  it("blocks commit when validation or duplicate errors exist and discards token on close", async () => {
    const bad = makeReport({
      can_commit: false,
      validation_errors: ["Page 2 image is corrupt."],
      duplicate_image_errors: ["Duplicate image bytes detected across pages [1, 2]."],
    });
    mockedApi.pickAndInspectContentBundle.mockResolvedValue(bad);
    mockedApi.discardContentBundle.mockResolvedValue();

    const { host, onClose } = mountModal();
    const pickBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Choose Manifest / Manuscript"),
    ) as HTMLButtonElement;
    pickBtn.click();

    await vi.waitFor(() => {
      flushSync();
      expect(host.textContent).toContain("Import blocked");
      expect(host.textContent).toContain("Page 2 image is corrupt.");
      expect(host.textContent).toContain("Duplicate image bytes detected");
    });

    const importBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Import as New Book"),
    );
    expect(importBtn).toBeUndefined();

    const closeBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.trim() === "Close",
    ) as HTMLButtonElement;
    closeBtn.click();
    await vi.waitFor(() => {
      expect(mockedApi.discardContentBundle).toHaveBeenCalledWith("tok-123");
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });

  it("discards late async preview token if modal closes before pick resolves", async () => {
    let resolvePick!: (v: BundleInspectionReport | null) => void;
    mockedApi.pickAndInspectContentBundle.mockReturnValue(
      new Promise((r) => {
        resolvePick = r;
      }),
    );
    mockedApi.discardContentBundle.mockResolvedValue();

    const { host, onClose } = mountModal();
    const pickBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Choose Bundle Folder"),
    ) as HTMLButtonElement;
    pickBtn.click();
    flushSync();

    const closeBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.trim() === "Close",
    ) as HTMLButtonElement;
    closeBtn.click();
    flushSync();

    resolvePick(makeReport({ bundle_token: "late-tok-99" }));
    await vi.waitFor(() => {
      expect(mockedApi.discardContentBundle).toHaveBeenCalledWith("late-tok-99");
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });

  it("clears consumed report on commit failure and gates duplicate copy with explicit checkbox", async () => {
    const dupRep = makeReport({
      bundle_token: "dup-tok-1",
      duplicate_of_existing_book: true,
      existing_duplicate_book_ids: ["existing-book-1"],
    });
    mockedApi.pickAndInspectContentBundle.mockResolvedValue(dupRep);
    mockedApi.commitContentBundle.mockRejectedValueOnce(new Error("Bundle changed after preview."));

    const { host } = mountModal();
    const pickBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Choose Bundle Folder"),
    ) as HTMLButtonElement;
    pickBtn.click();

    await vi.waitFor(() => {
      flushSync();
      expect(host.textContent).toContain("Import another copy");
    });

    const rightsBox = host.querySelector('[data-testid="confirm-rights"]') as HTMLInputElement;
    const dupBox = host.querySelector('[data-testid="confirm-duplicate-copy"]') as HTMLInputElement;
    const importBtn = Array.from(host.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Import as New Book"),
    ) as HTMLButtonElement;

    rightsBox.click();
    flushSync();
    expect(importBtn.disabled).toBe(true);

    dupBox.click();
    flushSync();
    expect(importBtn.disabled).toBe(false);

    importBtn.click();
    await vi.waitFor(() => {
      flushSync();
      expect(mockedApi.commitContentBundle).toHaveBeenCalledWith(
        "dup-tok-1",
        dupRep.bundle_sha256,
        true,
        true,
        false,
      );
      expect(host.textContent).toContain("re-preview the bundle");
      expect(host.querySelector(".bundle-preview")).toBeNull();
    });
  });
});
