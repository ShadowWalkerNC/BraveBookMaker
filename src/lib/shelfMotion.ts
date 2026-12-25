/** Delta-time 3D shelf animation primitives (must-fix slice 1).
 *
 * Each book chases retargetable 0..1 pull/rotation goals every frame, so rapid
 * clicks and reshelves redirect mid-flight instead of snapping. These pure
 * functions are unit-tested; Shelf3D.svelte maps the state to 3D poses.
 */

/** Seconds for the straight pull-out phase (~250ms ease-out). */
export const SHELF_PULL_SECONDS = 0.25;
/** Seconds for the rotate-to-cover phase (~300ms ease-in-out). */
export const SHELF_ROT_SECONDS = 0.3;
/** Seconds for hover/focus glow in/out (subtle, never rotates). */
export const SHELF_HOVER_SECONDS = 0.12;
/** Seconds for neighbors easing aside while a book rotates. */
export const SHELF_SHIFT_SECONDS = 0.3;
/** Pull progress at which rotation to cover begins: only once fully out. */
export const SHELF_ROT_START_PULL = 1;
/** Rotation progress below which a reshelving book may slide back in. */
export const SHELF_SLIDE_IN_ROT = 0.25;

export function moveToward(value: number, target: number, maxStep: number): number {
  if (value === target || maxStep <= 0) return target;
  const delta = target - value;
  return value + Math.sign(delta) * Math.min(Math.abs(delta), maxStep);
}

export function clamp01(t: number): number {
  return Math.min(1, Math.max(0, t));
}

export function easeOutCubic(t: number): number {
  return 1 - Math.pow(1 - t, 3);
}

export function easeInOutCubic(t: number): number {
  return t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2;
}

/** Slight overshoot so the pull-out lands with a tiny settle. */
export function easeOutBack(t: number): number {
  const c = 1.2;
  return 1 + (c + 1) * Math.pow(t - 1, 3) + c * Math.pow(t - 1, 2);
}

export interface ShelfMotionState {
  pull: number;
  rot: number;
}

/** Sequencing goals: pull out first, rotate once mostly out. Reshelve
 * reverses it: rotate back to spine first, then slide into the slot flush. */
export function shelfTargets(
  pull: number,
  rot: number,
  isSelected: boolean,
): { pullTarget: number; rotTarget: number } {
  return {
    pullTarget: isSelected ? 1 : rot > SHELF_SLIDE_IN_ROT ? 1 : 0,
    rotTarget: isSelected ? (pull >= SHELF_ROT_START_PULL ? 1 : 0) : 0,
  };
}

/** Advance one frame; dt is seconds (the caller clamps tab-switch spikes). */
export function stepShelfMotion(
  state: ShelfMotionState,
  isSelected: boolean,
  dt: number,
): ShelfMotionState {
  const { pullTarget, rotTarget } = shelfTargets(state.pull, state.rot, isSelected);
  return {
    pull: moveToward(state.pull, pullTarget, dt / SHELF_PULL_SECONDS),
    rot: moveToward(state.rot, rotTarget, dt / SHELF_ROT_SECONDS),
  };
}
