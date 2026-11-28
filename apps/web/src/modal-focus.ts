/** Keep keyboard focus inside the active modal and restore it to its opener. */
export function modalFocus(node: HTMLElement) {
  const opener =
    document.activeElement instanceof HTMLElement
      ? document.activeElement
      : null;
  const focusable = () =>
    Array.from(
      node.querySelectorAll<HTMLElement>(
        'button:not(:disabled),input:not(:disabled),select:not(:disabled),a[href],[tabindex="0"]',
      ),
    );
  queueMicrotask(() => (focusable()[0] ?? node).focus());
  const keydown = (event: KeyboardEvent) => {
    if (event.key !== "Tab") return;
    const items = focusable();
    const first = items[0] ?? node;
    const last = items.at(-1) ?? node;
    if (
      event.shiftKey &&
      (document.activeElement === first || document.activeElement === node)
    ) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first.focus();
    }
  };
  node.addEventListener("keydown", keydown);
  return {
    destroy() {
      node.removeEventListener("keydown", keydown);
      opener?.focus();
    },
  };
}
