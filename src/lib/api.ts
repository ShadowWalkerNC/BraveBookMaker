import { invoke } from "@tauri-apps/api/core";
import type {
  Book,
  BookWithPages,
  NewBookInput,
  OfflineVoice,
  Page,
  SavePageInput,
  UpdateBookInput,
} from "./types";

/** All persistence is local: these commands hit the bundled SQLite database. */
export async function listBooks(): Promise<Book[]> {
  return invoke<Book[]>("list_books");
}

export async function getBook(id: string): Promise<BookWithPages> {
  return invoke<BookWithPages>("get_book", { id });
}

export async function createBook(input: NewBookInput): Promise<BookWithPages> {
  return invoke<BookWithPages>("create_book", { input });
}

export async function updateBook(input: UpdateBookInput): Promise<Book> {
  return invoke<Book>("update_book", { input });
}

export async function deleteBook(id: string): Promise<void> {
  return invoke<void>("delete_book", { id });
}

export async function pickCoverImage(id: string): Promise<Book | null> {
  return invoke<Book | null>("pick_cover_image", { id });
}

export async function removeCoverImage(id: string): Promise<Book> {
  return invoke<Book>("remove_cover_image", { id });
}

export async function readCoverImage(id: string): Promise<string | null> {
  return invoke<string | null>("read_cover_image", { id });
}

export async function savePage(input: SavePageInput): Promise<Page> {
  return invoke<Page>("save_page", { input });
}

export async function pickPageImage(id: string, pageId: string): Promise<Page | null> {
  return invoke<Page | null>("pick_page_image", { id, pageId });
}

export async function removePageImage(id: string, pageId: string): Promise<Page> {
  return invoke<Page>("remove_page_image", { id, pageId });
}

export async function readPageImage(id: string, pageId: string): Promise<string | null> {
  return invoke<string | null>("read_page_image", { id, pageId });
}

export async function pickPageAudio(id: string, pageId: string): Promise<Page | null> {
  return invoke<Page | null>("pick_page_audio", { id, pageId });
}

export async function savePageAudioBytes(
  id: string,
  pageId: string,
  audioBase64: string,
): Promise<Page> {
  return invoke<Page>("save_page_audio_bytes", { id, pageId, audioBase64 });
}

export async function removePageAudio(id: string, pageId: string): Promise<Page> {
  return invoke<Page>("remove_page_audio", { id, pageId });
}

export async function readPageAudio(id: string, pageId: string): Promise<string | null> {
  return invoke<string | null>("read_page_audio", { id, pageId });
}

export async function listOfflineVoices(): Promise<OfflineVoice[]> {
  return invoke<OfflineVoice[]>("list_offline_voices");
}

export async function generatePageTts(
  id: string,
  pageId: string,
  voice: string | null = null,
  rate = 0,
): Promise<Page> {
  return invoke<Page>("generate_page_tts", { id, pageId, voice, rate });
}

export async function addPage(id: string): Promise<BookWithPages> {
  return invoke<BookWithPages>("add_page", { id });
}

export async function deletePage(id: string, pageId: string): Promise<BookWithPages> {
  return invoke<BookWithPages>("delete_page", { id, pageId });
}

export async function reorderPage(
  id: string,
  pageId: string,
  direction: "up" | "down",
): Promise<BookWithPages> {
  return invoke<BookWithPages>("reorder_page", { id, pageId, direction });
}

/** Opens a native Save dialog in Rust; returns the saved filename or null if cancelled. */
export async function exportPublication(id: string): Promise<string | null> {
  return invoke<string | null>("export_publication", { id });
}

/** Export a lossless .pagemaster ZIP archive via native Save dialog. */
export async function exportBackup(id: string): Promise<string | null> {
  return invoke<string | null>("export_backup", { id });
}

/** Export a real EPUB 3 eBook via native Save dialog. */
export async function exportEpub(id: string): Promise<string | null> {
  return invoke<string | null>("export_epub", { id });
}

/** Export a real 8x8 in PDF book via native Save dialog. */
export async function exportPdf(id: string): Promise<string | null> {
  return invoke<string | null>("export_pdf", { id });
}

/** Opens a native Open dialog in Rust; returns the imported book or null if cancelled. */
export async function importPublication(): Promise<BookWithPages | null> {
  return invoke<BookWithPages | null>("import_publication");
}

/** Opens a native Open dialog for .pagemaster ZIP or legacy .json backups. */
export async function importBackup(): Promise<BookWithPages | null> {
  return invoke<BookWithPages | null>("import_backup");
}

/** Notify Rust whether unsaved Storyboard edits exist so OS window close can confirm. */
export async function setDirtyState(isDirty: boolean): Promise<void> {
  return invoke<void>("set_dirty_state", { isDirty });
}

/** Clear dirty flag and destroy the window after user confirms discarding changes. */
export async function confirmClose(): Promise<void> {
  return invoke<void>("confirm_close");
}
