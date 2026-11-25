export type FontSurface = "landing" | "app";

const SURFACE_FONT_URLS: Record<FontSurface, string> = {
  landing:
    "https://fonts.googleapis.com/css2?family=Almarai:wght@300;400;700;800&family=Instrument+Serif:ital@0;1&display=swap",
  app: "https://fonts.googleapis.com/css2?family=Archivo:wght@400;500;600;700;800&family=IBM+Plex+Mono:wght@400;500&family=IBM+Plex+Sans:wght@400;500;600&display=swap"
};

const loadedFontSurfaces = new Set<FontSurface>();

export function ensureRouteFonts(surface: FontSurface): void {
  if (typeof document === "undefined" || !document.head) {
    return;
  }
  if (loadedFontSurfaces.has(surface)) {
    return;
  }
  if (document.head.querySelector(`link[data-font-surface="${surface}"]`)) {
    loadedFontSurfaces.add(surface);
    return;
  }

  loadedFontSurfaces.add(surface);
  const link = document.createElement("link");
  link.rel = "stylesheet";
  link.href = SURFACE_FONT_URLS[surface];
  link.dataset.fontSurface = surface;
  document.head.appendChild(link);
}
