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
  listNarrationStatus: vi.fn(),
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
  mockedApi.listNarrationStatus.mockResolvedValue([]);
  mockedApi.getReaderState.mockResolvedValue([]);
  mockedApi.saveReaderState.mockImplementation(async (_id, pageKey, noteText, inkJson) => ({
    page_key: pageKey,
    note_text: noteText,
    ink_json: inkJson,
    updated_at: "1",
  }));
});

const origSpeechSynthesisDescriptor = Object.getOwnPropertyDescriptor(window, "speechSynthesis");
const origUtteranceDescriptor = Object.getOwnPropertyDescriptor(
  globalThis,
  "SpeechSynthesisUtterance",
);

afterEach(() => {
  while (mounted.length > 0) {
    const entry = mounted.pop()!;
    unmount(entry.app);
    entry.host.remove();
  }
  vi.restoreAllMocks();
  if (origSpeechSynthesisDescriptor) {
    Object.defineProperty(window, "speechSynthesis", origSpeechSynthesisDescriptor);
  } else {
    Reflect.deleteProperty(window, "speechSynthesis");
  }
  if (origUtteranceDescriptor) {
    Object.defineProperty(globalThis, "SpeechSynthesisUtterance", origUtteranceDescriptor);
  } else {
    Reflect.deleteProperty(globalThis, "SpeechSynthesisUtterance");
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
  Object.defineProperties(flow,{clientWidth:{configurable:true,value:400},clientHeight:{configurable:true,value:184},scrollWidth:{configurable:true,value:1672}});
  flow.dispatchEvent(new Event("scroll"));flushSync();
  const maxArt=Number.parseFloat(flow.style.getPropertyValue("--screen-art-height"));
  expect(maxArt).toBeGreaterThan(0);
  expect(maxArt).toBeLessThan(184);
  const next=Array.from(host.querySelectorAll("button")).find(b=>b.textContent?.trim()==="Next text")!;
  expect(next.disabled).toBe(false);next.click();flushSync();
  expect(flow.scrollLeft).toBe(424);
  expect(host.querySelector(".text-spread-nav")?.textContent).toContain("Screen 2 / 4");
  expect(host.querySelectorAll(".quiet-word").length).toBe(600);
  expect(host.querySelector(".quiet-word[data-word-index='599']")?.textContent).toBe("word599");
  expect(host.querySelector(".reader-count")?.textContent).toContain("Page 1 of 4");
  window.dispatchEvent(new KeyboardEvent("keydown",{key:"ArrowRight",cancelable:true}));flushSync();
  expect(flow.scrollLeft).toBe(848);
  Object.defineProperties(flow,{clientWidth:{configurable:true,value:500},scrollWidth:{configurable:true,value:2072}});
  flow.dispatchEvent(new Event("scroll"));flushSync();
  await vi.waitFor(()=>expect(flow.scrollLeft).toBe(1048));
  expect(host.querySelector(".reader-count")?.textContent).toContain("Page 1 of 4");
  const annotate=Array.from(host.querySelectorAll("button")).find(b=>b.textContent?.trim()==="Annotate")!;
  annotate.click();flushSync();
  expect(host.querySelector(".screen-page")).toBeNull();
  expect(host.querySelector(".quiet-ink.is-live")).not.toBeNull();
});

interface FakeUtterance {
  text: string;
  onboundary: ((ev: { charIndex: number }) => void) | null;
  onend: (() => void) | null;
  onerror: (() => void) | null;
}

function installFakeSpeech() {
  const spoken: FakeUtterance[] = [];
  class MockUtterance {
    text: string;
    onboundary: ((ev: { charIndex: number }) => void) | null = null;
    onend: (() => void) | null = null;
    onerror: (() => void) | null = null;
    constructor(text: string) {
      this.text = text;
    }
  }
  const cancel = vi.fn();
  const speak = vi.fn((u: FakeUtterance) => {
    spoken.push(u);
  });
  Object.defineProperty(globalThis, "SpeechSynthesisUtterance", {
    configurable: true,
    writable: true,
    value: MockUtterance,
  });
  Object.defineProperty(window, "speechSynthesis", {
    configurable: true,
    writable: true,
    value: { speak, cancel },
  });
  return { spoken, speak, cancel };
}

describe("FlatReader narration integration", () => {
  it("shows honest no-audio, missing-audio, load-failed, playback-failed, and speech-unavailable messages", async () => {
    // 1. Page 2 has no recorded audio attached
    const pub = makePublication();
    const { host: h1 } = mountReader(pub);
    (h1.querySelectorAll(".quiet-markers .quiet-marker")[2] as HTMLButtonElement).click();
    flushSync();
    await vi.waitFor(() => {
      flushSync();
      expect(h1.querySelector("audio")).toBeNull();
      expect(h1.textContent).toContain("No recorded narration attached to Page 2.");
    });

    // 2. Page 1 audio_file set, but storage returns null -> missing alert & notes honest
    mockedApi.readPageAudio.mockResolvedValueOnce(null);
    const { host: h2 } = mountReader(makePublication());
    (h2.querySelectorAll(".quiet-markers .quiet-marker")[1] as HTMLButtonElement).click();
    flushSync();
    await vi.waitFor(() => {
      flushSync();
      const alert = h2.querySelector('[role="alert"]');
      expect(alert?.textContent?.toLowerCase()).toContain("missing");
    });
    const notesBtn2 = Array.from(h2.querySelectorAll(".quiet-tools button")).find(
      (b) => b.textContent?.trim() === "Notes",
    ) as HTMLButtonElement;
    notesBtn2.click();
    flushSync();
    expect(h2.querySelector("#quiet-study-panel")?.textContent).not.toContain(
      "Recorded narration ready.",
    );

    // 3. Page 1 readPageAudio rejects -> load failure alert
    mockedApi.readPageAudio.mockRejectedValueOnce(new Error("Disk read error"));
    const { host: h3 } = mountReader(makePublication());
    (h3.querySelectorAll(".quiet-markers .quiet-marker")[1] as HTMLButtonElement).click();
    flushSync();
    await vi.waitFor(() => {
      flushSync();
      const alert = h3.querySelector('[role="alert"]');
      expect(alert?.textContent).toContain("Disk read error");
    });

    // 4. Audio play() rejects -> playback failure alert
    vi.spyOn(HTMLMediaElement.prototype, "play").mockRejectedValueOnce(
      new Error("Audio codec blocked"),
    );
    const { host: h4 } = mountReader(makePublication());
    (h4.querySelectorAll(".quiet-markers .quiet-marker")[1] as HTMLButtonElement).click();
    await vi.waitFor(() => {
      flushSync();
      expect(h4.querySelector(".reader-audio-bar audio")).not.toBeNull();
    });
    const playBtn4 = Array.from(h4.querySelectorAll(".reader-audio-bar button")).find(
      (b) => b.textContent?.trim() === "Play",
    ) as HTMLButtonElement;
    playBtn4.click();
    await vi.waitFor(() => {
      flushSync();
      expect(h4.querySelector('[role="alert"]')?.textContent).toContain("Audio codec blocked");
    });

    // 5. Tapping a word when speechSynthesis is absent -> honest unavailable alert
    Object.defineProperty(window, "speechSynthesis", {
      configurable: true,
      writable: true,
      value: undefined,
    });
    const wordEl = h4.querySelector('.quiet-word[data-word-index="0"]') as HTMLElement;
    wordEl.click();
    await vi.waitFor(() => {
      flushSync();
      expect(h4.querySelector('[role="alert"]')?.textContent?.toLowerCase()).toContain(
        "unavailable",
      );
    });
  });

  it("highlights active word on speechSynthesis boundary events and clears on stop", async () => {
    const speech = installFakeSpeech();
    const { host } = mountReader(makePublication());
    (host.querySelectorAll(".quiet-markers .quiet-marker")[1] as HTMLButtonElement).click();
    await vi.waitFor(() => {
      flushSync();
      expect(host.querySelector('.quiet-word[data-word-index="0"]')).not.toBeNull();
    });

    (host.querySelector('.quiet-word[data-word-index="0"]') as HTMLElement).click();
    flushSync();

    expect(speech.speak).toHaveBeenCalledTimes(1);
    const utter = speech.spoken[0];
    const w0 = host.querySelector('.quiet-word[data-word-index="0"]')!;
    expect(w0.classList.contains("is-active-word")).toBe(true);
    expect(w0.getAttribute("aria-current")).toBe("true");

    // Advance boundary to "velvet" (index 3)
    utter.onboundary?.({ charIndex: utter.text.indexOf("velvet") });
    flushSync();
    expect(w0.classList.contains("is-active-word")).toBe(false);
    expect(
      host.querySelector('.quiet-word[data-word-index="3"]')?.classList.contains("is-active-word"),
    ).toBe(true);

    // Advance boundary to "flew" (index 5)
    utter.onboundary?.({ charIndex: utter.text.indexOf("flew") });
    flushSync();
    expect(
      host.querySelector('.quiet-word[data-word-index="3"]')?.classList.contains("is-active-word"),
    ).toBe(false);
    expect(
      host.querySelector('.quiet-word[data-word-index="5"]')?.classList.contains("is-active-word"),
    ).toBe(true);

    // Stop reading cancels speech and clears highlight
    const stopReadingBtn = Array.from(host.querySelectorAll(".quiet-tools button")).find(
      (b) => b.textContent?.trim() === "Stop reading",
    ) as HTMLButtonElement;
    expect(stopReadingBtn).toBeTruthy();
    stopReadingBtn.click();
    flushSync();
    expect(speech.cancel).toHaveBeenCalled();
    expect(host.querySelector(".quiet-word.is-active-word")).toBeNull();
  });

  it("enforces mutual exclusion between recorded audio and device voice", async () => {
    const speech = installFakeSpeech();
    const playSpy = vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    const pauseSpy = vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});

    const { host } = mountReader(makePublication());
    (host.querySelectorAll(".quiet-markers .quiet-marker")[1] as HTMLButtonElement).click();
    await vi.waitFor(() => {
      flushSync();
      expect(host.querySelector(".reader-audio-bar audio")).not.toBeNull();
    });

    const getPlayBtn = () =>
      Array.from(host.querySelectorAll(".reader-audio-bar button")).find((b) => {
        const t = b.textContent?.trim();
        return t === "Play" || t === "Pause";
      }) as HTMLButtonElement;

    getPlayBtn().click();
    await vi.waitFor(() => {
      flushSync();
      expect(playSpy).toHaveBeenCalledTimes(1);
      expect(getPlayBtn().textContent?.trim()).toBe("Pause");
    });

    // Tapping a word pauses recorded audio and starts device voice
    pauseSpy.mockClear();
    (host.querySelector('.quiet-word[data-word-index="0"]') as HTMLElement).click();
    flushSync();
    expect(pauseSpy).toHaveBeenCalled();
    expect(speech.speak).toHaveBeenCalledTimes(1);
    expect(getPlayBtn().textContent?.trim()).toBe("Play");
    expect(
      host.querySelector('.quiet-word[data-word-index="0"]')?.classList.contains("is-active-word"),
    ).toBe(true);

    // Clicking Play cancels device voice, clears highlight, and resumes recorded audio
    speech.cancel.mockClear();
    getPlayBtn().click();
    await vi.waitFor(() => {
      flushSync();
      expect(speech.cancel).toHaveBeenCalled();
      expect(host.querySelector(".quiet-word.is-active-word")).toBeNull();
      expect(playSpy).toHaveBeenCalledTimes(2);
    });
  });

  it("supports pause without reset and stop with currentTime reset to 0", async () => {
    vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    const pauseSpy = vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});

    const { host } = mountReader(makePublication());
    (host.querySelectorAll(".quiet-markers .quiet-marker")[1] as HTMLButtonElement).click();
    await vi.waitFor(() => {
      flushSync();
      expect(host.querySelector(".reader-audio-bar audio")).not.toBeNull();
    });

    const audio = host.querySelector(".reader-audio-bar audio") as HTMLAudioElement;
    const getBtn = (label: string) =>
      Array.from(host.querySelectorAll(".reader-audio-bar button")).find(
        (b) => b.textContent?.trim() === label,
      ) as HTMLButtonElement;

    getBtn("Play").click();
    await vi.waitFor(() => {
      flushSync();
      expect(getBtn("Pause")).toBeTruthy();
    });

    // Simulate playback progress then Pause (must NOT reset currentTime)
    audio.currentTime = 4.2;
    pauseSpy.mockClear();
    getBtn("Pause").click();
    flushSync();
    expect(pauseSpy).toHaveBeenCalled();
    expect(audio.currentTime).toBe(4.2);
    expect(getBtn("Play")).toBeTruthy();

    // Resume then click Stop (must reset currentTime to 0 and pause)
    getBtn("Play").click();
    await vi.waitFor(() => {
      flushSync();
      expect(getBtn("Pause")).toBeTruthy();
    });
    const stopBtn = getBtn("Stop");
    expect(stopBtn).toBeTruthy();
    pauseSpy.mockClear();
    stopBtn.click();
    flushSync();
    expect(pauseSpy).toHaveBeenCalled();
    expect(audio.currentTime).toBe(0);
    expect(getBtn("Play")).toBeTruthy();
  });

  it("ignores stale utterance onerror callbacks and stale async page audio loads", async () => {
    const speech = installFakeSpeech();
    let resolvePage1Audio!: (v: string | null) => void;
    mockedApi.readPageAudio.mockImplementationOnce(
      () => new Promise((resolve) => { resolvePage1Audio = resolve; }),
    );

    const { host } = mountReader(makePublication());
    const markers = host.querySelectorAll(".quiet-markers .quiet-marker") as NodeListOf<HTMLButtonElement>;

    // Start async load on Page 1, then immediately navigate to Page 2 (no audio)
    markers[1].click();
    flushSync();
    markers[2].click();
    flushSync();

    // Late resolution for Page 1 must NOT attach audio onto Page 2
    resolvePage1Audio("data:audio/wav;base64,STALE_P1");
    await new Promise((r) => setTimeout(r, 10));
    flushSync();
    expect(host.querySelector(".reader-count")?.textContent?.trim()).toBe("Page 2 of 4");
    expect(host.querySelector(".reader-audio-bar audio")).toBeNull();

    // Rapid word tap: utterance 1 error arriving after utterance 2 starts must be ignored
    (host.querySelector('.quiet-word[data-word-index="0"]') as HTMLElement).click();
    flushSync();
    (host.querySelector('.quiet-word[data-word-index="2"]') as HTMLElement).click();
    flushSync();
    expect(speech.spoken.length).toBe(2);

    speech.spoken[0].onerror?.();
    flushSync();
    expect(host.querySelector('[role="alert"]')).toBeNull();
    expect(
      host.querySelector('.quiet-word[data-word-index="2"]')?.classList.contains("is-active-word"),
    ).toBe(true);
  });

  it("displays stale and unverified narration freshness notices", async () => {
    mockedApi.listNarrationStatus.mockResolvedValueOnce([
      {
        page_id: "p1",
        position: 1,
        has_audio: true,
        source_kind: "recorded",
        voice_name: "",
        speech_rate: 0,
        is_stale: true,
        freshness: "stale",
      },
    ]);
    const { host: hStale } = mountReader(makePublication());
    (hStale.querySelectorAll(".quiet-markers .quiet-marker")[1] as HTMLButtonElement).click();
    await vi.waitFor(() => {
      flushSync();
      expect(hStale.textContent?.toLowerCase()).toContain("out of date");
    });

    mockedApi.listNarrationStatus.mockResolvedValueOnce([
      {
        page_id: "p1",
        position: 1,
        has_audio: true,
        source_kind: "unverified",
        voice_name: "",
        speech_rate: 0,
        is_stale: false,
        freshness: "unverified",
      },
    ]);
    const { host: hUnv } = mountReader(makePublication());
    (hUnv.querySelectorAll(".quiet-markers .quiet-marker")[1] as HTMLButtonElement).click();
    await vi.waitFor(() => {
      flushSync();
      expect(hUnv.textContent?.toLowerCase()).toContain("unverified");
    });
  });
});
