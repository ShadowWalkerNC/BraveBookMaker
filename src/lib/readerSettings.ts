/**
 * Persisted quiet reader display settings: type scale and desk theme.
 * Stored in one localStorage record with validation on load.
 */

export type DeskTheme = "paper" | "cream" | "dark";

export interface ReaderSettings {
  typeScale: number;
  deskTheme: DeskTheme;
}

export const READER_SETTINGS_KEY = "pagemaster.readerSettings.v1";
export const TYPE_SCALE_MIN = 0.9;
export const TYPE_SCALE_MAX = 1.4;
export const TYPE_SCALE_STEP = 0.1;
export const DEFAULT_SETTINGS: ReaderSettings = { typeScale: 1, deskTheme: "paper" };

export const DESK_THEMES: Array<{ id: DeskTheme; label: string }> = [
  { id: "paper", label: "Paper" },
  { id: "cream", label: "Cream" },
  { id: "dark", label: "Dark" },
];

export function isDeskTheme(value: unknown): value is DeskTheme {
  return value === "paper" || value === "cream" || value === "dark";
}

export function clampTypeScale(value: number): number {
  if (!Number.isFinite(value)) return DEFAULT_SETTINGS.typeScale;
  const rounded = Math.round(value * 10) / 10;
  return Math.min(TYPE_SCALE_MAX, Math.max(TYPE_SCALE_MIN, rounded));
}

export function parseSettings(raw: string | null | undefined): ReaderSettings {
  if (typeof raw !== "string" || raw.trim() === "") return { ...DEFAULT_SETTINGS };
  let data: unknown;
  try {
    data = JSON.parse(raw);
  } catch {
    return { ...DEFAULT_SETTINGS };
  }
  if (!data || typeof data !== "object") return { ...DEFAULT_SETTINGS };
  const { typeScale, deskTheme } = data as { typeScale?: unknown; deskTheme?: unknown };
  return {
    typeScale: typeof typeScale === "number" ? clampTypeScale(typeScale) : DEFAULT_SETTINGS.typeScale,
    deskTheme: isDeskTheme(deskTheme) ? deskTheme : DEFAULT_SETTINGS.deskTheme,
  };
}

function storage(): Storage | null {
  try {
    if (typeof localStorage === "undefined") return null;
    return localStorage;
  } catch {
    return null;
  }
}

export function loadSettings(): ReaderSettings {
  const store = storage();
  if (!store) return { ...DEFAULT_SETTINGS };
  try {
    return parseSettings(store.getItem(READER_SETTINGS_KEY));
  } catch {
    return { ...DEFAULT_SETTINGS };
  }
}

export function saveSettings(settings: ReaderSettings): void {
  const store = storage();
  if (!store) return;
  const clean: ReaderSettings = {
    typeScale: clampTypeScale(settings.typeScale),
    deskTheme: isDeskTheme(settings.deskTheme) ? settings.deskTheme : DEFAULT_SETTINGS.deskTheme,
  };
  try {
    store.setItem(READER_SETTINGS_KEY, JSON.stringify(clean));
  } catch {
    // Private mode: settings apply for this session only.
  }
}
