export type ToastKind = "success" | "error";

export interface ToastItem {
  id: number;
  kind: ToastKind;
  message: string;
}

let nextId = 1;
const toasts = $state<ToastItem[]>([]);

export function getToasts(): ToastItem[] {
  return toasts;
}

export function dismissToast(id: number) {
  const idx = toasts.findIndex((t) => t.id === id);
  if (idx !== -1) toasts.splice(idx, 1);
}

export function pushToast(kind: ToastKind, message: string, durationMs?: number) {
  const id = nextId++;
  toasts.push({ id, kind, message });
  const timeout = durationMs ?? (kind === "success" ? 3500 : 6500);
  if (timeout > 0) {
    setTimeout(() => dismissToast(id), timeout);
  }
}

export function toastSuccess(message: string) {
  pushToast("success", message);
}

export function toastError(message: string) {
  pushToast("error", message);
}
