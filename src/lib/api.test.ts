import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import {
  addPage,
  confirmClose,
  createBook,
  deleteBook,
  deletePage,
  exportPublication,
  getBook,
  importPublication,
  listBooks,
  reorderPage,
  savePageText,
  setDirtyState,
} from "./api";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const mockedInvoke = vi.mocked(invoke);

beforeEach(() => {
  mockedInvoke.mockReset();
});

describe("api commands", () => {
  it("listBooks calls list_books with no args", async () => {
    mockedInvoke.mockResolvedValue([]);
    await listBooks();
    expect(mockedInvoke).toHaveBeenCalledWith("list_books");
  });

  it("getBook passes the id through", async () => {
    mockedInvoke.mockResolvedValue({ book: {}, pages: [] });
    await getBook("abc");
    expect(mockedInvoke).toHaveBeenCalledWith("get_book", { id: "abc" });
  });

  it("createBook passes the whole input object", async () => {
    const input = { title: "T", author: "A", age_band: "0-3", page_count: 8 };
    mockedInvoke.mockResolvedValue({ book: {}, pages: [] });
    await createBook(input);
    expect(mockedInvoke).toHaveBeenCalledWith("create_book", { input });
  });

  it("savePageText passes the book, page ID, original text, and draft", async () => {
    const result = { id: "page-uuid-2", position: 2, text: "New text." };
    mockedInvoke.mockResolvedValue(result);
    await expect(
      savePageText("book-id", "page-uuid-2", "Old text.", "New text."),
    ).resolves.toEqual(result);
    expect(mockedInvoke).toHaveBeenCalledWith("save_page_text", {
      id: "book-id",
      pageId: "page-uuid-2",
      originalText: "Old text.",
      text: "New text.",
    });
  });

  it("storyboard page commands pass expected args", async () => {
    mockedInvoke.mockResolvedValue({ book: {}, pages: [] });
    await addPage("book-id");
    expect(mockedInvoke).toHaveBeenLastCalledWith("add_page", { id: "book-id" });

    await deletePage("book-id", "page-1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("delete_page", {
      id: "book-id",
      pageId: "page-1",
    });

    await reorderPage("book-id", "page-1", "down");
    expect(mockedInvoke).toHaveBeenLastCalledWith("reorder_page", {
      id: "book-id",
      pageId: "page-1",
      direction: "down",
    });
  });

  it("exportPublication and importPublication call native dialog commands", async () => {
    mockedInvoke.mockResolvedValue("book.json");
    await expect(exportPublication("abc")).resolves.toBe("book.json");
    expect(mockedInvoke).toHaveBeenLastCalledWith("export_publication", { id: "abc" });

    mockedInvoke.mockResolvedValue(null);
    await expect(importPublication()).resolves.toBeNull();
    expect(mockedInvoke).toHaveBeenLastCalledWith("import_publication");
  });

  it("setDirtyState and confirmClose call window close guard commands", async () => {
    mockedInvoke.mockResolvedValue(undefined);
    await setDirtyState(true);
    expect(mockedInvoke).toHaveBeenLastCalledWith("set_dirty_state", { isDirty: true });

    await confirmClose();
    expect(mockedInvoke).toHaveBeenLastCalledWith("confirm_close");
  });

  it("deleteBook passes the id through", async () => {
    mockedInvoke.mockResolvedValue(undefined);
    await deleteBook("abc");
    expect(mockedInvoke).toHaveBeenCalledWith("delete_book", { id: "abc" });
  });
});
