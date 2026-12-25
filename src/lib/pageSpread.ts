/** 3D page-flip spread model (must-fix slice 1).
 *
 * The cover is its own spread/state: it never sits beside page 1. Reader
 * index 0 is the cover; page numbers are 1-based story pages.
 */

export type SpreadLeaf = { kind: "cover" } | { kind: "page"; page: number } | { kind: "blank" };

export interface Spread {
  right: SpreadLeaf;
  left: SpreadLeaf;
}

/** Visible spread for a reader index: the cover alone, then page N with the
 * previous sheet on the left (blank inside-cover for page 1). */
export function spreadFor(index: number): Spread {
  if (index <= 0) {
    return { right: { kind: "cover" }, left: { kind: "blank" } };
  }
  return {
    right: { kind: "page", page: index },
    left: index > 1 ? { kind: "page", page: index - 1 } : { kind: "blank" },
  };
}

export interface FlipLeaf {
  front: SpreadLeaf;
  back: SpreadLeaf;
}

/** Turning leaf for a flip from the given index: turning next carries the
 * current right page left (its back is the same sheet, blank inside-cover
 * when leaving the cover); turning back carries the current left page right. */
export function flipLeafFor(index: number, dir: "next" | "prev"): FlipLeaf {
  if (dir === "next") {
    const front: SpreadLeaf =
      index <= 0 ? { kind: "cover" } : { kind: "page", page: index };
    const back: SpreadLeaf = index >= 1 ? front : { kind: "blank" };
    return { front, back };
  }
  const front: SpreadLeaf =
    index - 1 <= 0 ? { kind: "cover" } : { kind: "page", page: index - 1 };
  const back: SpreadLeaf =
    index > 1 ? { kind: "page", page: index - 1 } : { kind: "blank" };
  return { front, back };
}
