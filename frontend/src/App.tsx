import {
  lazy,
  startTransition,
  Suspense,
  useEffect,
  useEffectEvent,
  useMemo,
  useRef,
  useState
} from "react";

import { useI18n } from "./i18n/LanguageContext";
import type { AccountAuthView } from "./modules/customer_auth/AccountDrawer";
import { type LegalSlug } from "./modules/legal/content";
import { fetchPublicOffers } from "./modules/offers/api/offersApi";
import type { PublicOffersPayload } from "./modules/offers/types";
import { startPaymentCheckout as startPaymentCheckoutRequest } from "./modules/orders/api/orderApi";
import { JOB_LENSES, type JobLensId } from "./modules/storefront/jobLenses";
import {
  fetchStorefront,
  findInitialProductById,
  initialProductDirectory
} from "./modules/storefront/api/storefrontApi";
import {
  CART_STORAGE_KEY,
  PURCHASE_ENABLED,
  reconcileCartStock
} from "./modules/storefront/helpers";
import {
  readRecentlyViewed,
  recordRecentlyViewed,
  writeRecentlyViewed
} from "./modules/storefront/recentlyViewed";
import { SupportChatEntry } from "./modules/support/components/SupportChatEntry";
import { consumePaymentReturn, takePendingPayment } from "./modules/payments/paymentReturn";
import {
  getCustomerAuthToken,
  setSupportAuthToken,
  subscribeCustomerUnauthorized
} from "./shared/api/http";
import { StatusPage } from "./shared/components/StatusPage";
import { ensureRouteFonts } from "./shared/fonts";
import { useNotifications } from "./shared/notifications";
import { applyRouteSeo, buildRouteSeo } from "./shared/seo";
import type {
  CartItem,
  Category,
  CreateOrderInput,
  PaymentCheckout,
  Product,
  StorefrontPayload,
  StorefrontSort
} from "./types";

import { ADMIN_ENABLED, SHOP_ENABLED } from "./app/featureFlags";
import {
  buildAdminTabSearch,
  buildShopFilterSearch,
  consumePasswordResetToken,
  DEFAULT_SHOP_FILTER_STATE,
  legalSlugFromPath,
  parseAdminTabSearch,
  parseShopFilterSearch,
  productIdFromPath,
  type ShopFilterState,
  viewFromPath,
  type View
} from "./app/routing";
import { clearStoredAccountEmail, readStoredAccountEmail, rememberAccountEmail } from "./app/utils";
import {
  appendProductToCart,
  removeProductFromStorefront,
  removeStorefrontCategory,
  replaceStorefrontCategory,
  resolveCategoryHint,
  setCartItemQuantity,
  syncProductInStorefront,
  upsertStorefrontCategory
} from "./app/storefrontSync";

const preloadLandingView = () => import("./modules/landing/LandingView");
const preloadLegalPage = () => import("./modules/legal/LegalPage");
const preloadAdminShell = () => import("./app/AdminShell");
const preloadShopChrome = () => import("./modules/storefront/ShopChrome");
const preloadStorefrontView = () => import("./modules/storefront/StorefrontView");
const preloadProductDetailView = () => import("./modules/storefront/ProductDetailView");
const preloadCartDrawer = () => import("./modules/storefront/CartDrawer");
const preloadAccountDrawer = () => import("./modules/customer_auth/AccountDrawer");

const LandingView = lazy(() => preloadLandingView().then((m) => ({ default: m.LandingView })));
const LegalPage = lazy(() => preloadLegalPage().then((m) => ({ default: m.LegalPage })));
const AdminShell = lazy(() => preloadAdminShell().then((m) => ({ default: m.AdminShell })));
const ShopHeader = lazy(() => preloadShopChrome().then((m) => ({ default: m.ShopHeader })));
const ShopFooter = lazy(() => preloadShopChrome().then((m) => ({ default: m.ShopFooter })));
const StorefrontView = lazy(() =>
  preloadStorefrontView().then((m) => ({ default: m.StorefrontView }))
);
const ProductDetailView = lazy(() =>
  preloadProductDetailView().then((m) => ({ default: m.ProductDetailView }))
);
const CartDrawer = lazy(() => preloadCartDrawer().then((m) => ({ default: m.CartDrawer })));
const AccountDrawer = lazy(() =>
  preloadAccountDrawer().then((m) => ({ default: m.AccountDrawer }))
);

export default function App() {
  const [initialView] = useState<View>(() => viewFromPath(window.location.pathname));
  const [initialPasswordReset] = useState(() =>
    consumePasswordResetToken(window.location.search, window.location.hash)
  );
  const [initialShopFilters] = useState(() =>
    initialView === "store"
      ? parseShopFilterSearch(window.location.search)
      : DEFAULT_SHOP_FILTER_STATE
  );
  const [view, setView] = useState<View>(initialView);
  // Held in state rather than read from location at render time: moving between two
  // policy pages leaves `view` on "legal", so nothing would trigger a re-render.
  const [legalSlug, setLegalSlug] = useState<LegalSlug | null>(() =>
    legalSlugFromPath(window.location.pathname)
  );
  const [productDetailId, setProductDetailId] = useState<number | null>(() =>
    SHOP_ENABLED ? productIdFromPath(window.location.pathname) : null
  );
  const [storefront, setStorefront] = useState<StorefrontPayload | null>(null);
  const [isStorefrontFallback, setIsStorefrontFallback] = useState(false);
  const [isLoadingMoreProducts, setIsLoadingMoreProducts] = useState(false);
  // Held here, not in StorefrontView: with a paged catalogue these must be part of the
  // query, otherwise they only filter the 60 products that happen to be loaded.
  const [inStockOnly, setInStockOnly] = useState(initialShopFilters.inStockOnly);
  const [onSaleOnly, setOnSaleOnly] = useState(initialShopFilters.onSaleOnly);
  const [isStorefrontRefetching, setIsStorefrontRefetching] = useState(false);
  const [isStorefrontFiltersOpen, setIsStorefrontFiltersOpen] = useState(false);
  const [publicOffers, setPublicOffers] = useState<PublicOffersPayload | null>(null);
  const [selectedCategory, setSelectedCategory] = useState(initialShopFilters.category);
  const [activeJobId, setActiveJobId] = useState<JobLensId | null>(initialShopFilters.jobId);
  const [searchTerm, setSearchTerm] = useState(initialShopFilters.q);
  const [returnFocusProductId, setReturnFocusProductId] = useState<number | null>(null);
  const [minPriceCents, setMinPriceCents] = useState<number | null>(
    initialShopFilters.minPriceCents
  );
  const [maxPriceCents, setMaxPriceCents] = useState<number | null>(
    initialShopFilters.maxPriceCents
  );
  const [sortOption, setSortOption] = useState<StorefrontSort>(initialShopFilters.sort);
  const [cart, setCart] = useState<CartItem[]>(() => {
    try {
      const stored = window.localStorage.getItem(CART_STORAGE_KEY);
      if (!stored) return [];
      const parsed: unknown = JSON.parse(stored);
      if (!Array.isArray(parsed)) return [];
      return parsed.filter(
        (entry): entry is CartItem =>
          typeof entry === "object" &&
          entry !== null &&
          typeof (entry as CartItem).quantity === "number" &&
          Number.isInteger((entry as CartItem).quantity) &&
          (entry as CartItem).quantity > 0 &&
          typeof (entry as CartItem).product === "object" &&
          (entry as CartItem).product !== null &&
          typeof (entry as CartItem).product.id === "number" &&
          Number.isFinite((entry as CartItem).product.id) &&
          typeof (entry as CartItem).product.price_cents === "number" &&
          Number.isFinite((entry as CartItem).product.price_cents)
      );
    } catch {
      return [];
    }
  });
  const [selectedPromotionId, setSelectedPromotionId] = useState<number | null>(null);
  const [voucherCode, setVoucherCode] = useState("");
  const [isCartOpen, setIsCartOpen] = useState(false);
  const [isAccountOpen, setIsAccountOpen] = useState(
    () => SHOP_ENABLED && Boolean(initialPasswordReset.token)
  );
  const [accountInitialView, setAccountInitialView] = useState<AccountAuthView | undefined>(() =>
    SHOP_ENABLED && initialPasswordReset.token ? "reset" : undefined
  );
  const [accountLookupOrderId, setAccountLookupOrderId] = useState<number | null>(null);
  const [pendingResetToken, setPendingResetToken] = useState<string | null>(
    () => initialPasswordReset.token
  );
  const returnedOrderIdRef = useRef<number | null>(null);
  const [customerAccountEmail, setCustomerAccountEmail] = useState(readStoredAccountEmail);
  const [isCustomerSignedIn, setIsCustomerSignedIn] = useState(() =>
    Boolean(getCustomerAuthToken())
  );
  const [customerAuthVersion, setCustomerAuthVersion] = useState(0);
  const cartRef = useRef(cart);
  const viewRef = useRef(view);
  useEffect(() => {
    cartRef.current = cart;
  }, [cart]);
  useEffect(() => {
    viewRef.current = view;
  }, [view]);
  const isInitialStorefrontFilter = useRef(true);
  const activeJobCategories = activeJobId
    ? JOB_LENSES.find((job) => job.id === activeJobId && job.approvedForProduction)?.departmentSlugs
    : undefined;
  const [initialFilterKey] = useState(() =>
    JSON.stringify({
      q: initialShopFilters.q,
      category: initialShopFilters.category,
      categories: initialShopFilters.jobId
        ? (JOB_LENSES.find(
            (job) => job.id === initialShopFilters.jobId && job.approvedForProduction
          )?.departmentSlugs ?? [])
        : [],
      minPriceCents: initialShopFilters.minPriceCents,
      maxPriceCents: initialShopFilters.maxPriceCents,
      sort: initialShopFilters.sort,
      inStockOnly: initialShopFilters.inStockOnly,
      onSaleOnly: initialShopFilters.onSaleOnly
    })
  );
  const lastFetchedFilterKeyRef = useRef(initialFilterKey);
  const pendingCategoryHintRef = useRef<string | null>(null);
  const [initialProductsMap] = useState(
    () => new Map(initialProductDirectory().map((product) => [product.id, product]))
  );
  const latestProductsById = useRef(initialProductsMap);
  const productReturnFocusRef = useRef<number | null>(null);
  const storefrontRequestGeneration = useRef(0);
  const hasStartedStorefrontFetchRef = useRef(false);
  const hasStartedOffersFetchRef = useRef(false);
  const [recentlyViewed, setRecentlyViewed] = useState<Product[]>(() => readRecentlyViewed());
  const [loadedProduct, setLoadedProduct] = useState<Product | null>(null);
  const [productNotFound, setProductNotFound] = useState(false);
  const [cartAnnouncement, setCartAnnouncement] = useState("");
  const cartCount = cart.reduce((sum, item) => sum + item.quantity, 0);
  const cartQuantitiesById = useMemo(
    () => new Map(cart.map((item) => [item.product.id, item.quantity])),
    [cart]
  );
  const { lang, t } = useI18n();
  const { notify, notifyError } = useNotifications();

  useEffect(() => {
    if (!SHOP_ENABLED || !initialPasswordReset.token) {
      return;
    }

    window.history.replaceState(
      window.history.state,
      "",
      `${window.location.pathname}${initialPasswordReset.search ? `?${initialPasswordReset.search}` : ""}${initialPasswordReset.hash ? `#${initialPasswordReset.hash}` : ""}`
    );
  }, [initialPasswordReset]);

  // A hosted gateway redirects the shopper back after showing its payment result. The signed
  // server-to-server webhook remains the source of truth, so do not promise success here.
  useEffect(() => {
    if (!SHOP_ENABLED) {
      return;
    }

    const paymentReturn = consumePaymentReturn(window.location.search);
    if (!paymentReturn.isPaymentReturn) {
      return;
    }

    let pendingPayment: { orderId: number } | null = null;
    try {
      pendingPayment = takePendingPayment(window.sessionStorage);
    } catch {
      // Storage may be unavailable in privacy-restricted browsers; the return remains safe.
    }

    if (pendingPayment) {
      returnedOrderIdRef.current = pendingPayment.orderId;
    }

    window.history.replaceState(
      window.history.state,
      "",
      `${window.location.pathname}${paymentReturn.search ? `?${paymentReturn.search}` : ""}${window.location.hash}`
    );
    notify({
      severity: "info",
      presentation: "banner",
      persistent: true,
      title: t("shop.paymentReturn.title"),
      message: pendingPayment
        ? t("shop.paymentReturn.messageOrder", { id: pendingPayment.orderId })
        : t("shop.paymentReturn.messageGeneric"),
      action: {
        label: t("shop.paymentReturn.viewOrders"),
        onAction: () => {
          if (
            viewRef.current !== "landing" &&
            viewRef.current !== "store" &&
            viewRef.current !== "product"
          ) {
            startTransition(() => {
              window.history.pushState({}, "", "/shop");
              setView("store");
              window.scrollTo({ behavior: "auto", left: 0, top: 0 });
            });
          }
          const orderId = pendingPayment?.orderId ?? returnedOrderIdRef.current;
          if (orderId != null) {
            setAccountLookupOrderId(orderId);
            setAccountInitialView("lookup");
          } else {
            setAccountInitialView(undefined);
          }
          setIsAccountOpen(true);
        }
      },
      scope: "payment-return",
      dedupeKey: "payment-return:verification"
    });
  }, [notify, t]);

  useEffect(() => {
    const activeProduct =
      view === "product" && productDetailId != null
        ? ((loadedProduct?.id === productDetailId ? loadedProduct : null) ??
          storefront?.products.find((product) => product.id === productDetailId) ??
          latestProductsById.current.get(productDetailId) ??
          null)
        : null;
    const categoryName = activeProduct
      ? (storefront?.categories.find((category) => category.slug === activeProduct.category_slug)
          ?.name ?? activeProduct.category_slug)
      : null;
    applyRouteSeo(
      buildRouteSeo({
        view,
        legalSlug,
        product: activeProduct,
        categoryName,
        lang,
        productNotFound: view === "product" && productNotFound
      })
    );
  }, [lang, legalSlug, loadedProduct, productDetailId, productNotFound, storefront, view]);

  useEffect(() => {
    try {
      window.localStorage.setItem(CART_STORAGE_KEY, JSON.stringify(cart));
    } catch {
      // Ignore quota/security storage failures in restricted browser modes.
    }
  }, [cart]);

  useEffect(() => {
    writeRecentlyViewed(recentlyViewed);
  }, [recentlyViewed]);

  const refreshPublicOffers = () => {
    hasStartedOffersFetchRef.current = true;
    void fetchPublicOffers()
      .then(setPublicOffers)
      .catch((error) => {
        hasStartedOffersFetchRef.current = false;
        notifyError(error, {
          operation: "load offers",
          scope: "offers",
          dedupeKey: "storefront:offers:error"
        });
      });
  };

  const ensureStorefrontLoaded = () => {
    if (!hasStartedStorefrontFetchRef.current) {
      hasStartedStorefrontFetchRef.current = true;
      const requestGeneration = ++storefrontRequestGeneration.current;
      const initialFilterKey = JSON.stringify({
        q: searchTerm,
        category: selectedCategory,
        categories: activeJobCategories ?? [],
        minPriceCents,
        maxPriceCents,
        sort: sortOption,
        inStockOnly,
        onSaleOnly
      });
      lastFetchedFilterKeyRef.current = initialFilterKey;
      void fetchStorefront({
        q: searchTerm,
        category: selectedCategory,
        categories: activeJobCategories,
        minPriceCents: minPriceCents ?? undefined,
        maxPriceCents: maxPriceCents ?? undefined,
        sort: sortOption,
        inStockOnly,
        onSaleOnly
      })
        .then(({ isFallback, payload }) => {
          if (storefrontRequestGeneration.current === requestGeneration) {
            payload.products.forEach((product) =>
              latestProductsById.current.set(product.id, product)
            );
            setCart((current) => reconcileCartStock(current, payload.products));
            setStorefront(payload);
            setIsStorefrontFallback(isFallback);
            if (pendingCategoryHintRef.current) {
              const matchedSlug = resolveCategoryHint(
                payload.categories,
                pendingCategoryHintRef.current
              );
              pendingCategoryHintRef.current = null;
              if (matchedSlug !== "all") {
                setSelectedCategory(matchedSlug);
              }
            }
          }
        })
        .catch((error) => {
          hasStartedStorefrontFetchRef.current = false;
          notifyError(error, {
            operation: "load storefront catalogue",
            scope: "storefront",
            dedupeKey: "storefront:catalogue:error"
          });
        });
    }
    if (!hasStartedOffersFetchRef.current) {
      refreshPublicOffers();
    }
  };

  const prefetchStorefront = () => {
    void preloadShopChrome();
    void preloadStorefrontView();
    if (view === "product") {
      void preloadProductDetailView();
    }
    ensureStorefrontLoaded();
  };

  const onEnsureStorefrontLoaded = useEffectEvent(() => {
    ensureStorefrontLoaded();
  });

  useEffect(() => {
    ensureRouteFonts(view === "landing" ? "landing" : "app");
  }, [view]);

  useEffect(() => {
    if (view === "store") {
      void preloadShopChrome();
      void preloadStorefrontView();
      onEnsureStorefrontLoaded();
    } else if (view === "product") {
      void preloadShopChrome();
      void preloadProductDetailView();
      onEnsureStorefrontLoaded();
    }
  }, [view]);

  // The API pages the catalogue; this appends the next page rather than replacing, so the
  // grid grows instead of jumping back to the first 60 results.
  const loadMoreProducts = async () => {
    if (!storefront || isLoadingMoreProducts) return;
    const generation = storefrontRequestGeneration.current;
    setIsLoadingMoreProducts(true);
    try {
      const { isFallback, payload } = await fetchStorefront({
        q: searchTerm,
        category: selectedCategory,
        categories: activeJobCategories,
        minPriceCents: minPriceCents ?? undefined,
        maxPriceCents: maxPriceCents ?? undefined,
        sort: sortOption,
        inStockOnly,
        onSaleOnly,
        offset: storefront.products.length
      });
      if (storefrontRequestGeneration.current !== generation) {
        return;
      }
      if (isFallback) {
        notify({
          severity: "error",
          title: "Connection unavailable",
          message: "Unable to load more products right now. Please try again.",
          scope: "storefront",
          dedupeKey: "storefront:load-more:offline"
        });
        return;
      }
      payload.products.forEach((product) => latestProductsById.current.set(product.id, product));
      setCart((current) => reconcileCartStock(current, payload.products));
      setStorefront((current) => {
        if (!current) return payload;
        const seen = new Set(current.products.map((product) => product.id));
        return {
          ...current,
          total_products: payload.total_products,
          products: [...current.products, ...payload.products.filter((p) => !seen.has(p.id))]
        };
      });
    } catch (error) {
      if (storefrontRequestGeneration.current !== generation) {
        return;
      }
      notifyError(error, {
        operation: "load more products",
        scope: "storefront",
        dedupeKey: "storefront:load-more:error"
      });
    } finally {
      setIsLoadingMoreProducts(false);
    }
  };

  const effectiveStorefrontFiltersOpen = view === "store" && isStorefrontFiltersOpen;
  const effectiveStorefrontRefetching = view === "store" && isStorefrontRefetching;

  useEffect(() => {
    if (isInitialStorefrontFilter.current) {
      isInitialStorefrontFilter.current = false;
      return;
    }

    if (view !== "store") {
      return;
    }

    const filterKey = JSON.stringify({
      q: searchTerm,
      category: selectedCategory,
      categories: activeJobCategories ?? [],
      minPriceCents,
      maxPriceCents,
      sort: sortOption,
      inStockOnly,
      onSaleOnly
    });

    if (!hasStartedStorefrontFetchRef.current || lastFetchedFilterKeyRef.current === filterKey) {
      setIsStorefrontRefetching(false);
      return;
    }

    let cancelled = false;
    const requestGeneration = ++storefrontRequestGeneration.current;

    const timeout = window.setTimeout(() => {
      setIsStorefrontRefetching(true);
      void fetchStorefront({
        q: searchTerm,
        category: selectedCategory,
        categories: activeJobCategories,
        minPriceCents: minPriceCents ?? undefined,
        maxPriceCents: maxPriceCents ?? undefined,
        sort: sortOption,
        inStockOnly,
        onSaleOnly
      })
        .then(({ isFallback, payload }) => {
          if (!cancelled && storefrontRequestGeneration.current === requestGeneration) {
            lastFetchedFilterKeyRef.current = filterKey;
            payload.products.forEach((product) =>
              latestProductsById.current.set(product.id, product)
            );
            setCart((current) => reconcileCartStock(current, payload.products));
            setStorefront(payload);
            setIsStorefrontFallback(isFallback);
            if (pendingCategoryHintRef.current) {
              const matchedSlug = resolveCategoryHint(
                payload.categories,
                pendingCategoryHintRef.current
              );
              pendingCategoryHintRef.current = null;
              if (matchedSlug !== selectedCategory) {
                setSelectedCategory(matchedSlug);
              }
            }
          }
        })
        .catch((error) => {
          if (!cancelled) {
            notifyError(error, {
              operation: "filter storefront catalogue",
              scope: "storefront",
              dedupeKey: "storefront:filter:error"
            });
          }
        })
        .finally(() => {
          if (storefrontRequestGeneration.current === requestGeneration) {
            setIsStorefrontRefetching(false);
          }
        });
    }, 300);

    return () => {
      cancelled = true;
      window.clearTimeout(timeout);
    };
  }, [
    activeJobCategories,
    inStockOnly,
    maxPriceCents,
    minPriceCents,
    notifyError,
    onSaleOnly,
    searchTerm,
    selectedCategory,
    sortOption,
    view
  ]);

  useEffect(() => {
    if (view !== "store") return;
    const nextSearch = buildShopFilterSearch(
      {
        q: searchTerm,
        category: selectedCategory,
        minPriceCents,
        maxPriceCents,
        sort: sortOption,
        inStockOnly,
        onSaleOnly,
        jobId: activeJobId
      },
      window.location.search
    );
    if (nextSearch !== window.location.search) {
      window.history.replaceState(
        window.history.state,
        "",
        `/shop${nextSearch}${window.location.hash}`
      );
    }
  }, [
    activeJobId,
    inStockOnly,
    maxPriceCents,
    minPriceCents,
    onSaleOnly,
    searchTerm,
    selectedCategory,
    sortOption,
    view
  ]);

  useEffect(() => {
    const onPopState = () => {
      const nextView = viewFromPath(window.location.pathname);
      const nextProductId = productIdFromPath(window.location.pathname);

      if (nextView === "store") {
        const urlFilters = parseShopFilterSearch(window.location.search);
        setSearchTerm(urlFilters.q);
        setSelectedCategory(urlFilters.category);
        setMinPriceCents(urlFilters.minPriceCents);
        setMaxPriceCents(urlFilters.maxPriceCents);
        setSortOption(urlFilters.sort);
        setInStockOnly(urlFilters.inStockOnly);
        setOnSaleOnly(urlFilters.onSaleOnly);
        setActiveJobId(urlFilters.jobId);
        if (productReturnFocusRef.current !== null) {
          setReturnFocusProductId(productReturnFocusRef.current);
        }
      } else if (nextView === "product") {
        const historyProductId = window.history.state?.storefrontReturnProductId;
        productReturnFocusRef.current =
          typeof historyProductId === "number" ? historyProductId : productReturnFocusRef.current;
      }

      setView(nextView);
      setProductDetailId(nextProductId);
      setLegalSlug(legalSlugFromPath(window.location.pathname));
    };

    window.addEventListener("popstate", onPopState);
    return () => window.removeEventListener("popstate", onPopState);
  }, []);

  const filteredProducts = storefront?.products ?? [];
  const isShowingFallbackStorefront = storefront != null && isStorefrontFallback;
  const effectiveActiveJobId = isShowingFallbackStorefront ? null : activeJobId;

  const openView = (
    nextView: Extract<View, "landing" | "store" | "admin">,
    storeFilterOverrides?: Partial<ShopFilterState>
  ) => {
    const resolvedView =
      (nextView === "store" && !SHOP_ENABLED) || (nextView === "admin" && !ADMIN_ENABLED)
        ? "landing"
        : nextView;
    startTransition(() => {
      const storeSearch =
        resolvedView === "store"
          ? buildShopFilterSearch({
              q: storeFilterOverrides?.q ?? searchTerm,
              category: storeFilterOverrides?.category ?? selectedCategory,
              minPriceCents:
                storeFilterOverrides && "minPriceCents" in storeFilterOverrides
                  ? (storeFilterOverrides.minPriceCents ?? null)
                  : minPriceCents,
              maxPriceCents:
                storeFilterOverrides && "maxPriceCents" in storeFilterOverrides
                  ? (storeFilterOverrides.maxPriceCents ?? null)
                  : maxPriceCents,
              sort: storeFilterOverrides?.sort ?? sortOption,
              inStockOnly: storeFilterOverrides?.inStockOnly ?? inStockOnly,
              onSaleOnly: storeFilterOverrides?.onSaleOnly ?? onSaleOnly,
              jobId:
                storeFilterOverrides && "jobId" in storeFilterOverrides
                  ? (storeFilterOverrides.jobId ?? null)
                  : activeJobId
            })
          : "";
      const adminSearch =
        resolvedView === "admin"
          ? buildAdminTabSearch(parseAdminTabSearch(window.location.search))
          : "";
      const nextPath =
        resolvedView === "admin"
          ? `/admin${adminSearch}`
          : resolvedView === "store"
            ? `/shop${storeSearch}`
            : "/";
      window.history.pushState({}, "", nextPath);
      setView(resolvedView);
      window.scrollTo({ behavior: "auto", left: 0, top: 0 });
    });
  };

  const openLegal = (slug: LegalSlug) => {
    startTransition(() => {
      window.history.pushState({}, "", `/${slug}`);
      setLegalSlug(slug);
      setView("legal");
      window.scrollTo({ behavior: "auto", left: 0, top: 0 });
    });
  };

  const openProductDetail = (productId: number) => {
    if (!SHOP_ENABLED) return;
    startTransition(() => {
      const state = {
        ekowayStorefrontProduct:
          view === "store" || Boolean(window.history.state?.ekowayStorefrontProduct),
        storefrontReturnProductId: productReturnFocusRef.current
      };
      if (view === "product" && window.history.state?.ekowayStorefrontProduct === true) {
        window.history.replaceState(state, "", `/shop/products/${productId}`);
      } else {
        window.history.pushState(state, "", `/shop/products/${productId}`);
      }
      setProductDetailId(productId);
      setView("product");
      window.scrollTo({ behavior: "auto", left: 0, top: 0 });
    });
  };

  useEffect(() => {
    const unsubscribeCustomerUnauthorized = subscribeCustomerUnauthorized(() => {
      setSupportAuthToken(null);
      setIsCustomerSignedIn(false);
      setCustomerAuthVersion((current) => current + 1);
    });

    return () => {
      unsubscribeCustomerUnauthorized();
    };
  }, []);

  const addToCart = (product: Product, quantity = 1) => {
    if (!PURCHASE_ENABLED) return;

    const currentProduct = latestProductsById.current.get(product.id) ?? product;
    if (Math.max(0, Math.floor(currentProduct.stock_quantity)) === 0) return;

    const { addedCount } = appendProductToCart(cartRef.current, currentProduct, quantity);
    setCart((current) => appendProductToCart(current, currentProduct, quantity).nextCart);
    const announcement =
      addedCount <= 0
        ? t("shop.cart.maxStock", { product: currentProduct.name })
        : t("shop.cart.added", { n: addedCount, product: currentProduct.name });
    setCartAnnouncement(announcement);
    notify({
      severity: addedCount <= 0 ? "info" : "success",
      title: addedCount <= 0 ? t("shop.cart.maxStockTitle") : t("shop.cart.addedTitle"),
      message: announcement,
      action: {
        label: t("shop.cartd.openAction"),
        onAction: () => {
          setAccountInitialView(undefined);
          setIsAccountOpen(false);
          setIsCartOpen(true);
        }
      },
      scope: "cart",
      dedupeKey: `cart:${addedCount <= 0 ? "max" : "add"}:${currentProduct.id}`
    });
  };

  const removeFromCart = (productId: number) => {
    setCart((current) => current.filter((item) => item.product.id !== productId));
  };

  const updateQuantity = (productId: number, quantity: number) => {
    setCart((current) =>
      setCartItemQuantity(current, productId, quantity, latestProductsById.current.get(productId))
    );
  };

  const clearCart = () => {
    setCart([]);
    setSelectedPromotionId(null);
    setVoucherCode("");
  };

  const grabPromotion = (promotionId: number) => {
    setSelectedPromotionId(promotionId);
    setAccountInitialView(undefined);
    setIsAccountOpen(false);
    setIsCartOpen(true);
  };

  const handleSyncProductInStorefront = (product: Product, mode: "create" | "update") => {
    latestProductsById.current.set(product.id, product);
    setStorefront((current) => syncProductInStorefront(current, product, mode));
    if (mode === "update") {
      setCart((current) => reconcileCartStock(current, [product]));
    }
  };

  const handleRemoveProductFromStorefront = (productId: number) => {
    setStorefront((current) => removeProductFromStorefront(current, productId));
    setCart((current) => current.filter((item) => item.product.id !== productId));
  };

  const handleUpsertStorefrontCategory = (category: Category) => {
    setStorefront((current) => upsertStorefrontCategory(current, category));
    setSelectedCategory(category.slug);
  };

  const handleReplaceStorefrontCategory = (category: Category) => {
    setStorefront((current) => replaceStorefrontCategory(current, category));
  };

  const handleRemoveStorefrontCategory = (slug: string) => {
    setStorefront((current) => removeStorefrontCategory(current, slug));
    setSelectedCategory((current) => (current === slug ? "all" : current));
  };

  const invalidateStorefrontAndOffers = (options?: {
    refreshOffers?: boolean;
    catalogProducts?: Product[];
  }) => {
    if (options?.catalogProducts) {
      const productsById = new Map(options.catalogProducts.map((product) => [product.id, product]));
      options.catalogProducts.forEach((product) => {
        latestProductsById.current.set(product.id, product);
      });
      setStorefront((current) =>
        current
          ? {
              ...current,
              products: current.products.map((product) => productsById.get(product.id) ?? product)
            }
          : current
      );
      setCart((current) => reconcileCartStock(current, options.catalogProducts!));
    }
    if (options?.refreshOffers ?? !options?.catalogProducts) {
      refreshPublicOffers();
    }
  };

  const submitCheckout = async (
    input: CreateOrderInput,
    turnstileToken: string | null
  ): Promise<PaymentCheckout> => {
    const checkout = await startPaymentCheckoutRequest(input, turnstileToken);
    const checkoutEmail = checkout.order.customer_email.trim().toLowerCase();

    setCustomerAccountEmail(checkoutEmail);
    rememberAccountEmail(checkoutEmail);

    return checkout;
  };

  const handleProductLoaded = (product: Product) => {
    latestProductsById.current.set(product.id, product);
    setProductNotFound(false);
    setLoadedProduct(product);
    setCart((current) => reconcileCartStock(current, [product]));
    setRecentlyViewed((current) => recordRecentlyViewed(current, product));
  };

  const handleCustomerAuthenticated = (email: string) => {
    const normalizedEmail = email.trim().toLowerCase();
    const authChanged = !isCustomerSignedIn || normalizedEmail !== customerAccountEmail;
    setCustomerAccountEmail(normalizedEmail);
    rememberAccountEmail(normalizedEmail);
    setIsCustomerSignedIn(true);
    if (authChanged) {
      setCustomerAuthVersion((current) => current + 1);
      refreshPublicOffers();
    }
  };

  const handleCustomerLoggedOut = () => {
    setSupportAuthToken(null);
    clearStoredAccountEmail();
    setCustomerAccountEmail("");
    setAccountLookupOrderId(null);
    try {
      takePendingPayment(window.sessionStorage);
    } catch {
      // Storage may be unavailable in restricted browsers; in-memory state is already cleared.
    }
    setIsCustomerSignedIn(false);
    setCustomerAuthVersion((current) => current + 1);
    refreshPublicOffers();
  };

  const resetDepartmentNavigationFilters = (targetSlug: string) => {
    setSearchTerm("");
    setMinPriceCents(null);
    setMaxPriceCents(null);
    setInStockOnly(false);
    setOnSaleOnly(false);
    setActiveJobId(null);
    setSelectedCategory(targetSlug);
  };

  const openShop = (categoryHint?: string) => {
    if (!SHOP_ENABLED) {
      openView("landing");
      return;
    }
    productReturnFocusRef.current = null;
    setReturnFocusProductId(null);
    let nextCategory = "all";
    if (categoryHint) {
      if (storefront) {
        pendingCategoryHintRef.current = null;
        nextCategory = resolveCategoryHint(storefront.categories, categoryHint);
      } else {
        pendingCategoryHintRef.current = categoryHint;
      }
    } else {
      pendingCategoryHintRef.current = null;
    }
    resetDepartmentNavigationFilters(nextCategory);
    openView("store", {
      q: "",
      category: nextCategory,
      minPriceCents: null,
      maxPriceCents: null,
      inStockOnly: false,
      onSaleOnly: false,
      jobId: null
    });
  };

  if (view === "forbidden") {
    return (
      <div className="app-shell status-shell">
        <StatusPage
          code="403"
          onGoHome={() => openView("landing")}
          onOpenLegal={openLegal}
          onPrefetchShop={SHOP_ENABLED ? prefetchStorefront : undefined}
          onShop={SHOP_ENABLED ? () => openShop() : undefined}
        />
      </div>
    );
  }

  if (view === "not-found" || (view === "admin" && !ADMIN_ENABLED)) {
    return (
      <div className="app-shell status-shell">
        <StatusPage
          code="404"
          onGoHome={() => openView("landing")}
          onOpenLegal={openLegal}
          onPrefetchShop={SHOP_ENABLED ? prefetchStorefront : undefined}
          onShop={SHOP_ENABLED ? () => openShop() : undefined}
        />
      </div>
    );
  }

  if (ADMIN_ENABLED && view === "admin") {
    return (
      <div className="app-shell admin-shell">
        <Suspense
          fallback={
            <main className="loading-shell admin-loading-shell">Loading admin console...</main>
          }
        >
          <AdminShell
            onOpenView={openView}
            onOpenShop={openShop}
            onSyncProductInStorefront={handleSyncProductInStorefront}
            onRemoveProductFromStorefront={handleRemoveProductFromStorefront}
            onUpsertStorefrontCategory={handleUpsertStorefrontCategory}
            onReplaceStorefrontCategory={handleReplaceStorefrontCategory}
            onRemoveStorefrontCategory={handleRemoveStorefrontCategory}
            onInvalidateStorefrontAndOffers={invalidateStorefrontAndOffers}
          />
        </Suspense>
      </div>
    );
  }

  const publicShellClassName =
    view === "legal"
      ? "app-shell legal-shell"
      : view === "landing"
        ? "app-shell landing-shell"
        : "app-shell storefront-app-shell";

  const showDrawers =
    SHOP_ENABLED && (view === "landing" || view === "store" || view === "product");

  return (
    <div className={publicShellClassName}>
      {view === "legal" && legalSlug ? (
        <Suspense fallback={<main className="loading-shell">{t("shop.loading")}</main>}>
          <LegalPage
            onBack={SHOP_ENABLED ? () => openShop() : undefined}
            onHome={() => openView("landing")}
            onOpenLegal={openLegal}
            onPrefetchShop={SHOP_ENABLED ? prefetchStorefront : undefined}
            slug={legalSlug}
          />
        </Suspense>
      ) : view === "landing" ? (
        <Suspense fallback={<main className="loading-shell">{t("shop.loading")}</main>}>
          <LandingView
            cartCount={cartCount}
            onOpenAccount={
              SHOP_ENABLED
                ? () => {
                    if (!hasStartedOffersFetchRef.current) refreshPublicOffers();
                    if (returnedOrderIdRef.current != null && accountLookupOrderId == null) {
                      setAccountLookupOrderId(returnedOrderIdRef.current);
                    }
                    setAccountInitialView(undefined);
                    setIsCartOpen(false);
                    setIsAccountOpen(true);
                  }
                : undefined
            }
            onOpenCart={
              SHOP_ENABLED
                ? () => {
                    if (!hasStartedOffersFetchRef.current) refreshPublicOffers();
                    setAccountInitialView(undefined);
                    setIsAccountOpen(false);
                    setIsCartOpen(true);
                  }
                : undefined
            }
            onOpenLegal={openLegal}
            onOpenShop={SHOP_ENABLED ? openShop : undefined}
            onPreloadAccount={SHOP_ENABLED ? () => void preloadAccountDrawer() : undefined}
            onPreloadCart={SHOP_ENABLED ? () => void preloadCartDrawer() : undefined}
            onPrefetchStorefront={SHOP_ENABLED ? prefetchStorefront : undefined}
          />
        </Suspense>
      ) : view === "store" && !storefront ? (
        <main className="loading-shell">{t("shop.loading")}</main>
      ) : (
        <div
          className={`storefront-shell${view === "product" ? " storefront-shell--product" : ""}`}
        >
          <div className="sr-only" aria-live="polite" role="status">
            {cartAnnouncement}
          </div>
          <Suspense fallback={null}>
            <ShopHeader
              cartCount={cartCount}
              categories={storefront?.categories ?? []}
              onChangeCategory={(slug) => {
                setActiveJobId(null);
                setSelectedCategory(slug);
                if (view !== "store") {
                  productReturnFocusRef.current = null;
                  setReturnFocusProductId(null);
                  openView("store", { category: slug, jobId: null });
                }
              }}
              onChangeSearch={setSearchTerm}
              onNavigateHome={() => openView("landing")}
              onOpenAccount={() => {
                if (returnedOrderIdRef.current != null && accountLookupOrderId == null) {
                  setAccountLookupOrderId(returnedOrderIdRef.current);
                }
                setAccountInitialView(undefined);
                setIsCartOpen(false);
                setIsAccountOpen(true);
              }}
              onOpenCart={() => {
                setAccountInitialView(undefined);
                setIsAccountOpen(false);
                setIsCartOpen(true);
              }}
              onPreloadAccount={() => void preloadAccountDrawer()}
              onPreloadCart={() => void preloadCartDrawer()}
              onSubmitSearch={() => {
                setActiveJobId(null);
                if (view !== "store") {
                  productReturnFocusRef.current = null;
                  setReturnFocusProductId(null);
                  openView("store", { jobId: null });
                }
              }}
              searchTerm={searchTerm}
              selectedCategory={
                view === "product" && productDetailId != null
                  ? ((loadedProduct?.id === productDetailId ? loadedProduct : null)
                      ?.category_slug ??
                    storefront?.products.find((product) => product.id === productDetailId)
                      ?.category_slug ??
                    selectedCategory)
                  : selectedCategory
              }
            />
          </Suspense>

          {view === "store" && storefront ? (
            <Suspense fallback={<main className="loading-shell">{t("shop.loading")}</main>}>
              <StorefrontView
                activeJobId={effectiveActiveJobId}
                cartQuantitiesById={cartQuantitiesById}
                filteredProducts={filteredProducts}
                isRefetching={effectiveStorefrontRefetching}
                isShowingFallbackData={isShowingFallbackStorefront}
                isLoadingMoreProducts={isLoadingMoreProducts}
                inStockOnly={inStockOnly}
                onSaleOnly={onSaleOnly}
                onChangeInStockOnly={setInStockOnly}
                onChangeOnSaleOnly={setOnSaleOnly}
                onFiltersOpenChange={setIsStorefrontFiltersOpen}
                onLoadMoreProducts={() => void loadMoreProducts()}
                totalProducts={storefront.total_products}
                maxPriceCents={maxPriceCents}
                minPriceCents={minPriceCents}
                onAddToCart={addToCart}
                onApplyVoucher={(code) =>
                  setVoucherCode((current) =>
                    current.trim().toUpperCase() === code.trim().toUpperCase() ? "" : code
                  )
                }
                onChangeCategory={(slug) => {
                  setActiveJobId(null);
                  setSelectedCategory(slug);
                }}
                onChangeMaxPrice={setMaxPriceCents}
                onChangeMinPrice={setMinPriceCents}
                onChangeSearch={setSearchTerm}
                onChangeSort={setSortOption}
                onGrabPromotion={(promotionId) =>
                  setSelectedPromotionId((current) =>
                    current === promotionId ? null : promotionId
                  )
                }
                onSelectJob={(jobId) => {
                  setActiveJobId(jobId);
                  setSelectedCategory("all");
                }}
                onReturnFocusComplete={() => {
                  productReturnFocusRef.current = null;
                  setReturnFocusProductId(null);
                }}
                onUpdateQuantity={updateQuantity}
                onViewProduct={(productId) => {
                  productReturnFocusRef.current = productId;
                  openProductDetail(productId);
                }}
                publicOffers={publicOffers}
                returnFocusProductId={returnFocusProductId}
                searchTerm={searchTerm}
                selectedCategory={selectedCategory}
                selectedPromotionId={selectedPromotionId}
                sortOption={sortOption}
                storefront={storefront}
                voucherCode={voucherCode}
              />
            </Suspense>
          ) : (
            <Suspense fallback={<main className="loading-shell">{t("shop.loading")}</main>}>
              <ProductDetailView
                activeJobName={
                  effectiveActiveJobId
                    ? (JOB_LENSES.find(
                        (job) => job.id === effectiveActiveJobId && job.approvedForProduction
                      )?.name ?? null)
                    : null
                }
                cartQuantitiesById={cartQuantitiesById}
                customerAuthVersion={customerAuthVersion}
                fallbackProduct={
                  isShowingFallbackStorefront && productDetailId != null
                    ? findInitialProductById(productDetailId)
                    : null
                }
                isCustomerSignedIn={isCustomerSignedIn}
                onAddToCart={addToCart}
                onBack={() => {
                  setReturnFocusProductId(productReturnFocusRef.current);
                  if (window.history.state?.ekowayStorefrontProduct === true) {
                    window.history.back();
                    return;
                  }
                  openView("store");
                }}
                onNotFoundChange={setProductNotFound}
                onOpenAccount={() => {
                  setIsCartOpen(false);
                  setAccountInitialView("login");
                  setIsAccountOpen(true);
                }}
                onOpenDepartment={(slug) => {
                  productReturnFocusRef.current = null;
                  setReturnFocusProductId(null);
                  resetDepartmentNavigationFilters(slug);
                  openView("store", {
                    q: "",
                    category: slug,
                    minPriceCents: null,
                    maxPriceCents: null,
                    inStockOnly: false,
                    onSaleOnly: false,
                    jobId: null
                  });
                }}
                onProductLoaded={handleProductLoaded}
                onUpdateQuantity={updateQuantity}
                onViewProduct={openProductDetail}
                productId={productDetailId}
                storefront={storefront}
              />
            </Suspense>
          )}

          <Suspense fallback={null}>
            <ShopFooter
              onNavigateHome={() => openView("landing")}
              onOpenCategory={(slug) => {
                productReturnFocusRef.current = null;
                setReturnFocusProductId(null);
                resetDepartmentNavigationFilters(slug);
                if (view !== "store") {
                  openView("store", {
                    q: "",
                    category: slug,
                    minPriceCents: null,
                    maxPriceCents: null,
                    inStockOnly: false,
                    onSaleOnly: false,
                    jobId: null
                  });
                }
              }}
              onOpenLegal={openLegal}
              storefront={storefront}
            />
          </Suspense>
        </div>
      )}

      {showDrawers && isCartOpen ? (
        <Suspense fallback={null}>
          <CartDrawer
            cart={cart}
            customerAccountEmail={customerAccountEmail}
            customerAuthVersion={customerAuthVersion}
            open={isCartOpen}
            onAddToCart={(product) => addToCart(product, 1)}
            onCheckout={submitCheckout}
            onClearRecentlyViewed={() => setRecentlyViewed([])}
            onClose={() => setIsCartOpen(false)}
            onCompleted={clearCart}
            onPromotionChange={setSelectedPromotionId}
            onRemoveFromCart={removeFromCart}
            onUpdateQuantity={updateQuantity}
            onViewProduct={(productId) => {
              setIsCartOpen(false);
              openProductDetail(productId);
            }}
            onVoucherCodeChange={setVoucherCode}
            publicOffers={publicOffers}
            recentlyViewed={recentlyViewed}
            selectedPromotionId={selectedPromotionId}
            voucherCode={voucherCode}
          />
        </Suspense>
      ) : null}
      {showDrawers && isAccountOpen ? (
        <Suspense fallback={null}>
          <AccountDrawer
            open={isAccountOpen}
            customerAccountEmail={customerAccountEmail}
            initialAuthView={accountInitialView}
            initialLookupOrderId={accountLookupOrderId}
            onApplyVoucher={(code) => {
              setVoucherCode(code);
              setAccountInitialView(undefined);
              setIsAccountOpen(false);
              setIsCartOpen(true);
            }}
            onAuthenticated={handleCustomerAuthenticated}
            onClose={() => {
              setAccountInitialView(undefined);
              setIsAccountOpen(false);
            }}
            onConsumeResetToken={() => setPendingResetToken(null)}
            onGrabPromotion={grabPromotion}
            onLoggedOut={handleCustomerLoggedOut}
            publicOffers={publicOffers}
            resetToken={pendingResetToken}
          />
        </Suspense>
      ) : null}
      {SHOP_ENABLED ? (
        <SupportChatEntry
          customerAuthVersion={customerAuthVersion}
          customerEmail={customerAccountEmail}
          isSuppressed={isCartOpen || isAccountOpen || effectiveStorefrontFiltersOpen}
        />
      ) : null}
    </div>
  );
}
