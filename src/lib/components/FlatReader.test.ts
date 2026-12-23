import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import type { Publication } from "../types";

vi.mock("svelte", () =>
  vi.importActual<typeof import("svelte")>("../../../node_modules/svelte/src/index-client.js"),
);
vi.mock("svelte/internal/init-operations", () =>
  vi.importActual("../../../node_modules/svelte/src/internal/init-operations.js"),
);

vi.mock("../api", () => ({
  readCoverImage: vi.fn(),
  readPageImage: vi.fn(),
  readPageAudio: vi.fn(),
}));

import * as api from "../api";
import FlatReader from "./FlatReader.svelte";

const mockedApi = vi.mocked(api);
const mounted: Array<{ app: ReturnType<typeof mount>; host: HTMLElement }> = [];

function makePublication(overrides: Partial<Publication> = {}): Publication {
  return {
    format: "pagemaster-publication",
    version: 1,
    id: "pub-1",
    title: "The Velvet Owl",
    author: "Nate",
    age_band: "4-7",
    trim: "square-8x8",
    cover_color: "#2a5c4f",
    cover_image: "cover.png",
    cover_alt: "An owl on a pine branch",
    created_at: "100",
    updated_at: "200",
    pages: [
      {
        id: "p1",
        text: "# Night Sky\nThe **velvet** owl *flew*.",
        text_align: "left",
        font_size: "md",
        layout: "art-top",
        image_file: "p1.png",
        image_alt: "Owl under stars",
        image_fit: "cover",
        audio_file: "p1-audio.wav",
      },
      {
        id: "p2",
        text: "Two friends by the river.",
        text_align: "center",
        font_size: "lg",
        layout: "side-by-side",
        image_file: "p2.png",
        image_alt: "River scene",
        image_fit: "contain",
        audio_file: null,
      },
      {
        id: "p3",
        text: "Across the wide moonlit valley.",
        text_align: "right",
        font_size: "sm",
        layout: "full-bleed",
        image_file: "p3.png",
        image_alt: "Valley scene",
        image_fit: "cover",
        audio_file: null,
      },
      {
        id: "p4",
        text: "Quietly asleep at dawn.",
        text_align: "left",
        font_size: "md",
        layout: "text-only",
        image_file: "p4-ignored.png",
        image_alt: "Should not render on text-only",
        image_fit: "contain",
        audio_file: null,
      },
    ],
    assets: [],
    ...overrides,
  };
}

function mountReader(publication: Publication) {
  const host = document.createElement("div");
  document.body.appendChild(host);
  const onBack = vi.fn();
  const app = mount(FlatReader, {
    target: host,
    props: { publication, onBack },
  });
  flushSync();
  mounted.push({ app, host });
  return { host, onBack };
}

beforeEach(() => {
  vi.clearAllMocks();
  mockedApi.readCoverImage.mockResolvedValue("data:image/png;base64,COVER");
  mockedApi.readPageImage.mockImplementation(async (_bookId, pageId) => {
    return `data:image/png;base64,PAGE_${pageId}`;
  });
  mockedApi.readPageAudio.mockResolvedValue("data:audio/wav;base64,UklGRg==");
});

afterEach(() => {
  while (mounted.length > 0) {
    const entry = mounted.pop()!;
    unmount(entry.app);
    entry.host.remove();
  }
});

describe("FlatReader", () => {
  it("renders Cover page at index 0 with coverUri, cover_color, and Cover label", async () => {
    const pub = makePublication();
    const { host } = mountReader(pub);

    const countEl = host.querySelector(".reader-count")!;
    expect(countEl.textContent?.trim()).toBe("Cover");

    const coverEl = host.querySelector(".reader-cover") as HTMLElement;
    expect(coverEl).not.toBeNull();
    expect(coverEl.getAttribute("style")).toContain("--cover-color: #2a5c4f");

    const buttons = host.querySelectorAll(".reader-nav button");
    const prevBtn = buttons[0] as HTMLButtonElement;
    const nextBtn = buttons[1] as HTMLButtonElement;
    expect(prevBtn.disabled).toBe(true);
    expect(nextBtn.disabled).toBe(false);

    await vi.waitFor(() => {
      flushSync();
      const img = coverEl.querySelector(".reader-cover-art img") as HTMLImageElement | null;
      expect(img).not.toBeNull();
      expect(img?.src).toBe("data:image/png;base64,COVER");
      expect(img?.alt).toBe("An owl on a pine branch");
    });
    expect(mockedApi.readCoverImage).toHaveBeenCalledWith("pub-1");
  });

  it("navigates pages 1..N, applies all 4 layouts, suppresses art on text-only, and disables Next at end", async () => {
    const pub = makePublication();
    const { host, onBack } = mountReader(pub);

    const getNavButtons = () => {
      const btns = host.querySelectorAll(".reader-nav button");
      return {
        prev: btns[0] as HTMLButtonElement,
        next: btns[1] as HTMLButtonElement,
      };
    };

    // Page 1: art-top
    getNavButtons().next.click();
    flushSync();
    expect(host.querySelector(".reader-count")?.textContent?.trim()).toBe("Page 1 of 4");
    expect(host.querySelector(".reader-page.reader-layout-art-top")).not.toBeNull();
    expect(host.querySelector(".story-render h3")?.textContent).toBe("Night Sky");
    expect(host.querySelector(".story-render strong")?.textContent).toBe("velvet");
    expect(host.querySelector(".story-render em")?.textContent).toBe("flew");
    await vi.waitFor(() => {
      flushSync();
      const artImg = host.querySelector(".reader-art img");
      expect(artImg?.getAttribute("src")).toBe("data:image/png;base64,PAGE_p1");
      expect(artImg?.classList.contains("fit-cover")).toBe(true);
      expect(host.querySelector(".reader-audio-bar audio")?.getAttribute("src")).toBe(
        "data:audio/wav;base64,UklGRg==",
      );
    });

    // Toggle Auto-turn pages and verify ended event advances to page 2
    const autoBtn = Array.from(host.querySelectorAll(".reader-audio-bar button")).find((b) =>
      b.textContent?.includes("Auto-turn"),
    ) as HTMLButtonElement;
    expect(autoBtn.getAttribute("aria-pressed")).toBe("false");
    autoBtn.click();
    flushSync();
    expect(autoBtn.getAttribute("aria-pressed")).toBe("true");
    host.querySelector(".reader-audio-bar audio")?.dispatchEvent(new Event("ended"));
    flushSync();
    expect(host.querySelector(".reader-count")?.textContent?.trim()).toBe("Page 2 of 4");
    expect(host.querySelector(".reader-page.reader-layout-side-by-side")).not.toBeNull();

    // Page 3: full-bleed
    getNavButtons().next.click();
    flushSync();
    expect(host.querySelector(".reader-count")?.textContent?.trim()).toBe("Page 3 of 4");
    expect(host.querySelector(".reader-page.reader-layout-full-bleed")).not.toBeNull();

    // Page 4: text-only (last page -> Next disabled, illustration suppressed)
    getNavButtons().next.click();
    flushSync();
    expect(host.querySelector(".reader-count")?.textContent?.trim()).toBe("Page 4 of 4");
    const lastPage = host.querySelector(".reader-page.reader-layout-text-only")!;
    expect(lastPage).not.toBeNull();
    expect(lastPage.classList.contains("has-art")).toBe(false);
    expect(host.querySelector(".reader-art")).toBeNull();
    expect(mockedApi.readPageImage).not.toHaveBeenCalledWith("pub-1", "p4");
    expect(getNavButtons().next.disabled).toBe(true);

    // Escape goes back
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    expect(onBack).toHaveBeenCalledTimes(1);
  });
});
