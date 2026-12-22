import { afterEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import { createSubscriber } from "svelte/reactivity";
import WysiwygEditor from "./WysiwygEditor.svelte";

vi.mock("svelte", () =>
  vi.importActual<typeof import("svelte")>("../../../node_modules/svelte/src/index-client.js"),
);
vi.mock("svelte/reactivity", () =>
  vi.importActual<typeof import("svelte/reactivity")>(
    "../../../node_modules/svelte/src/reactivity/index-client.js",
  ),
);
vi.mock("svelte/internal/init-operations", () =>
  vi.importActual("../../../node_modules/svelte/src/internal/init-operations.js"),
);

const mounted: Array<{ app: ReturnType<typeof mount>; host: HTMLElement }> = [];

function mountEditor(initialProps: {
  value: string;
  invalid?: boolean;
  onChange?: (next: string) => void;
}) {
  const host = document.createElement("div");
  document.body.appendChild(host);

  let currentValue = initialProps.value;
  let currentInvalid = initialProps.invalid ?? false;
  let notifyValue: (() => void) | undefined;
  let notifyInvalid: (() => void) | undefined;
  const subscribeValue = createSubscriber((update) => {
    notifyValue = update;
    return () => {};
  });
  const subscribeInvalid = createSubscriber((update) => {
    notifyInvalid = update;
    return () => {};
  });

  const userOnChange = initialProps.onChange;
  const onChange = vi.fn((next: string) => {
    currentValue = next;
    notifyValue?.();
    userOnChange?.(next);
  });
  const props = {
    id: "test-editor",
    ariaLabel: "Story text",
    get value() {
      subscribeValue();
      return currentValue;
    },
    get invalid() {
      subscribeInvalid();
      return currentInvalid;
    },
    onChange,
  };

  const app = mount(WysiwygEditor, { target: host, props });
  flushSync();
  mounted.push({ app, host });

  const editor = host.querySelector('[role="textbox"]') as HTMLDivElement;
  return {
    host,
    editor,
    instance: app as unknown as {
      focus: () => void;
      toggleBold: () => void;
      toggleItalic: () => void;
      toggleHeading: () => void;
    },
    onChange,
    setValue(next: string) {
      currentValue = next;
      notifyValue?.();
      flushSync();
    },
    setInvalid(next: boolean) {
      currentInvalid = next;
      notifyInvalid?.();
      flushSync();
    },
  };
}

function selectTextRange(node: Text, start: number, end: number) {
  const range = document.createRange();
  range.setStart(node, start);
  range.setEnd(node, end);
  const sel = window.getSelection();
  sel?.removeAllRanges();
  sel?.addRange(range);
}

afterEach(() => {
  while (mounted.length > 0) {
    const entry = mounted.pop()!;
    unmount(entry.app);
    entry.host.remove();
  }
  window.getSelection()?.removeAllRanges();
});

describe("WysiwygEditor", () => {
  it("renders safe DOM nodes with no raw markdown markers or HTML injection", () => {
    const { editor } = mountEditor({
      value: "# Morning Walk\nThe **fox** saw *two* <script>alert(1)</script> clouds.",
    });

    const heading = editor.querySelector("h3");
    const paragraph = editor.querySelector("p");
    const strong = editor.querySelector("strong");
    const em = editor.querySelector("em");

    expect(heading?.textContent).toBe("Morning Walk");
    expect(strong?.textContent).toBe("fox");
    expect(em?.textContent).toBe("two");
    expect(paragraph?.textContent).toContain("<script>alert(1)</script>");
    expect(editor.querySelector("script")).toBeNull();
    expect(editor.textContent).not.toContain("**");
  });

  it("applies toggleBold, toggleItalic, and toggleHeading live and emits canonical markdown", () => {
    const changes: string[] = [];
    const { editor, instance } = mountEditor({
      value: "Hello brave world",
      onChange: (next) => changes.push(next),
    });

    const p = editor.querySelector("p")!;
    const textNode = p.firstChild as Text;
    editor.focus();
    selectTextRange(textNode, 6, 11); // "brave"
    instance.toggleBold();
    flushSync();

    expect(editor.querySelector("strong")?.textContent).toBe("brave");
    expect(changes.at(-1)).toBe("Hello **brave** world");

    // Toggle bold off on the selected strong element
    const strongText = editor.querySelector("strong")!.firstChild as Text;
    selectTextRange(strongText, 0, 5);
    instance.toggleBold();
    flushSync();

    expect(editor.querySelector("strong")).toBeNull();
    expect(changes.at(-1)).toBe("Hello brave world");

    // Apply italic to "world"
    const updatedText = editor.querySelector("p")!.firstChild as Text;
    selectTextRange(updatedText, 12, 17);
    instance.toggleItalic();
    flushSync();

    expect(editor.querySelector("em")?.textContent).toBe("world");
    expect(changes.at(-1)).toBe("Hello brave *world*");

    // Toggle paragraph into heading and back
    instance.toggleHeading();
    flushSync();
    expect(editor.querySelector("h3")).not.toBeNull();
    expect(changes.at(-1)).toBe("# Hello brave *world*");

    instance.toggleHeading();
    flushSync();
    expect(editor.querySelector("h3")).toBeNull();
    expect(editor.querySelector("p")).not.toBeNull();
    expect(changes.at(-1)).toBe("Hello brave *world*");
  });

  it("pastes plain text only and strips pasted HTML markup", () => {
    const changes: string[] = [];
    const { editor } = mountEditor({
      value: "Start",
      onChange: (next) => changes.push(next),
    });

    const p = editor.querySelector("p")!;
    const textNode = p.firstChild as Text;
    editor.focus();
    selectTextRange(textNode, textNode.length, textNode.length);

    const pasteEvent = new Event("paste", { bubbles: true, cancelable: true }) as ClipboardEvent;
    Object.defineProperty(pasteEvent, "clipboardData", {
      value: {
        getData: (type: string) =>
          type === "text/plain"
            ? " line one\nline two"
            : '<img src=x onerror=alert(1)><b>Injected</b>',
      },
    });
    editor.dispatchEvent(pasteEvent);
    flushSync();

    expect(pasteEvent.defaultPrevented).toBe(true);
    expect(editor.querySelector("img")).toBeNull();
    expect(editor.querySelector("b")).toBeNull();
    expect(changes.at(-1)).toBe("Start line one\nline two");
  });

  it("supports focus() and exposes aria-invalid and .input-invalid when invalid", () => {
    const { editor, instance, setInvalid } = mountEditor({
      value: "",
      invalid: false,
    });

    expect(editor.getAttribute("aria-invalid")).toBeNull();
    expect(editor.classList.contains("input-invalid")).toBe(false);

    setInvalid(true);
    expect(editor.getAttribute("aria-invalid")).toBe("true");
    expect(editor.classList.contains("input-invalid")).toBe(true);

    instance.focus();
    expect(document.activeElement).toBe(editor);
  });

  it("preserves DOM nodes while typing internally, and re-renders when value changes externally", () => {
    let current = "Original sentence.";
    const { editor, setValue } = mountEditor({
      value: current,
      onChange: (next) => {
        current = next;
      },
    });

    const originalParagraph = editor.querySelector("p")!;
    originalParagraph.textContent = "Typed sentence.";
    editor.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();

    expect(current).toBe("Typed sentence.");
    // Internal typing must not replace the active DOM paragraph node.
    expect(editor.querySelector("p")).toBe(originalParagraph);

    // Simulating page switch / discard with a genuinely different external value.
    setValue("# New Page\n**Fresh** start.");
    expect(editor.querySelector("h3")?.textContent).toBe("New Page");
    expect(editor.querySelector("strong")?.textContent).toBe("Fresh");
  });
});
