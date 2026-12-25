import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import {
  addPage,
  applyManuscriptPages,
  clearArtTray,
  commitContentBundle,
  confirmClose,
  createBook,
  deleteBook,
  deletePage,
  discardContentBundle,
  exportBackup,
  exportEpub,
  exportPdf,
  preflightPdf,
  getStudioConfig,
  saveStudioConfig,
  listScenePrompts,
  saveScenePrompt,
  estimateIllustrationJob,
  listNarrationStatus,
  reviewSceneReferenceBoard,
  exportPublication,
  generatePageTts,
  getBook,
  getReaderState,
  importBackup,
  importPublication,
  listBooks,
  listOfflineVoices,
  pickArtBatch,
  pickAndInspectContentBundle,
  pickCoverImage,
  pickPageAudio,
  pickPageImage,
  readCoverImage,
  readPageAudio,
  readPageImage,
  removeCoverImage,
  removePageAudio,
  removePageImage,
  reorderPage,
  savePage,
  savePageAudioBytes,
  saveReaderState,
  setDirtyState,
  updateBook,
} from "./api";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const mockedInvoke = vi.mocked(invoke);

beforeEach(() => {
  mockedInvoke.mockReset();
});

describe("api commands", () => {
  it("listBooks calls list_books with no args", async () => {
    mockedInvoke.mockResolvedValue([]);
    await listNarrationStatus("b1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("list_narration_status", { id: "b1" });

    mockedInvoke.mockResolvedValue({ enabled: false, provider: "disabled" });
    await getStudioConfig("b1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("get_studio_config", { id: "b1" });

    await saveStudioConfig({
      id: "b1",
      enabled: true,
      provider: "local-deterministic-preview",
      model: "deterministic-preview-v1",
      character_sheet: "Red scarf",
      default_rights: "synthetic-preview-not-for-publication",
      content_notice: "Private QA",
    });
    expect(mockedInvoke).toHaveBeenLastCalledWith("save_studio_config", {
      input: {
        id: "b1",
        enabled: true,
        provider: "local-deterministic-preview",
        model: "deterministic-preview-v1",
        character_sheet: "Red scarf",
        default_rights: "synthetic-preview-not-for-publication",
        content_notice: "Private QA",
      },
    });

    await saveScenePrompt("b1", "p1", "Warm dusk light");
    expect(mockedInvoke).toHaveBeenLastCalledWith("save_scene_prompt", {
      id: "b1",
      pageId: "p1",
      promptText: "Warm dusk light",
    });

    await listScenePrompts("b1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("list_scene_prompts", { id: "b1" });

    await estimateIllustrationJob("b1", 2);
    expect(mockedInvoke).toHaveBeenLastCalledWith("estimate_illustration_job", {
      id: "b1",
      targetCount: 2,
    });

    await reviewSceneReferenceBoard("b1", "p1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("review_scene_reference_board", {
      bookId: "b1",
      pageId: "p1",
    });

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
    const input = { title: "T", author: "A", age_band: "0-3", page_count: 8, trim: "square-8x8" };
    mockedInvoke.mockResolvedValue({ book: {}, pages: [] });
    await createBook(input);
    expect(mockedInvoke).toHaveBeenCalledWith("create_book", { input });
  });

  it("savePage passes full formatted page input", async () => {
    const input = {
      id: "book-id",
      page_id: "page-uuid-2",
      original_text: "Old text.",
      text: "New **text**.",
      text_align: "center" as const,
      font_size: "lg" as const,
      layout: "art-top" as const,
      image_alt: "A sunny hill",
      image_fit: "cover" as const,
    };
    const result = {
      id: "page-uuid-2",
      position: 2,
      text: "New **text**.",
      text_align: "center",
      font_size: "lg",
      layout: "art-top",
      image_file: null,
      image_alt: "A sunny hill",
      image_fit: "cover",
      audio_file: null,
    };
    mockedInvoke.mockResolvedValue(result);
    await expect(savePage(input)).resolves.toEqual(result);
    expect(mockedInvoke).toHaveBeenCalledWith("save_page", { input });
  });

  it("updateBook and cover image commands pass expected args", async () => {
    const input = {
      id: "b1",
      title: "Updated Title",
      author: "Updated Author",
      age_band: "4-7",
      trim: "portrait-8.5x11",
      cover_color: "#2a5c4f",
      cover_alt: "Green forest cover",
    };
    mockedInvoke.mockResolvedValue({ id: "b1" });
    await updateBook(input);
    expect(mockedInvoke).toHaveBeenLastCalledWith("update_book", { input });

    mockedInvoke.mockResolvedValue(null);
    await pickCoverImage("b1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("pick_cover_image", { id: "b1" });

    await removeCoverImage("b1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("remove_cover_image", { id: "b1" });

    await readCoverImage("b1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("read_cover_image", { id: "b1" });
  });

  it("image commands pass expected args", async () => {
    mockedInvoke.mockResolvedValue(null);
    await pickPageImage("b1", "p1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("pick_page_image", { id: "b1", pageId: "p1" });

    await removePageImage("b1", "p1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("remove_page_image", { id: "b1", pageId: "p1" });

    await readPageImage("b1", "p1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("read_page_image", { id: "b1", pageId: "p1" });
  });

  it("audio commands pass expected args", async () => {
    mockedInvoke.mockResolvedValue(null);
    await pickPageAudio("b1", "p1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("pick_page_audio", { id: "b1", pageId: "p1" });

    await savePageAudioBytes("b1", "p1", "UklGRg==");
    expect(mockedInvoke).toHaveBeenLastCalledWith("save_page_audio_bytes", {
      id: "b1",
      pageId: "p1",
      audioBase64: "UklGRg==",
    });

    await removePageAudio("b1", "p1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("remove_page_audio", { id: "b1", pageId: "p1" });

    await readPageAudio("b1", "p1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("read_page_audio", { id: "b1", pageId: "p1" });

    await listOfflineVoices();
    expect(mockedInvoke).toHaveBeenLastCalledWith("list_offline_voices");

    await generatePageTts("b1", "p1", "Microsoft Zira Desktop", 0);
    expect(mockedInvoke).toHaveBeenLastCalledWith("generate_page_tts", {
      id: "b1",
      pageId: "p1",
      voice: "Microsoft Zira Desktop",
      rate: 0,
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

  it("export and import commands call native dialog handlers", async () => {
    mockedInvoke.mockResolvedValue("book.json");
    await expect(exportPublication("abc")).resolves.toBe("book.json");
    expect(mockedInvoke).toHaveBeenLastCalledWith("export_publication", { id: "abc" });

    mockedInvoke.mockResolvedValue("book.epub");
    await expect(exportEpub("abc")).resolves.toBe("book.epub");
    expect(mockedInvoke).toHaveBeenLastCalledWith("export_epub", { id: "abc" });

    mockedInvoke.mockResolvedValue({ ok_to_export: true, overflow_errors: [], warnings: [], images: [] });
    await preflightPdf("abc", true);
    expect(mockedInvoke).toHaveBeenLastCalledWith("preflight_pdf", {
      id: "abc",
      includeBleed: true,
    });

    mockedInvoke.mockResolvedValue("book.pdf");
    await expect(exportPdf("abc")).resolves.toBe("book.pdf");
    expect(mockedInvoke).toHaveBeenLastCalledWith("export_pdf", { id: "abc" });

    mockedInvoke.mockResolvedValue("book-bleed.pdf");
    await expect(exportPdf("abc", true)).resolves.toBe("book-bleed.pdf");
    expect(mockedInvoke).toHaveBeenLastCalledWith("export_pdf", {
      id: "abc",
      includeBleed: true,
    });

    mockedInvoke.mockResolvedValue("book.pagemaster");
    await expect(exportBackup("abc")).resolves.toBe("book.pagemaster");
    expect(mockedInvoke).toHaveBeenLastCalledWith("export_backup", { id: "abc" });

    mockedInvoke.mockResolvedValue(null);
    await expect(importPublication()).resolves.toBeNull();
    expect(mockedInvoke).toHaveBeenLastCalledWith("import_publication");

    mockedInvoke.mockResolvedValue(null);
    await expect(importBackup()).resolves.toBeNull();
    expect(mockedInvoke).toHaveBeenLastCalledWith("import_backup");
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

  it("manuscript, book-scoped art tray, and reader state commands pass expected args", async () => {
    mockedInvoke.mockResolvedValue({ book: {}, pages: [] });
    await applyManuscriptPages("b1", ["One", "Two"]);
    expect(mockedInvoke).toHaveBeenLastCalledWith("apply_manuscript_pages", {
      id: "b1",
      pages: ["One", "Two"],
    });

    mockedInvoke.mockResolvedValue([]);
    await listNarrationStatus("b1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("list_narration_status", { id: "b1" });

    mockedInvoke.mockResolvedValue({ enabled: false, provider: "disabled" });
    await getStudioConfig("b1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("get_studio_config", { id: "b1" });

    await saveStudioConfig({
      id: "b1",
      enabled: true,
      provider: "local-deterministic-preview",
      model: "deterministic-preview-v1",
      character_sheet: "Red scarf",
      default_rights: "synthetic-preview-not-for-publication",
      content_notice: "Private QA",
    });
    expect(mockedInvoke).toHaveBeenLastCalledWith("save_studio_config", {
      input: {
        id: "b1",
        enabled: true,
        provider: "local-deterministic-preview",
        model: "deterministic-preview-v1",
        character_sheet: "Red scarf",
        default_rights: "synthetic-preview-not-for-publication",
        content_notice: "Private QA",
      },
    });

    await saveScenePrompt("b1", "p1", "Warm dusk light");
    expect(mockedInvoke).toHaveBeenLastCalledWith("save_scene_prompt", {
      id: "b1",
      pageId: "p1",
      promptText: "Warm dusk light",
    });

    await listScenePrompts("b1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("list_scene_prompts", { id: "b1" });

    await estimateIllustrationJob("b1", 2);
    expect(mockedInvoke).toHaveBeenLastCalledWith("estimate_illustration_job", {
      id: "b1",
      targetCount: 2,
    });

    await reviewSceneReferenceBoard("b1", "p1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("review_scene_reference_board", {
      bookId: "b1",
      pageId: "p1",
    });

    mockedInvoke.mockResolvedValue([]);
    await pickArtBatch("b1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("pick_art_batch", { id: "b1" });

    mockedInvoke.mockResolvedValue(undefined);
    await clearArtTray("b1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("clear_art_tray", { id: "b1" });

    mockedInvoke.mockResolvedValue([]);
    await getReaderState("b1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("get_reader_state", { id: "b1" });

    mockedInvoke.mockResolvedValue({ page_key: "cover", note_text: "hi", ink_json: "[]", updated_at: "1" });
    await saveReaderState("b1", "cover", "hi", "[]");
    expect(mockedInvoke).toHaveBeenLastCalledWith("save_reader_state", {
      id: "b1",
      pageKey: "cover",
      noteText: "hi",
      inkJson: "[]",
    });

    mockedInvoke.mockResolvedValue(null);
    await pickAndInspectContentBundle("folder", "blank-lines", true);
    expect(mockedInvoke).toHaveBeenLastCalledWith("pick_and_inspect_content_bundle", {
      pickMode: "folder",
      plainSplitMode: "blank-lines",
      pickSeparateMedia: true,
    });

    mockedInvoke.mockResolvedValue({ book: { id: "b-new" }, pages: [] });
    await commitContentBundle("tok-1", "sha-1", true, true, false);
    expect(mockedInvoke).toHaveBeenLastCalledWith("commit_content_bundle", {
      bundleToken: "tok-1",
      expectedBundleSha256: "sha-1",
      confirmed: true,
      allowDuplicate: true,
      retryCommitted: false,
    });

    mockedInvoke.mockResolvedValue(undefined);
    await discardContentBundle("tok-1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("discard_content_bundle", {
      bundleToken: "tok-1",
    });
  });
});
