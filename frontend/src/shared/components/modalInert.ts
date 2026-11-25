const modalTokens: { token: symbol; overlay: HTMLElement }[] = [];
const savedInertElements = new Map<HTMLElement, boolean>();

function syncInertState(): void {
  const active = modalTokens[modalTokens.length - 1]?.overlay ?? null;
  const nextInert = new Set<HTMLElement>();

  if (active && active.isConnected && typeof document !== "undefined") {
    let current: HTMLElement | null = active;
    while (current && current !== document.body && current.parentElement) {
      const parent: HTMLElement = current.parentElement;
      for (const sibling of Array.from(parent.children)) {
        if (!(sibling instanceof HTMLElement) || sibling === current) {
          continue;
        }
        if (sibling.tagName === "SCRIPT" || sibling.tagName === "STYLE") {
          continue;
        }
        nextInert.add(sibling);
      }
      current = parent;
    }
  }

  for (const [element, hadInert] of Array.from(savedInertElements.entries())) {
    if (!active || !element.isConnected || !nextInert.has(element)) {
      if (element.isConnected && !hadInert) {
        element.removeAttribute("inert");
      }
      savedInertElements.delete(element);
    }
  }

  for (const element of nextInert) {
    if (!savedInertElements.has(element)) {
      savedInertElements.set(element, element.hasAttribute("inert"));
      element.setAttribute("inert", "");
    }
  }
}

/**
 * Reference-counted background `inert` lock for modal overlays and drawers so stacked modals
 * and sibling notification banners cannot steal keyboard or screen-reader focus.
 */
export function acquireModalInert(activeOverlay: HTMLElement | null): () => void {
  if (!activeOverlay || typeof document === "undefined") {
    return () => {};
  }

  const token = Symbol("modal-inert");
  modalTokens.push({ token, overlay: activeOverlay });
  syncInertState();

  return () => {
    const index = modalTokens.findIndex((entry) => entry.token === token);
    if (index !== -1) {
      modalTokens.splice(index, 1);
    }
    syncInertState();
  };
}
