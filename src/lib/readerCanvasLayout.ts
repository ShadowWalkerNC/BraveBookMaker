import { parseStoryBlocks } from "./richtext";
import type { Publication, PublicationPage } from "./types";

export type TextMeasurer = (font: string, text: string) => number;
export interface CanvasTextLine { text: string; font: string; y: number }

/** The 3D canvas is a fixed-size preview, never an alternate source of text. */
export function wrapCanvasLines(measure: TextMeasurer, font: string, text: string, maxWidth: number): string[] | null {
  const words = text.split(/\s+/).filter(Boolean);
  let current = "";
  const lines: string[] = [];
  for (const word of words) {
    if (measure(font, word) > maxWidth) return null;
    const next = current ? `${current} ${word}` : word;
    if (measure(font, next) <= maxWidth) current = next;
    else {
      if (current) lines.push(current);
      current = word;
    }
  }
  if (current) lines.push(current);
  return lines;
}

export function canvasPageLines(page: PublicationPage, measure: TextMeasurer, hasArt: boolean): CanvasTextLine[] | null {
  // These authored treatments are not supported by the texture renderer.
  if (page.caption.trim() || (hasArt && (page.layout !== "art-top" || page.image_fit !== "contain"))) return null;
  const size = page.font_size === "lg" ? 34 : page.font_size === "sm" ? 24 : 28;
  let y = hasArt ? 472 : 86;
  const result: CanvasTextLine[] = [];
  for (const block of parseStoryBlocks(page.text)) {
    if (block.runs.some((run) => run.kind !== "plain")) return null;
    const font = block.type === "heading" ? `bold ${size + 8}px Georgia, serif` : `${size}px Georgia, serif`;
    const lines = wrapCanvasLines(measure, font, block.runs.map((r) => r.text).join(""), 536);
    if (lines === null) return null;
    for (const text of lines) {
      if (y > 720) return null;
      result.push({ text, font, y });
      y += size * 1.45;
    }
    y += size * 0.45;
  }
  return result;
}

export function canvasPreviewIssue(publication: Publication, measure: TextMeasurer): string | null {
  const title = wrapCanvasLines(measure, "bold 42px Georgia, serif", publication.title, 520);
  if (!title || title.length > 2 || measure("600 26px system-ui, sans-serif", `by ${publication.author}`) > 560) {
    return "The cover text needs the flowing reader.";
  }
  for (const page of publication.pages) {
    const hasArt = !!page.image_file && page.layout !== "text-only";
    if (canvasPageLines(page, measure, hasArt) === null) {
      return "A page needs more space or artwork/caption formatting than the 3D preview can show.";
    }
  }
  return null;
}


/** A flowing reader can be very tall. Keep annotation backing memory bounded. */
export function inkCanvasBackingSize(width: number, height: number, deviceScale: number): { width: number; height: number } {
  const maxAxis = 8192, maxPixels = 8_000_000;
  if (!(width > 0 && height > 0 && Number.isFinite(width) && Number.isFinite(height))) {
    return { width: 1, height: 1 };
  }
  const dpr = Math.min(Math.max(deviceScale || 1, 0.01), 3, maxAxis / width, maxAxis / height, Math.sqrt(maxPixels / width / height));
  return { width: Math.max(1, Math.floor(width * dpr)), height: Math.max(1, Math.floor(height * dpr)) };
}


/** Every declared image must resolve and decode before the 3D preview appears.
 * Load sequentially, with a bounded decoded-art budget; unavailable means fallback.
 */
export async function loadExpectedArtwork<T extends { width: number; height: number }>(
  requests: readonly { key: string; read: () => Promise<string | null> }[],
  decode: (uri: string) => Promise<T>,
  active: () => boolean = () => true,
  totalTimeoutMs = 30_000,
): Promise<Record<string, T>> {
  const images: Record<string, T> = {};
  let pixels = 0;
  const deadline = performance.now() + totalTimeoutMs;
  async function withinDeadline<R>(work: () => Promise<R>): Promise<R> {
    const remaining = deadline - performance.now();
    if (remaining <= 0 || !active()) throw new Error("Artwork load expired.");
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      return await Promise.race([
        work(),
        new Promise<never>((_, reject) => {
          timer = setTimeout(() => reject(new Error("Artwork load expired.")), remaining);
        }),
      ]);
    } finally {
      if (timer !== undefined) clearTimeout(timer);
    }
  }
  for (const { key, read } of requests) {
    if (!active()) throw new Error("Artwork load cancelled.");
    const uri = await withinDeadline(read);
    if (!active()) throw new Error("Artwork load cancelled.");
    if (!uri) throw new Error("Declared artwork is unavailable.");
    const image = await withinDeadline(() => decode(uri));
    if (!active()) throw new Error("Artwork load cancelled.");
    if (!(image.width > 0 && image.height > 0 && Number.isFinite(image.width) && Number.isFinite(image.height))) {
      throw new Error("Declared artwork could not be decoded.");
    }
    pixels += image.width * image.height;
    if (pixels > 16_000_000) throw new Error("Artwork needs the flowing reader.");
    if (Object.hasOwn(images, key)) throw new Error("Duplicate artwork identity.");
    images[key] = image;
  }
  return images;
}
