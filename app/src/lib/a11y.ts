// Помощники доступности: ловушка фокуса для модальных окон и стрелки в radiogroup.

const FOCUSABLE =
  'a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])';

function focusables(root: HTMLElement): HTMLElement[] {
  return [...root.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(
    (el) => el.offsetParent !== null || el === document.activeElement,
  );
}

/** Ловушка фокуса для диалога: удерживает Tab внутри и возвращает фокус при закрытии. */
export function modal(node: HTMLElement) {
  const prev = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  if (!node.contains(document.activeElement)) {
    const first = focusables(node)[0];
    (first ?? node).focus();
  }
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key !== "Tab") return;
    const list = focusables(node);
    if (list.length === 0) {
      e.preventDefault();
      node.focus();
      return;
    }
    const first = list[0]!;
    const last = list[list.length - 1]!;
    const active = document.activeElement;
    if (e.shiftKey) {
      if (active === first || !node.contains(active)) {
        e.preventDefault();
        last.focus();
      }
    } else if (active === last || !node.contains(active)) {
      e.preventDefault();
      first.focus();
    }
  };
  node.addEventListener("keydown", onKeyDown);
  return {
    destroy() {
      node.removeEventListener("keydown", onKeyDown);
      if (prev && prev.isConnected) prev.focus();
    },
  };
}

/** Стрелки ←/→/↑/↓ и Home/End внутри `role="radiogroup"` на кнопках `role="radio"`. */
export function radioKeys(e: KeyboardEvent) {
  if (!["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End"].includes(e.key)) return;
  const group = e.currentTarget as HTMLElement | null;
  if (!group) return;
  const items = [...group.querySelectorAll<HTMLButtonElement>('[role="radio"]:not(:disabled)')];
  if (items.length === 0) return;
  const current = items.findIndex((b) => b === document.activeElement || b.getAttribute("aria-checked") === "true");
  let next = 0;
  if (e.key === "Home") next = 0;
  else if (e.key === "End") next = items.length - 1;
  else if (e.key === "ArrowRight" || e.key === "ArrowDown") next = current < 0 ? 0 : (current + 1) % items.length;
  else next = current < 0 ? items.length - 1 : (current - 1 + items.length) % items.length;
  e.preventDefault();
  const target = items[next]!;
  target.focus();
  target.click();
}
