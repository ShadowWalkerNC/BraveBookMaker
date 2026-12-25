import { describe, expect, it } from "vitest";
import {
  clamp01,
  easeInOutCubic,
  easeOutBack,
  easeOutCubic,
  moveToward,
  shelfTargets,
  stepShelfMotion,
  SHELF_PULL_SECONDS,
  SHELF_ROT_SECONDS,
  type ShelfMotionState,
} from "./shelfMotion";

const FRAME = 1 / 60;

function simulate(
  start: ShelfMotionState,
  isSelected: boolean,
  frames: number,
): ShelfMotionState[] {
  const history: ShelfMotionState[] = [{ ...start }];
  let state = { ...start };
  for (let i = 0; i < frames; i++) {
    state = stepShelfMotion(state, isSelected, FRAME);
    history.push({ ...state });
  }
  return history;
}

describe("shelfMotion tween primitives", () => {
  it("moveToward steps without overshooting", () => {
    expect(moveToward(0, 1, 0.1)).toBeCloseTo(0.1, 9);
    expect(moveToward(0.95, 1, 0.1)).toBe(1);
    expect(moveToward(1, 0, 0.25)).toBeCloseTo(0.75, 9);
    expect(moveToward(0.1, 0, 0.25)).toBe(0);
    expect(moveToward(0.5, 0.5, 0.1)).toBe(0.5);
  });

  it("easings pin endpoints and settle", () => {
    expect(clamp01(-0.5)).toBe(0);
    expect(clamp01(1.5)).toBe(1);
    expect(easeOutCubic(0)).toBe(0);
    expect(easeOutCubic(1)).toBe(1);
    expect(easeInOutCubic(0)).toBe(0);
    expect(easeInOutCubic(1)).toBe(1);
    expect(easeInOutCubic(0.5)).toBeCloseTo(0.5, 9);
    expect(easeOutBack(0)).toBeCloseTo(0, 9);
    expect(easeOutBack(1)).toBeCloseTo(1, 9);
    // Slight overshoot mid-flight so the pull-out lands with a tiny settle.
    expect(Math.max(easeOutBack(0.7), easeOutBack(0.8), easeOutBack(0.9))).toBeGreaterThan(1);
  });
});

describe("shelfMotion sequencing", () => {
  it("pulls straight out first, then rotates to cover (~250ms + ~300ms)", () => {
    const history = simulate({ pull: 0, rot: 0 }, true, 60);

    // No rotation until the book is fully out.
    const firstRotFrame = history.findIndex((s) => s.rot > 0);
    expect(firstRotFrame).toBeGreaterThan(0);
    expect(history[firstRotFrame].pull).toBe(1);

    // Pull completes in ~250ms, rotation in ~300ms after that: total in 550-750ms.
    const pullDoneAt = history.findIndex((s) => s.pull === 1) * FRAME * 1000;
    expect(pullDoneAt).toBeLessThanOrEqual(250 + FRAME * 1000);
    const rotDoneAt = history.findIndex((s) => s.rot === 1) * FRAME * 1000;
    expect(rotDoneAt).toBeGreaterThanOrEqual(549);
    expect(rotDoneAt).toBeLessThanOrEqual(750);
    expect(history[history.length - 1]).toEqual({ pull: 1, rot: 1 });
  });

  it("reshelves in reverse: rotate back to spine first, then slide in flush", () => {
    const history = simulate({ pull: 1, rot: 1 }, false, 60);

    // Pull holds while rotation returns, then slides in once rot <= 0.25.
    const firstPullDrop = history.findIndex((s) => s.pull < 1);
    expect(firstPullDrop).toBeGreaterThan(0);
    expect(history[firstPullDrop].rot).toBeLessThanOrEqual(0.25);
    expect(history[0].rot).toBe(1);
    expect(history[1].rot).toBeLessThan(1);
    expect(history[history.length - 1]).toEqual({ pull: 0, rot: 0 });
  });

  it("is interruptible: deselecting mid-pull redirects without snapping", () => {
    let state: ShelfMotionState = { pull: 0, rot: 0 };
    for (let i = 0; i < 10; i++) state = stepShelfMotion(state, true, FRAME);
    expect(state.pull).toBeGreaterThan(0);
    expect(state.pull).toBeLessThan(1);

    let prev = { ...state };
    for (let i = 0; i < 40; i++) {
      state = stepShelfMotion(state, false, FRAME);
      expect(Math.abs(state.pull - prev.pull)).toBeLessThanOrEqual(FRAME / SHELF_PULL_SECONDS + 1e-9);
      expect(Math.abs(state.rot - prev.rot)).toBeLessThanOrEqual(FRAME / SHELF_ROT_SECONDS + 1e-9);
      prev = { ...state };
    }
    expect(state).toEqual({ pull: 0, rot: 0 });
  });

  it("shelfTargets encodes pull-before-rotate in both directions", () => {
    expect(shelfTargets(0, 0, true)).toEqual({ pullTarget: 1, rotTarget: 0 });
    expect(shelfTargets(0.9, 0, true)).toEqual({ pullTarget: 1, rotTarget: 0 });
    expect(shelfTargets(1, 0, true)).toEqual({ pullTarget: 1, rotTarget: 1 });
    expect(shelfTargets(1, 1, false)).toEqual({ pullTarget: 1, rotTarget: 0 });
    expect(shelfTargets(1, 0.2, false)).toEqual({ pullTarget: 0, rotTarget: 0 });
  });
});
