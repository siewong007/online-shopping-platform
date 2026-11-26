import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { renderToStaticMarkup } from "react-dom/server";

import { LanguageProvider } from "../../src/i18n/LanguageContext";
import { LandingView } from "../../src/modules/landing/LandingView";
import { LegalPage } from "../../src/modules/legal/LegalPage";
import { PublicSiteChrome } from "../../src/shared/components/PublicSiteChrome";
import { StatusPage } from "../../src/shared/components/StatusPage";

describe("hidden online shopping and admin surfaces", () => {
  test("LandingView hides shop, account, cart, and admin entry points when onOpenShop is omitted", () => {
    const html = renderToStaticMarkup(
      <LanguageProvider>
        <LandingView />
      </LanguageProvider>
    );

    expect(html).not.toContain('href="/shop');
    expect(html).not.toContain('href="/admin');
    expect(html).not.toContain("Shop online");
    expect(html).not.toContain("Browse in shop");
    expect(html).not.toContain(">My Account<");
    expect(html).not.toContain(">Cart<");
    expect(html).toContain('class="cta-pill" href="https://wa.me/60174056993');
    expect(html).toContain('class="cat-row cat-row--wa"');
  });

  test("LandingView renders shop, account, and cart entry points when callbacks are provided", () => {
    const html = renderToStaticMarkup(
      <LanguageProvider>
        <LandingView
          cartCount={2}
          onOpenAccount={() => undefined}
          onOpenCart={() => undefined}
          onOpenShop={() => undefined}
        />
      </LanguageProvider>
    );

    expect(html).toContain('href="/shop');
    expect(html).toContain("Shop online");
    expect(html).toContain("Browse in shop");
    expect(html).toContain(">My Account<");
    expect(html).toContain('>Cart<span class="nav-cart-badge">2</span>');
    expect(html).toContain("cta-pill cta-pill--ghost");
  });

  test("PublicSiteChrome, LegalPage, and StatusPage omit shop actions when onShop/onBack are omitted", () => {
    const chromeHtml = renderToStaticMarkup(
      <LanguageProvider>
        <PublicSiteChrome onHome={() => undefined}>
          <main>Body</main>
        </PublicSiteChrome>
      </LanguageProvider>
    );
    expect(chromeHtml).not.toContain('href="/shop');
    expect(chromeHtml).not.toContain("Shop online");

    const legalHtml = renderToStaticMarkup(
      <LanguageProvider>
        <LegalPage onHome={() => undefined} slug="privacy" />
      </LanguageProvider>
    );
    expect(legalHtml).not.toContain("Back to the store");
    expect(legalHtml).not.toContain('href="/shop');
    expect(legalHtml).toContain("Go to home");

    const statusHtml = renderToStaticMarkup(
      <LanguageProvider>
        <StatusPage code="404" onGoHome={() => undefined} />
      </LanguageProvider>
    );
    expect(statusHtml).not.toContain("Browse the store");
    expect(statusHtml).not.toContain('href="/shop');
    expect(statusHtml).toContain("Go to home");
  });

  test("frontend/index.html noscript fallback removes static shop section and links", () => {
    const html = readFileSync(resolve(import.meta.dir, "../../index.html"), "utf8");
    expect(html).not.toContain('href="#shop"');
    expect(html).not.toContain('id="shop"');
  });
});
