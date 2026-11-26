import { type MouseEvent, type ReactNode } from "react";

import { LangToggle, useI18n } from "../../i18n/LanguageContext";
import type { LegalSlug } from "../../modules/legal/content";
import { EkowayMark } from "./EkowayMark";

function isPlainLeftClick(event: MouseEvent<HTMLAnchorElement>): boolean {
  return event.button === 0 && !event.metaKey && !event.ctrlKey && !event.shiftKey && !event.altKey;
}

/** Zero-dependency architectural chrome for Policy and Status pages before storefront data loads. */
export function PublicSiteChrome({
  activeLegalSlug,
  onHome,
  onOpenLegal,
  onPrefetchShop,
  onShop,
  children
}: {
  activeLegalSlug?: LegalSlug;
  onHome: () => void;
  onOpenLegal?: (slug: LegalSlug) => void;
  onPrefetchShop?: () => void;
  onShop?: () => void;
  children: ReactNode;
}) {
  const { t } = useI18n();

  const legalLinks: { slug: LegalSlug; label: string }[] = [
    { slug: "privacy", label: t("shop.footer.link.privacy") },
    { slug: "terms", label: t("shop.footer.link.terms") },
    { slug: "returns", label: t("shop.footer.link.returns") },
    { slug: "delivery", label: t("shop.footer.link.delivery") },
    { slug: "contact", label: t("shop.footer.link.contact") }
  ];

  return (
    <div className="public-site-shell">
      <header className="public-header">
        <a
          className="public-logo"
          href="/"
          aria-label={t("shop.nav.home")}
          onClick={(event) => {
            if (!isPlainLeftClick(event)) return;
            event.preventDefault();
            onHome();
          }}
        >
          <EkowayMark />
          <span className="public-logo__word">EKOWAY</span>
          <i aria-hidden="true" />
          <span className="public-logo__sub">HARDWARE</span>
        </a>

        <div className="public-header__utils">
          <LangToggle />
          {onShop ? (
            <a
              className="public-header__shop"
              href="/shop"
              onClick={(event) => {
                if (!isPlainLeftClick(event)) return;
                event.preventDefault();
                onShop();
              }}
              onFocus={onPrefetchShop}
              onMouseEnter={onPrefetchShop}
            >
              {t("nav.shop")} <span aria-hidden="true">↗</span>
            </a>
          ) : null}
        </div>
      </header>

      {children}

      <footer className="public-footer">
        <div className="public-footer__inner">
          <div className="public-footer__meta">
            <strong>{t("shop.brand")}</strong>
            <span>{t("shop.footer.copy")}</span>
          </div>
          <nav className="public-footer__links" aria-label={t("legal.navLabel")}>
            {legalLinks.map((item) => (
              <a
                key={item.slug}
                aria-current={activeLegalSlug === item.slug ? "page" : undefined}
                href={`/${item.slug}`}
                onClick={(event) => {
                  if (!onOpenLegal || !isPlainLeftClick(event)) return;
                  event.preventDefault();
                  onOpenLegal(item.slug);
                }}
              >
                {item.label}
              </a>
            ))}
          </nav>
        </div>
      </footer>
    </div>
  );
}
