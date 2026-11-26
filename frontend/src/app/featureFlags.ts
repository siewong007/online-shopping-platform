export type RouteFeatureFlags = {
  shopEnabled: boolean;
  adminEnabled: boolean;
};

export const SHOP_ENABLED = import.meta.env.VITE_ENABLE_SHOP === "true";
export const ADMIN_ENABLED = import.meta.env.VITE_ENABLE_ADMIN === "true";

export const DEFAULT_ROUTE_FEATURE_FLAGS: RouteFeatureFlags = {
  shopEnabled: SHOP_ENABLED,
  adminEnabled: ADMIN_ENABLED
};
