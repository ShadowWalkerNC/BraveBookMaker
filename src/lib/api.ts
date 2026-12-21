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

export async function exportPublication(id: string): Promise<string> {
  return invoke<string>("export_publication", { id });
}

export async function savePageText(
  id: string,
  pageNumber: number,
  originalText: string,
  text: string,
): Promise<Page> {
  return invoke<Page>("save_page_text", { id, pageNumber, originalText, text });
}
