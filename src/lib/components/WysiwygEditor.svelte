<script lang="ts">
  import { parseStoryBlocks, serializeStoryDom } from "../richtext";

  export interface FormatState {
    bold: boolean;
    italic: boolean;
    heading: boolean;
  }

  export interface HistoryState {
    canUndo: boolean;
    canRedo: boolean;
  }

  interface Props {
    id?: string;
    pageId?: string;
    value: string;
    className?: string;
    invalid?: boolean;
    disabled?: boolean;
    placeholder?: string;
    ariaLabel: string;
    ariaDescribedby?: string;
    onChange: (nextValue: string) => void;
    onFormatState?: (state: FormatState) => void;
    onHistoryState?: (state: HistoryState) => void;
  }

  let {
    id = "storyboard-draft",
    pageId = "",
    value,
    className = "",
    invalid = false,
    disabled = false,
    placeholder = "",
    ariaLabel,
    ariaDescribedby,
    onChange,
    onFormatState,
    onHistoryState,
  }: Props = $props();

  let editorEl = $state<HTMLDivElement | null>(null);
  // Plain (non-reactive) tracker of the last serialized string rendered/emitted
  // so internal typing does not trigger a DOM re-render that resets the caret.
  let lastSyncedValue: string | null = null;
  let lastPageId: string | null = null;
  const MAX_HISTORY = 50;
  let history: string[] = [];
  let historyIndex = -1;

  function emitHistoryState() {
    onHistoryState?.({
      canUndo: historyIndex > 0,
      canRedo: historyIndex >= 0 && historyIndex < history.length - 1,
    });
  }

  function resetHistory(initial: string) {
    history = [initial];
    historyIndex = 0;
    emitHistoryState();
  }

  function pushHistory(next: string) {
    if (historyIndex >= 0 && history[historyIndex] === next) return;
    history = history.slice(0, historyIndex + 1);
    history.push(next);
    if (history.length > MAX_HISTORY) {
      history.shift();
    }
    historyIndex = history.length - 1;
    emitHistoryState();
  }

  let isEmpty = $derived(!value.trim());

  const BLOCK_TAGS = new Set(["P", "DIV", "H1", "H2", "H3", "H4", "H5", "H6", "LI", "BLOCKQUOTE"]);
  const HEADING_TAGS = new Set(["H1", "H2", "H3", "H4", "H5", "H6"]);

  function renderDomFromValue(root: HTMLElement, text: string) {
    const blocks = parseStoryBlocks(text);
    const fragment = document.createDocumentFragment();
    for (const block of blocks) {
      const el = document.createElement(block.type === "heading" ? "h3" : "p");
      for (const run of block.runs) {
        if (run.kind === "plain") {
          el.appendChild(document.createTextNode(run.text));
        } else {
          const mark = document.createElement(run.kind === "bold" ? "strong" : "em");
          mark.textContent = run.text;
          el.appendChild(mark);
        }
      }
      fragment.appendChild(el);
    }
    root.replaceChildren(fragment);
  }

  $effect(() => {
    if (!editorEl) return;
    if (pageId !== lastPageId) {
      lastPageId = pageId;
      renderDomFromValue(editorEl, value);
      lastSyncedValue = value;
      resetHistory(value);
      return;
    }
    if (value === lastSyncedValue) return;
    renderDomFromValue(editorEl, value);
    lastSyncedValue = value;
    resetHistory(value);
  });

  function emitFromDom() {
    if (!editorEl) return;
    const next = serializeStoryDom(editorEl);
    lastSyncedValue = next;
    if (next !== value) {
      pushHistory(next);
      onChange(next);
    }
    updateFormatState();
  }

  function findAncestorTag(node: Node | null, tags: string[]): HTMLElement | null {
    let cur: Node | null = node;
    while (cur && cur !== editorEl) {
      if (cur.nodeType === 1) {
        const el = cur as HTMLElement;
        if (tags.includes(el.tagName.toUpperCase())) {
          return el;
        }
      }
      cur = cur.parentNode;
    }
    return null;
  }

  function findDirectBlock(node: Node | null): HTMLElement | null {
    if (!editorEl || !node) return null;
    let cur: Node | null = node;
    while (cur && cur.parentNode !== editorEl) {
      cur = cur.parentNode;
    }
    if (cur && cur.nodeType === 1 && BLOCK_TAGS.has((cur as HTMLElement).tagName.toUpperCase())) {
      return cur as HTMLElement;
    }
    return null;
  }

  function placeCaretAtEnd(container: Node) {
    const sel = window.getSelection();
    if (!sel) return;
    const range = document.createRange();
    range.selectNodeContents(container);
    range.collapse(false);
    sel.removeAllRanges();
    sel.addRange(range);
  }

  function getEditorRange(): Range | null {
    if (!editorEl) return null;
    const sel = window.getSelection();
    if (sel && sel.rangeCount > 0) {
      const range = sel.getRangeAt(0);
      if (editorEl.contains(range.commonAncestorContainer)) {
        return range;
      }
    }
    return null;
  }

  function ensureEditorRange(): Range | null {
    if (!editorEl) return null;
    const existing = getEditorRange();
    if (existing) return existing;
    const target = editorEl.lastElementChild ?? editorEl;
    const range = document.createRange();
    range.selectNodeContents(target);
    range.collapse(false);
    const sel = window.getSelection();
    sel?.removeAllRanges();
    sel?.addRange(range);
    return range;
  }

  function updateFormatState() {
    if (!onFormatState || !editorEl) return;
    const range = getEditorRange();
    if (!range) {
      onFormatState({ bold: false, italic: false, heading: false });
      return;
    }
    const anchor = range.startContainer;
    const bold = range.collapsed
      ? findAncestorTag(anchor, ["STRONG", "B"]) !== null
      : isRangeFullyWrappedIn(range, ["STRONG", "B"]);
    const italic = range.collapsed
      ? findAncestorTag(anchor, ["EM", "I"]) !== null
      : isRangeFullyWrappedIn(range, ["EM", "I"]);
    const block = findDirectBlock(anchor);
    const heading = block !== null && HEADING_TAGS.has(block.tagName.toUpperCase());
    onFormatState({ bold, italic, heading });
  }

  function rangeIntersectsNode(range: Range, node: Node): boolean {
    if (!editorEl) return false;
    const rangeStart = range.cloneRange();
    rangeStart.collapse(true);
    const rangeEnd = range.cloneRange();
    rangeEnd.collapse(false);

    const nodeStart = document.createRange();
    nodeStart.selectNodeContents(node);
    nodeStart.collapse(true);

    const nodeEnd = document.createRange();
    nodeEnd.selectNodeContents(node);
    nodeEnd.collapse(false);

    // Using collapsed ranges with START_TO_START avoids END_TO_START/START_TO_END ambiguity.
    if (rangeEnd.compareBoundaryPoints(Range.START_TO_START, nodeStart) <= 0) return false;
    if (rangeStart.compareBoundaryPoints(Range.START_TO_START, nodeEnd) >= 0) return false;
    return true;
  }

  function isRangeFullyWrappedIn(range: Range, matchTags: string[]): boolean {
    if (!editorEl || range.collapsed) return false;
    const walker = document.createTreeWalker(editorEl, NodeFilter.SHOW_TEXT);
    let foundText = false;
    let cur = walker.nextNode();
    while (cur) {
      const text = (cur.textContent ?? "").replace(/\u200B/g, "");
      if (text.length > 0 && rangeIntersectsNode(range, cur)) {
        foundText = true;
        if (!findAncestorTag(cur, matchTags)) {
          return false;
        }
      }
      cur = walker.nextNode();
    }
    return foundText;
  }

  function unwrapElement(el: HTMLElement): Node[] {
    const parent = el.parentNode;
    if (!parent) return [];
    const moved: Node[] = [];
    while (el.firstChild) {
      const child = el.firstChild;
      parent.insertBefore(child, el);
      moved.push(child);
    }
    parent.removeChild(el);
    return moved;
  }

  function unwrapNestedTags(root: Node, tags: string[]) {
    if (root.nodeType === 1) {
      const el = root as HTMLElement;
      const children = Array.from(el.childNodes);
      for (const child of children) {
        unwrapNestedTags(child, tags);
      }
      if (tags.includes(el.tagName.toUpperCase())) {
        unwrapElement(el);
      }
      return;
    }
    const children = Array.from(root.childNodes);
    for (const child of children) {
      unwrapNestedTags(child, tags);
    }
  }

  function rangeCoversElement(range: Range, el: HTMLElement): boolean {
    const elRange = document.createRange();
    elRange.selectNodeContents(el);
    const before = range.compareBoundaryPoints(Range.START_TO_START, elRange) <= 0;
    const after = range.compareBoundaryPoints(Range.END_TO_END, elRange) >= 0;
    if (before && after) return true;
    // Also check if selected text matches trimmed/full text when offsets sit inside text nodes
    const fullText = el.textContent ?? "";
    const selectedText = range.toString();
    return fullText.length > 0 && selectedText === fullText;
  }

  interface RangeEndpoints {
    startNode: Node;
    startOffset: number;
    endNode: Node;
    endOffset: number;
  }

  function endpointsFromNodes(nodes: Node[]): RangeEndpoints | null {
    if (nodes.length === 0) return null;
    const first = nodes[0];
    const last = nodes[nodes.length - 1];
    const startNode = first;
    const startOffset = 0;
    const endNode = last;
    const endOffset =
      last.nodeType === 3 ? (last.textContent ?? "").length : last.childNodes.length;
    return { startNode, startOffset, endNode, endOffset };
  }

  function splitAndUnwrapTag(
    range: Range,
    ancestor: HTMLElement,
    tagName: "strong" | "em",
  ): RangeEndpoints | null {
    const parent = ancestor.parentNode;
    if (!parent) return null;

    if (rangeCoversElement(range, ancestor)) {
      const moved = unwrapElement(ancestor);
      return endpointsFromNodes(moved);
    }

    // Extract the tail after the selection first so start offsets stay valid.
    const afterRange = document.createRange();
    afterRange.setStart(range.endContainer, range.endOffset);
    afterRange.setEnd(ancestor, ancestor.childNodes.length);
    const afterFrag = afterRange.extractContents();

    const midRange = document.createRange();
    midRange.setStart(range.startContainer, range.startOffset);
    midRange.setEnd(ancestor, ancestor.childNodes.length);
    const midFrag = midRange.extractContents();

    const midNodes = Array.from(midFrag.childNodes);
    const afterHasContent = (afterFrag.textContent ?? "").length > 0;
    const insertPoint = ancestor.nextSibling;

    if (afterHasContent) {
      const afterEl = document.createElement(tagName);
      afterEl.appendChild(afterFrag);
      parent.insertBefore(afterEl, insertPoint);
    }

    parent.insertBefore(midFrag, ancestor.nextSibling);

    if ((ancestor.textContent ?? "").length === 0) {
      parent.removeChild(ancestor);
    }

    return endpointsFromNodes(midNodes);
  }

  function removeEmptyMatchingTags(container: Node, matchTags: string[]) {
    if (container.nodeType !== 1) return;
    const el = container as HTMLElement;
    const descendants = Array.from(el.querySelectorAll(matchTags.join(",")));
    for (const d of descendants) {
      const text = (d.textContent ?? "").replace(/\u200B/g, "");
      if (text.length === 0) {
        d.parentNode?.removeChild(d);
      }
    }
  }

  function getBlockSlices(range: Range): Range[] {
    if (!editorEl) return [range.cloneRange()];
    const blockChildren = Array.from(editorEl.children).filter((child) =>
      BLOCK_TAGS.has(child.tagName.toUpperCase()),
    );
    if (blockChildren.length === 0) {
      return [range.cloneRange()];
    }

    const intersecting = blockChildren.filter((block) => rangeIntersectsNode(range, block));
    if (intersecting.length === 0) {
      return [range.cloneRange()];
    }

    return intersecting.map((block, idx) => {
      const sub = document.createRange();
      if (idx === 0 && block.contains(range.startContainer)) {
        sub.setStart(range.startContainer, range.startOffset);
      } else {
        sub.setStart(block, 0);
      }
      if (idx === intersecting.length - 1 && block.contains(range.endContainer)) {
        sub.setEnd(range.endContainer, range.endOffset);
      } else {
        sub.setEnd(block, block.childNodes.length);
      }
      return sub;
    });
  }

  function unwrapSubRange(
    subRange: Range,
    tagName: "strong" | "em",
    matchTags: string[],
  ): RangeEndpoints | null {
    const ancestor = findAncestorTag(subRange.commonAncestorContainer, matchTags);
    if (ancestor) {
      return splitAndUnwrapTag(subRange, ancestor, tagName);
    }

    const container = subRange.commonAncestorContainer;
    const block = findDirectBlock(container) ?? editorEl;
    const frag = subRange.extractContents();
    unwrapNestedTags(frag, matchTags);
    frag.normalize();
    const nodes = Array.from(frag.childNodes).filter(
      (n) => n.nodeType !== 3 || (n.textContent ?? "").length > 0,
    );
    subRange.insertNode(frag);
    if (block) {
      removeEmptyMatchingTags(block, matchTags);
    }
    return endpointsFromNodes(nodes);
  }

  function applyInlineToSubRange(
    subRange: Range,
    tagName: "strong" | "em",
    matchTags: string[],
  ): RangeEndpoints {
    const frag = subRange.extractContents();
    unwrapNestedTags(frag, matchTags);
    const wrapper = document.createElement(tagName);
    wrapper.appendChild(frag);
    subRange.insertNode(wrapper);
    return {
      startNode: wrapper,
      startOffset: 0,
      endNode: wrapper,
      endOffset: wrapper.childNodes.length,
    };
  }

  function mergeAdjacentTextForEndpoints(ep: RangeEndpoints): RangeEndpoints {
    let { startNode, startOffset, endNode, endOffset } = ep;
    if (startNode.nodeType === 3 && startNode.previousSibling?.nodeType === 3) {
      const prev = startNode.previousSibling as Text;
      const prevLen = prev.data.length;
      const sameNode = endNode === startNode;
      prev.appendData((startNode as Text).data);
      startNode.parentNode?.removeChild(startNode);
      startNode = prev;
      startOffset = prevLen + startOffset;
      if (sameNode) {
        endNode = prev;
        endOffset = prevLen + endOffset;
      }
    }
    if (endNode.nodeType === 3 && endNode.nextSibling?.nodeType === 3) {
      const next = endNode.nextSibling as Text;
      (endNode as Text).appendData(next.data);
      next.parentNode?.removeChild(next);
    }
    return { startNode, startOffset, endNode, endOffset };
  }

  function toggleInlineTag(tagName: "strong" | "em") {
    if (!editorEl || disabled) return;
    editorEl.focus();
    const range = ensureEditorRange();
    if (!range) return;

    const matchTags = tagName === "strong" ? ["STRONG", "B"] : ["EM", "I"];
    const sel = window.getSelection();

    if (range.collapsed) {
      const ancestor = findAncestorTag(range.startContainer, matchTags);
      if (ancestor) {
        const text = (ancestor.textContent ?? "").replace(/\u200B/g, "");
        if (!text) {
          const caret = document.createTextNode("");
          ancestor.parentNode?.insertBefore(caret, ancestor);
          ancestor.parentNode?.removeChild(ancestor);
          const next = document.createRange();
          next.setStart(caret, 0);
          next.collapse(true);
          sel?.removeAllRanges();
          sel?.addRange(next);
        } else {
          // Move caret out after the formatting tag using a zero-width anchor
          const exitNode = document.createTextNode("\u200B");
          ancestor.parentNode?.insertBefore(exitNode, ancestor.nextSibling);
          const next = document.createRange();
          next.setStart(exitNode, 1);
          next.collapse(true);
          sel?.removeAllRanges();
          sel?.addRange(next);
        }
      } else {
        if (editorEl.childNodes.length === 0) {
          const p = document.createElement("p");
          editorEl.appendChild(p);
          range.selectNodeContents(p);
          range.collapse(false);
        }
        const wrapper = document.createElement(tagName);
        const zwsp = document.createTextNode("\u200B");
        wrapper.appendChild(zwsp);
        range.insertNode(wrapper);
        const next = document.createRange();
        next.setStart(zwsp, 1);
        next.collapse(true);
        sel?.removeAllRanges();
        sel?.addRange(next);
      }
      emitFromDom();
      return;
    }

    const slices = getBlockSlices(range);
    const shouldUnwrap = isRangeFullyWrappedIn(range, matchTags);
    const results: RangeEndpoints[] = [];

    for (const sub of slices) {
      if ((sub.toString() ?? "").length === 0) continue;
      if (shouldUnwrap) {
        const ep = unwrapSubRange(sub, tagName, matchTags);
        if (ep) results.push(mergeAdjacentTextForEndpoints(ep));
      } else {
        results.push(applyInlineToSubRange(sub, tagName, matchTags));
      }
    }

    if (results.length > 0 && sel) {
      const first = results[0];
      const last = results[results.length - 1];
      const next = document.createRange();
      next.setStart(first.startNode, first.startOffset);
      next.setEnd(last.endNode, last.endOffset);
      sel.removeAllRanges();
      sel.addRange(next);
    }

    emitFromDom();
  }

  export function focus() {
    if (!editorEl) return;
    editorEl.focus();
    const existing = getEditorRange();
    if (!existing) {
      placeCaretAtEnd(editorEl.lastElementChild ?? editorEl);
    }
    updateFormatState();
  }

  export function toggleBold() {
    toggleInlineTag("strong");
  }

  export function toggleItalic() {
    toggleInlineTag("em");
  }

  export function toggleHeading() {
    if (!editorEl || disabled) return;
    editorEl.focus();
    const range = ensureEditorRange();
    if (!range) return;

    const sel = window.getSelection();
    let block = findDirectBlock(range.startContainer);

    if (!block) {
      // Editor is either empty or holds bare inline/text nodes directly under editorEl.
      const p = document.createElement("p");
      if (editorEl.childNodes.length === 0) {
        p.appendChild(document.createElement("br"));
        editorEl.appendChild(p);
      } else {
        while (editorEl.firstChild) {
          p.appendChild(editorEl.firstChild);
        }
        editorEl.appendChild(p);
      }
      block = p;
    }

    const isHeading = HEADING_TAGS.has(block.tagName.toUpperCase());
    const replacement = document.createElement(isHeading ? "p" : "h3");
    while (block.firstChild) {
      replacement.appendChild(block.firstChild);
    }
    editorEl.replaceChild(replacement, block);

    const next = document.createRange();
    next.selectNodeContents(replacement);
    next.collapse(false);
    sel?.removeAllRanges();
    sel?.addRange(next);

    emitFromDom();
  }

  export function undo() {
    if (!editorEl || disabled || historyIndex <= 0) return;
    historyIndex -= 1;
    const prev = history[historyIndex];
    renderDomFromValue(editorEl, prev);
    lastSyncedValue = prev;
    editorEl.focus();
    placeCaretAtEnd(editorEl.lastElementChild ?? editorEl);
    onChange(prev);
    updateFormatState();
    emitHistoryState();
  }

  export function redo() {
    if (!editorEl || disabled || historyIndex < 0 || historyIndex >= history.length - 1) return;
    historyIndex += 1;
    const next = history[historyIndex];
    renderDomFromValue(editorEl, next);
    lastSyncedValue = next;
    editorEl.focus();
    placeCaretAtEnd(editorEl.lastElementChild ?? editorEl);
    onChange(next);
    updateFormatState();
    emitHistoryState();
  }

  function handleKeydown(event: KeyboardEvent) {
    if (disabled || !(event.ctrlKey || event.metaKey) || event.altKey) return;
    const key = event.key.toLowerCase();
    if (key === "z") {
      event.preventDefault();
      if (event.shiftKey) redo();
      else undo();
    } else if (key === "y" && !event.shiftKey) {
      event.preventDefault();
      redo();
    }
  }

  function handlePaste(event: ClipboardEvent) {
    if (disabled) return;
    event.preventDefault();
    const text = event.clipboardData?.getData("text/plain") ?? "";
    if (!text || !editorEl) return;

    const range = ensureEditorRange();
    if (!range) return;
    range.deleteContents();

    const lines = text.split(/\r?\n/);
    const frag = document.createDocumentFragment();
    let lastInserted: Node | null = null;
    for (let i = 0; i < lines.length; i += 1) {
      if (i > 0) {
        const br = document.createElement("br");
        frag.appendChild(br);
        lastInserted = br;
      }
      if (lines[i]) {
        const node = document.createTextNode(lines[i]);
        frag.appendChild(node);
        lastInserted = node;
      }
    }
    range.insertNode(frag);
    if (lastInserted) {
      const sel = window.getSelection();
      const next = document.createRange();
      if (lastInserted.nodeType === 3) {
        next.setStart(lastInserted, (lastInserted.textContent ?? "").length);
      } else {
        next.setStartAfter(lastInserted);
      }
      next.collapse(true);
      sel?.removeAllRanges();
      sel?.addRange(next);
    }
    emitFromDom();
  }
</script>

<div class="wysiwyg-wrap">
  {#if isEmpty && placeholder}
    <span class="wysiwyg-placeholder" aria-hidden="true">{placeholder}</span>
  {/if}
  <div
    bind:this={editorEl}
    {id}
    class={`wysiwyg-editor ${className}`}
    class:input-invalid={invalid}
    role="textbox"
    aria-multiline="true"
    aria-label={ariaLabel}
    aria-invalid={invalid ? "true" : undefined}
    aria-describedby={ariaDescribedby}
    aria-disabled={disabled ? "true" : undefined}
    contenteditable={disabled ? "false" : "true"}
    tabindex={disabled ? -1 : 0}
    oninput={emitFromDom}
    onkeydown={handleKeydown}
    onpaste={handlePaste}
    onkeyup={updateFormatState}
    onmouseup={updateFormatState}
    onfocus={updateFormatState}
  ></div>
</div>
