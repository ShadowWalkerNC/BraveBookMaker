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

function mountEditor(initialValue: string) {
  const host = document.createElement("div");
  document.body.appendChild(host);

  let currentValue = initialValue;
  let notifyValue: (() => void) | undefined;
  const subscribeValue = createSubscriber((update) => {
    notifyValue = update;
    return () => {};
  });

  const onChange = vi.fn((next: string) => {
    currentValue = next;
    notifyValue?.();
  });

  const app = mount(WysiwygEditor, {
    target: host,
    props: {
      id: "reg-editor",
      ariaLabel: "Regression story editor",
      get value() {
        subscribeValue();
        return currentValue;
      },
      onChange,
    },
  });
  flushSync();
  mounted.push({ app, host });

  const editor = host.querySelector('[role="textbox"]') as HTMLDivElement;
  return {
    editor,
    instance: app as unknown as {
      toggleBold: () => void;
      toggleItalic: () => void;
    },
    getValue: () => currentValue,
  };
}

afterEach(() => {
  while (mounted.length > 0) {
    const entry = mounted.pop()!;
    unmount(entry.app);
    entry.host.remove();
  }
  window.getSelection()?.removeAllRanges();
});

describe("WysiwygEditor Gate 2 regression probes", () => {
  it("toggles bold off on a multi-block selection", () => {
    const { editor, instance, getValue } = mountEditor("First\nSecond");
    const paras = editor.querySelectorAll("p");
    editor.focus();
    const range = document.createRange();
    range.setStart(paras[0].firstChild as Text, 2);
    range.setEnd(paras[1].firstChild as Text, 3);
    const sel = window.getSelection();
    sel?.removeAllRanges();
    sel?.addRange(range);

    instance.toggleBold();
    flushSync();
    expect(getValue()).toBe("Fi**rst**\n**Sec**ond");

    // Second toggle on the active multi-block selection must unwrap <strong>.
    instance.toggleBold();
    flushSync();
    expect(getValue()).toBe("First\nSecond");
  });

  it("toggles bold off when a paragraph containing only <strong> is selected at element level", () => {
    const { editor, instance, getValue } = mountEditor("**brave**");
    const p = editor.querySelector("p")!;
    editor.focus();
    const range = document.createRange();
    range.selectNodeContents(p);
    const sel = window.getSelection();
    sel?.removeAllRanges();
    sel?.addRange(range);

    instance.toggleBold();
    flushSync();
    expect(getValue()).toBe("brave");
    expect(editor.querySelector("strong")).toBeNull();
  });
});
