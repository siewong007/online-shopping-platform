import type { AdminTab } from "./adminHelpers";
import { DEFAULT_ROUTE_FEATURE_FLAGS, type RouteFeatureFlags } from "./featureFlags";
import type { LegalSlug } from "../modules/legal/content";
import { JOB_LENSES, type JobLensId } from "../modules/storefront/jobLenses";
import type { StorefrontSort } from "../types";

export type { LegalSlug };

const VALID_ADMIN_TABS = new Set<AdminTab>([
  "overview",
  "fulfillment",
  "inventory",
  "team-log",
  "orders",
  "sales",
  "payments",
  "invoices",
  "catalog",
  "campaigns",
  "customers",
  "support",
  "settings",
  "permissions"
]);

export type View = "landing" | "store" | "product" | "admin" | "forbidden" | "not-found" | "legal";

export type ShopFilterState = {
  q: string;
  category: string;
  minPriceCents: number | null;
  maxPriceCents: number | null;
  sort: StorefrontSort;
  inStockOnly: boolean;
  onSaleOnly: boolean;
  jobId: JobLensId | null;
};

export const DEFAULT_SHOP_FILTER_STATE: ShopFilterState = {
  q: "",
  category: "all",
  minPriceCents: null,
  maxPriceCents: null,
  sort: "featured",
  inStockOnly: false,
  onSaleOnly: false,
  jobId: null
};

const VALID_SORTS = new Set<StorefrontSort>(["featured", "price_asc", "price_desc", "name"]);
const VALID_JOBS = new Set<JobLensId>(JOB_LENSES.map((job) => job.id));
const MANAGED_SHOP_QUERY_KEYS = [
  "q",
  "category",
  "min",
  "max",
  "sort",
  "in_stock",
  "sale",
  "job"
] as const;

function parsePriceParamCents(raw: string | null): number | null {
  if (!raw) return null;
  const parsed = Number(raw.trim());
  if (!Number.isFinite(parsed) || parsed < 0) return null;
  return Math.round(parsed * 100);
}

function formatPriceParamRm(cents: number): string {
  const rm = cents / 100;
  return Number.isInteger(rm) ? String(rm) : rm.toFixed(2).replace(/\.?0+$/, "");
}

function parseBoolParam(raw: string | null): boolean {
  if (!raw) return false;
  const normalized = raw.trim().toLowerCase();
  return normalized === "1" || normalized === "true";
}

export function parseShopFilterSearch(search: string): ShopFilterState {
  const params = new URLSearchParams(search);
  const rawCategory = params.get("category")?.trim() ?? "";
  const rawSort = params.get("sort")?.trim() as StorefrontSort | undefined;
  const rawJob = params.get("job")?.trim() as JobLensId | undefined;
  const minPriceCents = parsePriceParamCents(params.get("min"));
  const maxPriceCents = parsePriceParamCents(params.get("max"));

  return {
    q: params.get("q")?.trim() ?? "",
    category: rawCategory || "all",
    minPriceCents,
    maxPriceCents:
      minPriceCents !== null && maxPriceCents !== null && maxPriceCents < minPriceCents
        ? null
        : maxPriceCents,
    sort: rawSort && VALID_SORTS.has(rawSort) ? rawSort : "featured",
    inStockOnly: parseBoolParam(params.get("in_stock")),
    onSaleOnly: parseBoolParam(params.get("sale")),
    jobId: rawJob && VALID_JOBS.has(rawJob) ? rawJob : null
  };
}

export function buildShopFilterSearch(state: ShopFilterState, existingSearch = ""): string {
  const params = new URLSearchParams(existingSearch);
  for (const key of MANAGED_SHOP_QUERY_KEYS) {
    params.delete(key);
  }

  const trimmedQuery = state.q.trim();
  if (trimmedQuery) params.set("q", trimmedQuery);
  if (state.category && state.category !== "all") params.set("category", state.category);
  if (state.minPriceCents !== null && state.minPriceCents >= 0) {
    params.set("min", formatPriceParamRm(state.minPriceCents));
  }
  if (state.maxPriceCents !== null && state.maxPriceCents >= 0) {
    params.set("max", formatPriceParamRm(state.maxPriceCents));
  }
  if (state.sort && state.sort !== "featured" && VALID_SORTS.has(state.sort)) {
    params.set("sort", state.sort);
  }
  if (state.inStockOnly) params.set("in_stock", "1");
  if (state.onSaleOnly) params.set("sale", "1");
  if (state.jobId && VALID_JOBS.has(state.jobId)) params.set("job", state.jobId);

  const encoded = params.toString();
  return encoded ? `?${encoded}` : "";
}

export const LEGAL_ROUTES: Record<string, LegalSlug> = {
  "/privacy": "privacy",
  "/terms": "terms",
  "/returns": "returns",
  "/delivery": "delivery",
  "/contact": "contact"
};

function normalizePath(pathname: string): string {
  return pathname.length > 1 ? pathname.replace(/\/+$/, "") : pathname;
}

export function viewFromPath(
  pathname: string,
  flags: RouteFeatureFlags = DEFAULT_ROUTE_FEATURE_FLAGS
): View {
  const normalized = normalizePath(pathname);
  if (normalized === "/admin") return flags.adminEnabled ? "admin" : "not-found";
  if (productIdFromPath(normalized) !== null) return flags.shopEnabled ? "product" : "not-found";
  if (normalized === "/shop") return flags.shopEnabled ? "store" : "not-found";
  if (normalized === "/forbidden") return "forbidden";
  if (legalSlugFromPath(normalized) !== null) return "legal";
  if (normalized === "/") return "landing";
  return "not-found";
}

export function legalSlugFromPath(pathname: string): LegalSlug | null {
  return LEGAL_ROUTES[normalizePath(pathname)] ?? null;
}

export function productIdFromPath(pathname: string): number | null {
  const match = /^\/shop\/products\/(\d+)$/.exec(normalizePath(pathname));
  if (!match) return null;
  const id = Number(match[1]);
  return Number.isInteger(id) && id >= 1 && id <= 2_147_483_647 ? id : null;
}

export function parseAdminTabSearch(search: string): AdminTab {
  const params = new URLSearchParams(search);
  const rawTab = params.get("tab")?.trim() as AdminTab | undefined;
  return rawTab && VALID_ADMIN_TABS.has(rawTab) ? rawTab : "overview";
}

export function buildAdminTabSearch(tab: AdminTab, existingSearch = ""): string {
  const params = new URLSearchParams(existingSearch);
  params.delete("tab");
  if (tab !== "overview" && VALID_ADMIN_TABS.has(tab)) {
    params.set("tab", tab);
  }
  const encoded = params.toString();
  return encoded ? `?${encoded}` : "";
}

export function consumePasswordResetToken(
  search: string,
  hash = ""
): {
  token: string | null;
  search: string;
  hash: string;
} {
  const cleanSearch = search.startsWith("?") ? search.slice(1) : search;
  const cleanHash = hash.startsWith("#") ? hash.slice(1) : hash;

  const hashParams = new URLSearchParams(cleanHash);
  const hashToken = hashParams.get("reset_token")?.trim() ?? "";
  if (hashToken) {
    hashParams.delete("reset_token");
    const searchParams = new URLSearchParams(cleanSearch);
    searchParams.delete("reset_token");
    return {
      token: hashToken,
      search: searchParams.toString(),
      hash: hashParams.toString()
    };
  }

  const params = new URLSearchParams(cleanSearch);
  const rawToken = params.get("reset_token")?.trim() ?? "";
  if (!rawToken) {
    return { token: null, search: cleanSearch, hash: cleanHash };
  }
  params.delete("reset_token");
  return {
    token: rawToken,
    search: params.toString(),
    hash: cleanHash
  };
}
