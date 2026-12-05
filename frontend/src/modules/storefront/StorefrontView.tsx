import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";

import { useI18n } from "@/i18n/LanguageContext";
import { acquireModalInert } from "@/shared/components/modalInert";
import { JOB_LENSES } from "./jobLenses";
import type { StorefrontSort } from "@/types";
import "./storefront.css";

import {
  askPriceHref,
  formatWorklistPrice,
  localizeCategoryName,
  PREVIEW_NOTICE_ENABLED,
  PRICE_PRESETS,
  priceInputToCents,
  productStockState,
  PUBLIC_PRICES_ENABLED,
  PURCHASE_ENABLED,
  WA_COUNTER
} from "./helpers";
import {
  EmptyResults,
  IconClose,
  JobBand,
  JobContextDisclosure,
  JobContextRail,
  ListingProductMedia,
  ListingStockLine,
  ShopListingSkeletonRows,
  type StorefrontViewProps
} from "./ProductListing";

export function StorefrontView({
  activeJobId,
  cartQuantitiesById,
  filteredProducts,
  isLoadingMoreProducts,
  isRefetching,
  isShowingFallbackData,
  onLoadMoreProducts,
  totalProducts,
  maxPriceCents,
  minPriceCents,
  onAddToCart,
  onApplyVoucher,
  onChangeCategory,
  onChangeMaxPrice,
  onChangeMinPrice,
  onChangeSearch,
  onChangeSort,
  onGrabPromotion,
  onReturnFocusComplete,
  onSelectJob,
  onUpdateQuantity,
  onViewProduct,
  publicOffers,
  returnFocusProductId,
  searchTerm,
  selectedCategory,
  selectedPromotionId,
  sortOption,
  storefront,
  voucherCode,
  inStockOnly,
  onSaleOnly,
  onChangeInStockOnly,
  onChangeOnSaleOnly,
  onFiltersOpenChange
}: StorefrontViewProps) {
  const { lang, t } = useI18n();
  const [isFiltersOpen, setIsFiltersOpen] = useState(false);
  const [minPriceDraft, setMinPriceDraft] = useState(() =>
    minPriceCents == null ? "" : String(minPriceCents / 100)
  );
  const [maxPriceDraft, setMaxPriceDraft] = useState(() =>
    maxPriceCents == null ? "" : String(maxPriceCents / 100)
  );
  const filtersToggleRef = useRef<HTMLButtonElement | null>(null);
  const productFieldRef = useRef<HTMLElement | null>(null);
  const sidebarRef = useRef<HTMLElement | null>(null);

  const [prevMinPriceCents, setPrevMinPriceCents] = useState(minPriceCents);
  if (prevMinPriceCents !== minPriceCents) {
    setPrevMinPriceCents(minPriceCents);
    const next = minPriceCents == null ? "" : String(minPriceCents / 100);
    if (priceInputToCents(minPriceDraft) !== minPriceCents) {
      setMinPriceDraft(next);
    }
  }

  const [prevMaxPriceCents, setPrevMaxPriceCents] = useState(maxPriceCents);
  if (prevMaxPriceCents !== maxPriceCents) {
    setPrevMaxPriceCents(maxPriceCents);
    const next = maxPriceCents == null ? "" : String(maxPriceCents / 100);
    if (priceInputToCents(maxPriceDraft) !== maxPriceCents) {
      setMaxPriceDraft(next);
    }
  }

  // Host for the filter drawer portal. It carries `storefront-shell` because every
  // drawer/backdrop rule in styles.css is scoped under that class, and `display:
  // contents` keeps the host itself out of layout.
  const [filterHost] = useState(() => {
    const host = document.createElement("div");
    host.className = "storefront-shell";
    host.style.display = "contents";
    return host;
  });

  useEffect(() => {
    document.body.appendChild(filterHost);
    return () => filterHost.remove();
  }, [filterHost]);
  const availableJobs = useMemo(
    () =>
      isShowingFallbackData
        ? []
        : JOB_LENSES.filter(
            (job) =>
              job.approvedForProduction &&
              job.departmentSlugs.some((slug) =>
                filteredProducts.some((product) => product.category_slug === slug)
              )
          ),
    [filteredProducts, isShowingFallbackData]
  );
  const activeJob = activeJobId
    ? (availableJobs.find((job) => job.id === activeJobId) ?? null)
    : null;

  useEffect(() => {
    onFiltersOpenChange?.(isFiltersOpen);
  }, [isFiltersOpen, onFiltersOpenChange]);

  useEffect(() => {
    return () => {
      onFiltersOpenChange?.(false);
    };
  }, [onFiltersOpenChange]);

  useEffect(() => {
    if (!isFiltersOpen) return;

    const getFocusables = () =>
      Array.from(
        sidebarRef.current?.querySelectorAll<HTMLElement>(
          "button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex='-1'])"
        ) ?? []
      ).filter((element) => element.offsetParent !== null);

    getFocusables()[0]?.focus();

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        setIsFiltersOpen(false);
        return;
      }

      if (event.key !== "Tab") return;
      const focusables = getFocusables();
      if (focusables.length === 0) return;
      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      const active = document.activeElement as HTMLElement | null;
      if (!active || !sidebarRef.current?.contains(active)) {
        event.preventDefault();
        first.focus();
        return;
      }
      if (event.shiftKey && active === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && active === last) {
        event.preventDefault();
        first.focus();
      }
    };

    const previousOverflow = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    document.addEventListener("keydown", onKeyDown);

    // The drawer is portalled to <body>, so marking the app shell inert keeps a
    // screen reader's virtual cursor out of the page behind it — Tab alone only
    // traps the keyboard.
    const toggleButton = filtersToggleRef.current;
    const releaseInert = acquireModalInert(filterHost);

    return () => {
      document.body.style.overflow = previousOverflow;
      document.removeEventListener("keydown", onKeyDown);
      releaseInert();
      // Only restore focus when the toggle is still on the page; on unmount it
      // is gone and focusing it would steal focus from the next view.
      if (toggleButton?.isConnected) {
        toggleButton.focus();
      }
    };
  }, [filterHost, isFiltersOpen]);

  const onReturnFocusCompleteRef = useRef(onReturnFocusComplete);
  useEffect(() => {
    onReturnFocusCompleteRef.current = onReturnFocusComplete;
  }, [onReturnFocusComplete]);

  useEffect(() => {
    if (returnFocusProductId === null) return;

    const timeout = window.setTimeout(() => {
      const productControl = productFieldRef.current?.querySelector<HTMLButtonElement>(
        `[data-product-focus-id="${returnFocusProductId}"]`
      );
      if (!productControl && isRefetching) return;

      (productControl ?? productFieldRef.current)?.focus();
      productControl?.scrollIntoView({ block: "center", inline: "nearest" });
      onReturnFocusCompleteRef.current();
    }, 0);

    return () => window.clearTimeout(timeout);
  }, [isRefetching, returnFocusProductId]);

  const visibleProducts = useMemo(
    () =>
      activeJob
        ? filteredProducts.filter((product) =>
            activeJob.departmentSlugs.includes(product.category_slug)
          )
        : filteredProducts,
    [activeJob, filteredProducts]
  );
  // Department counts come from the API and respect every filter except the department
  // itself, so they show where else the current search has results.
  const countBySlug = useMemo(
    () => new Map(storefront.category_counts.map((entry) => [entry.category_slug, entry.count])),
    [storefront.category_counts]
  );
  const departmentsWithStock = useMemo(
    () =>
      storefront.categories.filter(
        (category) =>
          category.slug === "all" ||
          category.slug === selectedCategory ||
          (countBySlug.get(category.slug) ?? 0) > 0
      ),
    [countBySlug, selectedCategory, storefront.categories]
  );
  const departmentCount = useMemo(
    () => new Set(visibleProducts.map((product) => product.category_slug)).size,
    [visibleProducts]
  );
  const categoryBySlug = useMemo(
    () => new Map(storefront.categories.map((category) => [category.slug, category])),
    [storefront.categories]
  );
  const activeFilterCount =
    Number(Boolean(searchTerm)) +
    Number(selectedCategory !== "all") +
    Number(activeJob !== null) +
    (PUBLIC_PRICES_ENABLED ? Number(minPriceCents != null || maxPriceCents != null) : 0) +
    Number(onSaleOnly) +
    Number(inStockOnly);
  const activePreset = PRICE_PRESETS.find(
    (preset) => preset.minCents === (minPriceCents ?? -1) && preset.maxCents === maxPriceCents
  );

  const clearAllFilters = () => {
    onChangeSearch("");
    onChangeCategory("all");
    onSelectJob(null);
    onChangeMinPrice(null);
    onChangeMaxPrice(null);
    onChangeOnSaleOnly(false);
    onChangeInStockOnly(false);
  };

  return (
    <>
      {availableJobs.length > 0 ? (
        <JobBand
          activeJob={activeJob}
          departmentCount={departmentCount}
          jobs={availableJobs}
          onSelectJob={onSelectJob}
          productCount={visibleProducts.length}
        />
      ) : null}

      <main
        className={`worklist-catalogue-shell${activeJob ? "" : " worklist-catalogue-shell--all"}`}
      >
        {activeJob ? (
          <>
            <JobContextRail
              categories={storefront.categories}
              job={activeJob}
              products={visibleProducts}
            />
            <JobContextDisclosure
              categories={storefront.categories}
              job={activeJob}
              products={visibleProducts}
            />
          </>
        ) : null}

        <section
          aria-label={t("shop.products.title")}
          className="worklist-product-field"
          ref={productFieldRef}
          tabIndex={-1}
        >
          {isShowingFallbackData ? (
            <div className="shop-offline-banner worklist-offline-notice" role="status">
              <span>{t("shop.offline.banner")}</span>
              <button onClick={() => window.location.reload()} type="button">
                {t("shop.offline.reload")}
              </button>
            </div>
          ) : null}
          {!PURCHASE_ENABLED && !PREVIEW_NOTICE_ENABLED ? (
            <div className="shop-offline-banner worklist-offline-notice" role="status">
              <span>{t("shop.purchase.banner")}</span>
              <a
                className="outline-button"
                href={WA_COUNTER}
                rel="noopener noreferrer"
                target="_blank"
              >
                {t("shop.purchase.askPrice")}
              </a>
            </div>
          ) : null}
          {PURCHASE_ENABLED &&
          publicOffers &&
          (publicOffers.promotions.length > 0 || publicOffers.vouchers.length > 0) ? (
            <section className="worklist-offers-strip" aria-label={t("shop.offers.heading")}>
              <div className="worklist-offers-strip__head">
                <strong>{t("shop.offers.heading")}</strong>
                <span>{t("shop.offers.note")}</span>
              </div>
              <div className="worklist-offers-strip__items">
                {publicOffers.promotions.map((promotion) => {
                  const isActive = selectedPromotionId === promotion.id;
                  return (
                    <div
                      className={`worklist-offer-pill${isActive ? " is-active" : ""}`}
                      key={`promo-${promotion.id}`}
                    >
                      <div className="worklist-offer-pill__copy">
                        <strong>{promotion.title}</strong>
                        <span>{promotion.label}</span>
                      </div>
                      <button
                        className="worklist-offer-pill__action"
                        onClick={() => onGrabPromotion(promotion.id)}
                        type="button"
                      >
                        {isActive ? t("shop.offers.applied") : t("shop.offers.grabPromo")}
                      </button>
                    </div>
                  );
                })}
                {publicOffers.vouchers.map((voucher) => {
                  const normalizedCurrent = voucherCode?.trim().toUpperCase() ?? "";
                  const isActive = normalizedCurrent === voucher.code.trim().toUpperCase();
                  return (
                    <div
                      className={`worklist-offer-pill${isActive ? " is-active" : ""}`}
                      key={`voucher-${voucher.id}`}
                    >
                      <div className="worklist-offer-pill__copy">
                        <code>{voucher.code}</code>
                        <span>{voucher.title}</span>
                      </div>
                      {onApplyVoucher ? (
                        <button
                          className="worklist-offer-pill__action"
                          onClick={() => onApplyVoucher(voucher.code)}
                          type="button"
                        >
                          {isActive ? t("shop.offers.applied") : t("shop.offers.applyVoucher")}
                        </button>
                      ) : null}
                    </div>
                  );
                })}
              </div>
            </section>
          ) : null}
          <div className="worklist-toolbar">
            <span className="worklist-toolbar__count" aria-live="polite">
              {activeJob
                ? t("shop.jobs.resultCount", { products: totalProducts, job: activeJob.name })
                : t("shop.toolbar.results", { n: totalProducts })}
            </span>
            <div className="worklist-toolbar__controls">
              <button
                aria-controls="worklist-filter-drawer"
                aria-expanded={isFiltersOpen}
                className="worklist-control"
                onClick={() => setIsFiltersOpen(true)}
                ref={filtersToggleRef}
                type="button"
              >
                {t("shop.filters.toggle")}
                {activeFilterCount > 0 ? (
                  <>
                    {" "}
                    <span>{activeFilterCount}</span>
                  </>
                ) : null}
              </button>
              <label className="worklist-sort">
                <span>{t("shop.toolbar.sort")}:</span>
                <select
                  value={sortOption}
                  onChange={(event) => onChangeSort(event.target.value as StorefrontSort)}
                >
                  <option value="featured">{t("shop.sort.featured")}</option>
                  {PUBLIC_PRICES_ENABLED ? (
                    <>
                      <option value="price_asc">{t("shop.sort.priceAsc")}</option>
                      <option value="price_desc">{t("shop.sort.priceDesc")}</option>
                    </>
                  ) : null}
                  <option value="name">{t("shop.sort.name")}</option>
                </select>
              </label>
            </div>
          </div>

          {isFiltersOpen
            ? createPortal(
                <div className="worklist-filter-overlay" style={{ display: "contents" }}>
                  <button
                    aria-label={t("shop.filters.close")}
                    className="worklist-filter-backdrop"
                    onClick={() => setIsFiltersOpen(false)}
                    type="button"
                  />
                  <aside
                    id="worklist-filter-drawer"
                    className="worklist-filter-drawer"
                    aria-label={t("shop.filters.title")}
                    aria-modal="true"
                    role="dialog"
                    ref={sidebarRef}
                  >
                    <div className="worklist-filter-drawer__header">
                      <h2>{t("shop.filters.title")}</h2>
                      <button
                        aria-label={t("shop.filters.close")}
                        onClick={() => setIsFiltersOpen(false)}
                        type="button"
                      >
                        <IconClose />
                      </button>
                    </div>
                    <fieldset className="fgroup">
                      <legend>{t("shop.filters.availability")}</legend>
                      <label className="opt">
                        <input
                          checked={inStockOnly}
                          onChange={(event) => onChangeInStockOnly(event.target.checked)}
                          type="checkbox"
                        />
                        <span>{t("shop.filters.instock")}</span>
                      </label>
                      <label className="opt">
                        <input
                          checked={onSaleOnly}
                          onChange={(event) => onChangeOnSaleOnly(event.target.checked)}
                          type="checkbox"
                        />
                        <span>{t("shop.filters.onsale")}</span>
                      </label>
                    </fieldset>
                    <fieldset className="fgroup">
                      <legend>{t("shop.filters.department")}</legend>
                      <div className="opts opts--scroll">
                        {departmentsWithStock.map((category) => (
                          <label className="opt" key={category.slug}>
                            <input
                              checked={selectedCategory === category.slug}
                              name="shop-department"
                              onChange={() => onChangeCategory(category.slug)}
                              type="radio"
                            />
                            <span>{localizeCategoryName(category, lang)}</span>
                            {category.slug === "all" ? null : (
                              <span className="opt-count">
                                {countBySlug.get(category.slug) ?? 0}
                              </span>
                            )}
                          </label>
                        ))}
                      </div>
                    </fieldset>
                    {PUBLIC_PRICES_ENABLED ? (
                      <fieldset className="fgroup">
                        <legend>{t("shop.filters.price")}</legend>
                        <div className="presets">
                          {PRICE_PRESETS.map((preset) => (
                            <button
                              className={"preset" + (activePreset === preset ? " preset--on" : "")}
                              key={`${preset.minCents}-${preset.maxCents}`}
                              onClick={() => {
                                if (activePreset === preset) {
                                  onChangeMinPrice(null);
                                  onChangeMaxPrice(null);
                                } else {
                                  onChangeMinPrice(preset.minCents);
                                  onChangeMaxPrice(preset.maxCents);
                                }
                              }}
                              type="button"
                            >
                              {preset.maxCents == null
                                ? t("shop.filters.priceOver", {
                                    n: formatWorklistPrice(preset.minCents)
                                  })
                                : preset.minCents > 0
                                  ? `${formatWorklistPrice(preset.minCents)} – ${formatWorklistPrice(preset.maxCents)}`
                                  : t("shop.filters.priceUnder", {
                                      n: formatWorklistPrice(preset.maxCents)
                                    })}
                            </button>
                          ))}
                        </div>
                        <div className="price-inputs">
                          <label>
                            <span>{t("shop.filter.min")}</span>
                            <input
                              min="0"
                              onBlur={() =>
                                setMinPriceDraft(
                                  minPriceCents == null ? "" : String(minPriceCents / 100)
                                )
                              }
                              onChange={(event) => {
                                setMinPriceDraft(event.target.value);
                                onChangeMinPrice(priceInputToCents(event.target.value));
                              }}
                              placeholder="RM 0"
                              step="0.01"
                              type="number"
                              value={minPriceDraft}
                            />
                          </label>
                          <label>
                            <span>{t("shop.filter.max")}</span>
                            <input
                              min="0"
                              onBlur={() =>
                                setMaxPriceDraft(
                                  maxPriceCents == null ? "" : String(maxPriceCents / 100)
                                )
                              }
                              onChange={(event) => {
                                setMaxPriceDraft(event.target.value);
                                onChangeMaxPrice(priceInputToCents(event.target.value));
                              }}
                              placeholder={t("shop.filter.any")}
                              step="0.01"
                              type="number"
                              value={maxPriceDraft}
                            />
                          </label>
                        </div>
                      </fieldset>
                    ) : null}
                    <button
                      className="worklist-filter-drawer__clear"
                      onClick={clearAllFilters}
                      type="button"
                    >
                      {t("shop.filters.clearAll")}
                    </button>
                  </aside>
                </div>,
                filterHost
              )
            : null}

          <div className="shop-listing-region" aria-busy={isRefetching}>
            {isRefetching ? (
              <>
                <span className="sr-only" role="status">
                  {t("shop.listing.loading")}
                </span>
                <ShopListingSkeletonRows count={6} />
              </>
            ) : visibleProducts.length === 0 ? (
              <EmptyResults
                hasSearch={Boolean(searchTerm)}
                onBrowseAll={clearAllFilters}
                onClearAll={clearAllFilters}
                onClearSearch={() => onChangeSearch("")}
                searchTerm={searchTerm}
              />
            ) : (
              <div className="shop-card-grid">
                {visibleProducts.map((product, index) => {
                  const matchedCategory = categoryBySlug.get(product.category_slug);
                  const categoryName = matchedCategory
                    ? localizeCategoryName(matchedCategory, lang)
                    : product.category_slug;
                  const stockState = productStockState(product);
                  const inCartQty = cartQuantitiesById?.get(product.id) ?? 0;

                  return (
                    <article className="shop-product-card" key={product.id}>
                      <ListingProductMedia
                        priority={index < 4}
                        product={product}
                        onOpen={() => onViewProduct(product.id)}
                      />
                      <div className="shop-product-card-body">
                        <span className="shop-product-category">{categoryName}</span>
                        <h2>
                          <button
                            aria-label={`${t("shop.product.view")}: ${product.name}`}
                            className="shop-listing-name-link"
                            data-product-focus-id={product.id}
                            onClick={() => onViewProduct(product.id)}
                            type="button"
                          >
                            {product.name}
                          </button>
                        </h2>
                        <div className="shop-product-card__commerce">
                          <span className="shop-price">
                            {PUBLIC_PRICES_ENABLED && product.price_cents > 0
                              ? formatWorklistPrice(product.price_cents)
                              : t("shop.price.ask")}
                          </span>
                          <ListingStockLine product={product} />
                        </div>
                        <div className="shop-product-card__actions">
                          <button
                            aria-label={`${t("shop.product.view")}: ${product.name}`}
                            className="worklist-view-product"
                            onClick={() => onViewProduct(product.id)}
                            type="button"
                          >
                            {t("shop.product.view")} <span aria-hidden="true">→</span>
                          </button>
                          {PURCHASE_ENABLED ? (
                            inCartQty > 0 && onUpdateQuantity ? (
                              <div
                                aria-label={t("shop.cart.inCart", { n: inCartQty })}
                                className="shop-card-qty-stepper"
                              >
                                <button
                                  aria-label={t("shop.cart.dec")}
                                  onClick={() => onUpdateQuantity(product.id, inCartQty - 1)}
                                  type="button"
                                >
                                  -
                                </button>
                                <span>{inCartQty}</span>
                                <button
                                  aria-label={t("shop.cart.inc")}
                                  disabled={inCartQty >= product.stock_quantity}
                                  onClick={() => onUpdateQuantity(product.id, inCartQty + 1)}
                                  type="button"
                                >
                                  +
                                </button>
                              </div>
                            ) : (
                              <button
                                aria-label={`${t("shop.product.add")}: ${product.name}`}
                                className="shop-add-to-cart"
                                disabled={stockState === "out"}
                                onClick={() => onAddToCart(product)}
                                type="button"
                              >
                                {t("shop.product.add")}
                              </button>
                            )
                          ) : (
                            <a
                              aria-label={`${t("shop.purchase.askPrice")}: ${product.name}`}
                              className="shop-add-to-cart"
                              href={askPriceHref(product.name)}
                              rel="noopener noreferrer"
                              target="_blank"
                            >
                              {t("shop.purchase.askPrice")}
                            </a>
                          )}
                        </div>
                      </div>
                    </article>
                  );
                })}
              </div>
            )}

            {!isRefetching && filteredProducts.length < totalProducts ? (
              <div className="shop-load-more">
                <p aria-live="polite">
                  {t("shop.listing.shownOfTotal", {
                    shown: filteredProducts.length,
                    total: totalProducts
                  })}
                </p>
                <button
                  className="outline-button"
                  disabled={isLoadingMoreProducts}
                  onClick={onLoadMoreProducts}
                  type="button"
                >
                  {isLoadingMoreProducts ? t("shop.listing.loading") : t("shop.listing.loadMore")}
                </button>
              </div>
            ) : null}
          </div>
        </section>
      </main>
    </>
  );
}
