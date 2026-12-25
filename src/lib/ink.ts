/**
 * Hand margin annotation ink for the quiet reader.
 * Strokes use normalized 0..1 coordinates relative to the page sheet,
 * so they survive resize and redraw with devicePixelRatio scaling.
 */

export interface InkPoint {
  x: number;
  y: number;
}

export interface InkStroke {
  points: InkPoint[];
}

export type InkStrokes = InkStroke[];

export const INK_STORAGE_PREFIX = "pagemaster.ink.v1";
export const INK_COLOR = "#8a3d12";
export const INK_ALPHA = 0.85;
export const INK_WIDTH = 2.5;
export const COVER_PAGE_ID = "cover";

export function clamp01(value: number): number {
  if (!Number.isFinite(value)) return 0;
  if (value < 0) return 0;
  if (value > 1) return 1;
  return value;
}

export function inkKey(bookId: string, pageId: string): string {
  return `${INK_STORAGE_PREFIX}.${bookId}.${pageId}`;
}

function clampPoint(p: InkPoint): InkPoint {
  return { x: clamp01(p.x), y: clamp01(p.y) };
}

export function normalizePoint(
  clientX: number,
  clientY: number,
  rectLeft: number,
  rectTop: number,
  rectWidth: number,
  rectHeight: number,
): InkPoint {
  if (!Number.isFinite(clientX) || !Number.isFinite(clientY)) return { x: 0, y: 0 };
  if (!(rectWidth > 0) || !(rectHeight > 0)) return { x: 0, y: 0 };
  return {
    x: clamp01((clientX - rectLeft) / rectWidth),
    y: clamp01((clientY - rectTop) / rectHeight),
  };
}

export function serialize(strokes: InkStrokes): string {
  const cleaned: InkStrokes = [];
  for (const stroke of strokes) {
    if (!stroke || !Array.isArray(stroke.points)) continue;
    const points: InkPoint[] = [];
    for (const p of stroke.points) {
      if (!p || typeof p.x !== "number" || typeof p.y !== "number") continue;
      if (!Number.isFinite(p.x) || !Number.isFinite(p.y)) continue;
      points.push(clampPoint(p));
    }
    if (points.length > 0) cleaned.push({ points });
  }
  return JSON.stringify(cleaned);
}

export function parse(raw: string | null | undefined): InkStrokes {
  if (typeof raw !== "string" || raw.trim() === "") return [];
  let data: unknown;
  try {
    data = JSON.parse(raw);
  } catch {
    return [];
  }
  if (!Array.isArray(data)) return [];
  const out: InkStrokes = [];
  for (const entry of data) {
    if (!entry || typeof entry !== "object") return [];
    const pointsRaw = (entry as { points?: unknown }).points;
    if (!Array.isArray(pointsRaw)) return [];
    const points: InkPoint[] = [];
    for (const p of pointsRaw) {
      if (!p || typeof p !== "object") return [];
      const { x, y } = p as { x?: unknown; y?: unknown };
      if (typeof x !== "number" || typeof y !== "number") return [];
      if (!Number.isFinite(x) || !Number.isFinite(y)) return [];
      points.push({ x: clamp01(x), y: clamp01(y) });
    }
    if (points.length > 0) out.push({ points });
  }
  return out;
}

function storage(): Storage | null {
  try {
    if (typeof localStorage === "undefined") return null;
    return localStorage;
  } catch {
    return null;
  }
}

export function loadInk(bookId: string, pageId: string): InkStrokes {
  const store = storage();
  if (!store) return [];
  try {
    return parse(store.getItem(inkKey(bookId, pageId)));
  } catch {
    return [];
  }
}

export function saveInk(bookId: string, pageId: string, strokes: InkStrokes): void {
  const store = storage();
  if (!store) return;
  try {
    store.setItem(inkKey(bookId, pageId), serialize(strokes));
  } catch {
    // Private mode or quota: ink stays in memory for this session.
  }
}

export function clearInk(bookId: string, pageId: string): void {
  const store = storage();
  if (!store) return;
  try {
    store.removeItem(inkKey(bookId, pageId));
  } catch {
    // Ignore storage errors on clear.
  }
}
