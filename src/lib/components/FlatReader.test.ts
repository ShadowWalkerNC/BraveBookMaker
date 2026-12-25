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
  getReaderState: vi.fn(),
  saveReaderState: vi.fn(),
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
    dedication: "For Hannah",
    credits: "Art by Jordan",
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
        caption: "Owl plate caption",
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
        caption: "",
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
        caption: "",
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
        caption: "",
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
  mockedApi.getReaderState.mockResolvedValue([]);
  mockedApi.saveReaderState.mockImplementation(async (_id, pageKey, noteText, inkJson) => ({
    page_key: pageKey,
    note_text: noteText,
    ink_json: inkJson,
    updated_at: "1",
  }));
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

  it("shows markers, word taps, and a captioned margin plate", async () => {
    const pub = makePublication();
    const { host } = mountReader(pub);

    expect(host.querySelector(".quiet-desk")).not.toBeNull();
    const markers = host.querySelectorAll(".quiet-markers .quiet-marker");
    expect(markers.length).toBe(5);
    expect((markers[0] as HTMLButtonElement).getAttribute("aria-label")).toBe("Go to cover");
    expect(markers[0].classList.contains("is-current")).toBe(true);

    (markers[3] as HTMLButtonElement).click();
    flushSync();
    expect(host.querySelector(".reader-count")?.textContent?.trim()).toBe("Page 3 of 4");
    expect(markers[3].classList.contains("is-current")).toBe(true);

    (markers[1] as HTMLButtonElement).click();
    flushSync();
    expect(host.querySelector(".quiet-voice-hint")?.textContent?.trim()).toBe(
      "Tap a word to hear the page read from there (device voice).",
    );
    expect(
      host.querySelector('.quiet-word[data-word-index="0"]')?.textContent,
    ).toBe("Night");
    expect(host.querySelector(".story-render strong")?.textContent).toBe("velvet");

    await vi.waitFor(() => {
      flushSync();
      expect(host.querySelector(".quiet-plate figcaption")?.textContent).toBe(
        "Owl plate caption",
      );
    });

    // Page 2 has image_alt only (empty caption) -> must NOT print image_alt as a visible caption.
    (markers[2] as HTMLButtonElement).click();
    flushSync();
    await vi.waitFor(() => {
      flushSync();
      expect(host.querySelector(".quiet-plate img")?.getAttribute("alt")).toBe("River scene");
      expect(host.querySelector(".quiet-plate figcaption")).toBeNull();
    });
  });

  it("toggles annotate, notes, type size, and desk theme with persistence", () => {
    const pub = makePublication();
    const { host, onBack } = mountReader(pub);

    const toolBtn = (label: string) =>
      Array.from(host.querySelectorAll(".quiet-tools button")).find(
        (b) => b.textContent?.trim() === label,
      ) as HTMLButtonElement;

    toolBtn("Annotate").click();
    flushSync();
    expect(toolBtn("Annotate").getAttribute("aria-pressed")).toBe("true");
    expect(host.querySelector(".quiet-ink.is-live")).not.toBeNull();
    expect(toolBtn("Undo stroke").disabled).toBe(true);
    expect(toolBtn("Clear ink").disabled).toBe(true);
    toolBtn("Annotate").click();
    flushSync();
    expect(host.querySelector(".quiet-ink.is-live")).toBeNull();

    toolBtn("Notes").click();
    flushSync();
    const panel = host.querySelector("#quiet-study-panel");
    expect(panel).not.toBeNull();
    expect(panel?.textContent).toContain("The Velvet Owl");
    expect(panel?.textContent).toContain("For Hannah");
    expect(panel?.textContent).toContain("Art by Jordan");
    expect(panel?.textContent).toContain("the author's original text");
    expect(panel?.textContent).toContain("Private local notes");
    const area = panel?.querySelector("#quiet-notes-input") as HTMLTextAreaElement;
    area.value = "Owl note";
    area.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(localStorage.getItem("pagemaster.notes.v1.pub-1.cover")).toBe("Owl note");

    // Turning pages flushes pending durable SQLite reader note save immediately.
    (host.querySelectorAll(".reader-nav button")[1] as HTMLButtonElement).click();
    flushSync();
    expect(mockedApi.saveReaderState).toHaveBeenCalledWith("pub-1", "cover", "Owl note", "[]");

    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    flushSync();
    expect(host.querySelector("#quiet-study-panel")).toBeNull();
    expect(onBack).not.toHaveBeenCalled();

    toolBtn("A+").click();
    flushSync();
    expect(host.querySelector(".quiet-scale-label")?.textContent?.trim()).toBe("110%");
    expect(localStorage.getItem("pagemaster.readerSettings.v1")).toContain('"typeScale":1.1');

    toolBtn("Dark").click();
    flushSync();
    expect(host.querySelector(".quiet-desk.desk-dark")).not.toBeNull();
    expect(localStorage.getItem("pagemaster.readerSettings.v1")).toContain('"deskTheme":"dark"');

    localStorage.clear();
  });

  it("opens at initialIndex, reports page turns, and keeps nav above the page", () => {
    const pub = makePublication();
    const onIndexChange = vi.fn();
    const host = document.createElement("div");
    document.body.appendChild(host);
    const app = mount(FlatReader, {
      target: host,
      props: { publication: pub, onBack: vi.fn(), initialIndex: 2, onIndexChange },
    });
    flushSync();
    mounted.push({ app, host });

    expect(host.querySelector(".reader-count")?.textContent?.trim()).toBe("Page 2 of 4");

    // Previous/Next sit above the page so they are visible without scrolling.
    const nav = host.querySelector(".reader-nav")!;
    const page = host.querySelector(".reader-page")!;
    expect(nav.compareDocumentPosition(page) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    (host.querySelectorAll(".reader-nav button")[1] as HTMLButtonElement).click();
    flushSync();
    expect(host.querySelector(".reader-count")?.textContent?.trim()).toBe("Page 3 of 4");
    expect(onIndexChange).toHaveBeenCalledWith(3);
  });
});

it("keeps all source word anchors while paging the bounded reading screens",async()=>{
  const pub=makePublication();
  const prose=Array.from({length:600},(_,i)=>"word"+i).join(" ");
  pub.pages[0].text=prose;
  const {host}=mountReader(pub);
  (host.querySelectorAll(".reader-nav button")[1] as HTMLButtonElement).click();flushSync();
  await vi.waitFor(()=>expect(host.querySelectorAll(".quiet-word").length).toBe(600));
  const flow=host.querySelector(".screen-flow") as HTMLDivElement;
  Object.defineProperties(flow,{clientWidth:{configurable:true,value:400},scrollWidth:{configurable:true,value:1672}});
  flow.dispatchEvent(new Event("scroll"));flushSync();
  const next=Array.from(host.querySelectorAll("button")).find(b=>b.textContent?.trim()==="Next text")!;
  expect(next.disabled).toBe(false);next.click();flushSync();
  expect(flow.scrollLeft).toBe(424);
  expect(host.querySelector(".text-spread-nav")?.textContent).toContain("Screen 2 / 4");
  expect(host.querySelectorAll(".quiet-word").length).toBe(600);
  expect(host.querySelector(".quiet-word[data-word-index='599']")?.textContent).toBe("word599");
  expect(host.querySelector(".reader-count")?.textContent).toContain("Page 1 of 4");
  window.dispatchEvent(new KeyboardEvent("keydown",{key:"ArrowRight",cancelable:true}));flushSync();
  expect(flow.scrollLeft).toBe(848);
  expect(host.querySelector(".reader-count")?.textContent).toContain("Page 1 of 4");
  const annotate=Array.from(host.querySelectorAll("button")).find(b=>b.textContent?.trim()==="Annotate")!;
  annotate.click();flushSync();
  expect(host.querySelector(".screen-page")).toBeNull();
  expect(host.querySelector(".quiet-ink.is-live")).not.toBeNull();
});
