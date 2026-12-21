import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { createBook, deleteBook, getBook, listBooks, savePageText } from "./api";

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

  it("savePageText passes the book, page, original text, and draft", async () => {
    const result = { page_number: 2, text: "New text." };
    mockedInvoke.mockResolvedValue(result);
    await expect(savePageText("book-id", 2, "Old text.", "New text.")).resolves.toEqual(result);
    expect(mockedInvoke).toHaveBeenCalledWith("save_page_text", {
      id: "book-id",
      pageNumber: 2,
      originalText: "Old text.",
      text: "New text.",
    });
  });

  it("deleteBook passes the id through", async () => {
    mockedInvoke.mockResolvedValue(undefined);
    await deleteBook("abc");
    expect(mockedInvoke).toHaveBeenCalledWith("delete_book", { id: "abc" });
  });
});
