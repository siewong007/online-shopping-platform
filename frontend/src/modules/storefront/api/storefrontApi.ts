import { fallbackStorefront } from "../../../data/storefrontFallback";
import { fetchJsonResult } from "../../../shared/api/http";
import type { Product, StorefrontPayload, StorefrontQueryParams, StorefrontSort } from "../types";

function isValidPriceCents(value: number | undefined): value is number {
  return value !== undefined && Number.isFinite(value) && value >= 0;
}

function matchesQuery(product: Product, params: StorefrontQueryParams): boolean {
  const search = params.q?.trim().toLowerCase();
  if (search) {
    const haystack = `${product.name} ${product.description} ${product.badge}`.toLowerCase();
    if (!haystack.includes(search)) {
      return false;
    }
  }

  if (params.category && params.category !== "all" && product.category_slug !== params.category) {
    return false;
  }

  if (
    params.categories &&
    params.categories.length > 0 &&
    !params.categories.includes(product.category_slug)
  ) {
    return false;
  }

  if (isValidPriceCents(params.minPriceCents) && product.price_cents < params.minPriceCents) {
    return false;
  }

  if (isValidPriceCents(params.maxPriceCents) && product.price_cents > params.maxPriceCents) {
    return false;
  }

  if (params.inStockOnly !== false && product.stock_quantity <= 0) {
    return false;
  }

  if (params.onSaleOnly && !product.badge.toLowerCase().includes("sale")) {
    return false;
  }

  return true;
}

function sortProducts(products: Product[], sort?: StorefrontSort): Product[] {
  const sorted = [...products];

  switch (sort) {
    case "price_asc":
      return sorted.sort((a, b) => a.price_cents - b.price_cents);
    case "price_desc":
      return sorted.sort((a, b) => b.price_cents - a.price_cents);
    case "name":
      return sorted.sort((a, b) => a.name.localeCompare(b.name));
    default:
      return sorted;
  }
}

function buildQueryString(params?: StorefrontQueryParams): string {
  if (!params) {
    return "";
  }

  const search = new URLSearchParams();

  if (params.q?.trim()) {
    search.set("q", params.q.trim());
  }

  if (params.category && params.category !== "all") {
    search.set("category", params.category);
  }

  if (params.categories && params.categories.length > 0) {
    search.set("categories", params.categories.join(","));
  }

  if (isValidPriceCents(params.minPriceCents)) {
    search.set("min_price_cents", String(params.minPriceCents));
  }

  if (isValidPriceCents(params.maxPriceCents)) {
    search.set("max_price_cents", String(params.maxPriceCents));
  }

  if (params.sort) {
    search.set("sort", params.sort);
  }

  if (params.limit != null) {
    search.set("limit", String(params.limit));
  }

  if (params.offset != null) {
    search.set("offset", String(params.offset));
  }

  if (params.inStockOnly !== undefined) {
    search.set("in_stock_only", params.inStockOnly ? "true" : "false");
  }

  if (params.onSaleOnly) {
    search.set("on_sale_only", "true");
  }

  const query = search.toString();
  return query ? `?${query}` : "";
}

export type StorefrontResult = {
  /** True when the API was unreachable and `payload` is the offline fixture. */
  isFallback: boolean;
  payload: StorefrontPayload;
};

/** Offline/demo catalogue seed for component-local caches that must work before any API response arrives. */
export function initialProductDirectory(): Product[] {
  return fallbackStorefront.products;
}

export function findInitialProductById(productId: number): Product | null {
  return fallbackStorefront.products.find((product) => product.id === productId) ?? null;
}

export async function fetchStorefront(params?: StorefrontQueryParams): Promise<StorefrontResult> {
  const { data: payload, isFallback } = await fetchJsonResult(
    `/api/storefront${buildQueryString(params)}`,
    fallbackStorefront,
    "public"
  );

  if (!isFallback || !params) {
    return { isFallback, payload };
  }

  return {
    isFallback,
    payload: {
      ...payload,
      products: sortProducts(
        payload.products.filter((product) => matchesQuery(product, params)),
        params.sort
      )
    }
  };
}
