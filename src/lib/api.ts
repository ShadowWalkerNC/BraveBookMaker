import { invoke } from "@tauri-apps/api/core";
import type { Book, BookWithPages, NewBookInput, Page } from "./types";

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

export async function deleteBook(id: string): Promise<void> {
  return invoke<void>("delete_book", { id });
}

export async function savePageText(
  id: string,
  pageId: string,
  originalText: string,
  text: string,
): Promise<Page> {
  return invoke<Page>("save_page_text", { id, pageId, originalText, text });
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

/** Opens a native Open dialog in Rust; returns the imported book or null if cancelled. */
export async function importPublication(): Promise<BookWithPages | null> {
  return invoke<BookWithPages | null>("import_publication");
}

/** Notify Rust whether unsaved Storyboard edits exist so OS window close can confirm. */
export async function setDirtyState(isDirty: boolean): Promise<void> {
  return invoke<void>("set_dirty_state", { isDirty });
}

/** Clear dirty flag and destroy the window after user confirms discarding changes. */
export async function confirmClose(): Promise<void> {
  return invoke<void>("confirm_close");
}
