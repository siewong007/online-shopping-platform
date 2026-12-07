import { lazy, Suspense, useEffect, useEffectEvent, useRef, useState } from "react";

import type {
  CreatePromotionInput,
  CreateVoucherInput,
  Promotion,
  UpdatePromotionInput,
  UpdateVoucherInput,
  Voucher
} from "../modules/offers/types";
import { ApiError, getAuthToken, setAuthToken, setOnUnauthorized } from "../shared/api/http";
import type { PagedResponse } from "../shared/api/pagination";
import { useNotifications } from "../shared/notifications";
import type {
  ActivityItem,
  AdminCatalogPayload,
  AdminDashboardPayload,
  AdminLoginInput,
  AdminLoginResponse,
  AdminMePayload,
  AdminResetPasswordInput,
  AdminUser,
  AuditEvent,
  AutoCountExportInput,
  Category,
  ChangeOwnPasswordInput,
  CreateAdminUserInput,
  CreateCategoryInput,
  CreateCustomerPortalProfileInput,
  CreateInvoiceFromOrderInput,
  CreateOrderInput,
  CreateOrderReturnInput,
  CreatePaymentInput,
  CreateProductInput,
  CreateRoleInput,
  CustomerPortalProfile,
  GatewayReconciliationResult,
  GatewayRefundResult,
  InspectOrderReturnInput,
  Invoice,
  Order,
  OrderReturn,
  Payment,
  PaymentStockException,
  PermissionsPayload,
  Product,
  RecordInvoicePaymentInput,
  RefundPaymentInput,
  ResolvePaymentStockExceptionInput,
  Role,
  RolePagePermission,
  SalesRecord,
  SalesSummaryPayload,
  SetAdminUserActiveInput,
  SystemSetting,
  UpdateAdminUserProfileInput,
  UpdateCategoryInput,
  UpdateCustomerPortalProfileInput,
  UpdateInvoiceBillingInput,
  UpdateOrderFulfillmentInput,
  UpdatePaymentInput,
  UpdateProductInput,
  UpdateProductStockInput,
  UpdateRoleInput,
  UpdateRolePagePermissionInput,
  UpdateSalesDetailsInput,
  UpdateSalesStatusInput,
  UpdateSystemSettingInput
} from "../types";

import {
  adminTabs,
  applyPermissionUpdate,
  canAccess,
  canAccessTab,
  permissionsFromAuth,
  type AdminAuthSnapshot,
  type AdminAuthState,
  type AdminTab
} from "./adminHelpers";
import { SHOP_ENABLED } from "./featureFlags";
import {
  buildAdminTabSearch,
  parseAdminTabSearch,
  type ShopFilterState,
  viewFromPath
} from "./routing";
import {
  appendUniqueByKey,
  auditEventToActivityItem,
  downloadBlob,
  fulfillmentLabel
} from "./utils";

async function createAdminApi() {
  const [
    adminUsers,
    audit,
    auth,
    catalog,
    customer,
    dashboard,
    invoices,
    offers,
    adminOrders,
    payments,
    permissions,
    sales,
    settings
  ] = await Promise.all([
    import("@/modules/admin_users/api/adminUsersApi"),
    import("@/modules/audit/api/auditApi"),
    import("@/modules/auth/api/authApi"),
    import("@/modules/catalog/api/catalogApi"),
    import("@/modules/customer/api/customerApi"),
    import("@/modules/dashboard/api/dashboardApi"),
    import("@/modules/invoices/api/invoiceApi"),
    import("@/modules/offers/api/offersApi"),
    import("@/modules/orders/api/adminOrderApi"),
    import("@/modules/payments/api/paymentApi"),
    import("@/modules/permissions/api/permissionsApi"),
    import("@/modules/sales/api/salesApi"),
    import("@/modules/settings/api/settingsApi")
  ]);

  return {
    ...adminUsers,
    ...audit,
    ...auth,
    ...catalog,
    ...customer,
    ...dashboard,
    ...invoices,
    ...offers,
    ...adminOrders,
    ...payments,
    ...permissions,
    ...sales,
    ...settings
  };
}

let adminApiPromise: ReturnType<typeof createAdminApi> | null = null;
function loadAdminApi() {
  adminApiPromise ??= createAdminApi();
  return adminApiPromise;
}

const preloadAdminView = () => import("../modules/dashboard/AdminView");
const AdminView = lazy(() => preloadAdminView().then((m) => ({ default: m.AdminView })));
const AdminLoginScreen = lazy(() =>
  import("../modules/auth/components/AdminLoginScreen").then((m) => ({
    default: m.AdminLoginScreen
  }))
);

type AdminDomain =
  | "overview"
  | "orders"
  | "payments"
  | "invoices"
  | "catalog"
  | "sales"
  | "campaigns"
  | "customers"
  | "settings"
  | "permissions";

const ADMIN_TAB_DOMAINS: Record<AdminTab, readonly AdminDomain[]> = {
  overview: ["overview", "orders", "payments"],
  inventory: ["catalog"],
  fulfillment: ["orders", "catalog"],
  campaigns: ["campaigns"],
  catalog: ["catalog"],
  customers: ["customers", "orders"],
  support: [],
  orders: ["orders", "catalog"],
  payments: ["payments", "orders"],
  sales: ["sales"],
  invoices: ["invoices", "orders", "settings"],
  settings: ["settings"],
  permissions: ["permissions"],
  "team-log": ["overview"]
};

const EMPTY_ADMIN_DASHBOARD: AdminDashboardPayload = {
  metrics: [],
  live_metrics: {
    revenue_today_cents: 0,
    revenue_yesterday_cents: 0,
    orders_awaiting_fulfillment: 0,
    low_stock_sku_count: 0,
    unpaid_invoice_count: 0,
    unpaid_invoice_amount_cents: 0
  },
  inventory: [],
  fulfillment: [],
  campaigns: [],
  activity: []
};

const EMPTY_ADMIN_CATALOG: AdminCatalogPayload = {
  categories: [],
  products: []
};

const EMPTY_SALES_SUMMARY: SalesSummaryPayload = {
  total_revenue_cents: 0,
  order_count: 0,
  by_status: [],
  by_channel: []
};

type AdminShellProps = {
  onOpenView: (
    nextView: "landing" | "store" | "admin",
    storeFilterOverrides?: Partial<ShopFilterState>
  ) => void;
  onOpenShop: (categoryHint?: string) => void;
  onSyncProductInStorefront: (product: Product, mode: "create" | "update") => void;
  onRemoveProductFromStorefront: (productId: number) => void;
  onUpsertStorefrontCategory: (category: Category) => void;
  onReplaceStorefrontCategory: (category: Category) => void;
  onRemoveStorefrontCategory: (slug: string) => void;
  onInvalidateStorefrontAndOffers: (options?: {
    refreshOffers?: boolean;
    catalogProducts?: Product[];
  }) => void;
};

/**
 * Lazy-loaded admin shell that isolates admin authentication, session lifecycle,
 * domain data loading, and mutation handlers from the public storefront bundle.
 */
export function AdminShell({
  onOpenView,
  onOpenShop,
  onSyncProductInStorefront,
  onRemoveProductFromStorefront,
  onUpsertStorefrontCategory,
  onReplaceStorefrontCategory,
  onRemoveStorefrontCategory,
  onInvalidateStorefrontAndOffers
}: AdminShellProps) {
  const [dashboard, setDashboard] = useState<AdminDashboardPayload | null>(null);
  const [promotions, setPromotions] = useState<Promotion[]>([]);
  const [vouchers, setVouchers] = useState<Voucher[]>([]);
  const [isChangePasswordOpen, setIsChangePasswordOpen] = useState(false);
  const [adminTab, setAdminTab] = useState<AdminTab>(() =>
    parseAdminTabSearch(window.location.search)
  );
  const [ordersSearchQuery, setOrdersSearchQuery] = useState("");
  const [salesSearchQuery, setSalesSearchQuery] = useState("");
  const [invoicesSearchQuery, setInvoicesSearchQuery] = useState("");
  const [customerProfilesSearchQuery, setCustomerProfilesSearchQuery] = useState("");
  const [activityFeed, setActivityFeed] = useState<ActivityItem[]>([]);
  const [oldestAuditEventId, setOldestAuditEventId] = useState<number | null>(null);
  const [hasMoreActivity, setHasMoreActivity] = useState(false);
  const [isLoadingMoreActivity, setIsLoadingMoreActivity] = useState(false);
  const [orders, setOrders] = useState<Order[]>([]);
  const [operationalOrders, setOperationalOrders] = useState<Order[]>([]);
  const [ordersNextCursor, setOrdersNextCursor] = useState<number | null>(null);
  const [isLoadingMoreOrders, setIsLoadingMoreOrders] = useState(false);
  const [orderReturns, setOrderReturns] = useState<OrderReturn[]>([]);
  const [payments, setPayments] = useState<Payment[]>([]);
  const [stockExceptions, setStockExceptions] = useState<PaymentStockException[]>([]);
  const [sales, setSales] = useState<SalesRecord[]>([]);
  const [salesNextCursor, setSalesNextCursor] = useState<number | null>(null);
  const [isLoadingMoreSales, setIsLoadingMoreSales] = useState(false);
  const [salesSummary, setSalesSummary] = useState<SalesSummaryPayload | null>(null);
  const [invoices, setInvoices] = useState<Invoice[]>([]);
  const [operationalInvoices, setOperationalInvoices] = useState<Invoice[]>([]);
  const [invoicesNextCursor, setInvoicesNextCursor] = useState<number | null>(null);
  const [isLoadingMoreInvoices, setIsLoadingMoreInvoices] = useState(false);
  const [systemSettings, setSystemSettings] = useState<SystemSetting[]>([]);
  const [customerProfiles, setCustomerProfiles] = useState<CustomerPortalProfile[]>([]);
  const [customerProfilesNextCursor, setCustomerProfilesNextCursor] = useState<number | null>(null);
  const [isLoadingMoreCustomerProfiles, setIsLoadingMoreCustomerProfiles] = useState(false);
  const [permissions, setPermissions] = useState<PermissionsPayload | null>(null);
  const [activeRoleId, setActiveRoleId] = useState<number | null>(null);
  const [adminMfaChallengeToken, setAdminMfaChallengeToken] = useState<string | null>(null);
  const [adminAuth, setAdminAuth] = useState<AdminAuthState>(() =>
    getAuthToken() ? "checking" : "unauthenticated"
  );
  const [currentAdmin, setCurrentAdmin] = useState<AdminMePayload | null>(null);
  const [adminCatalog, setAdminCatalog] = useState<AdminCatalogPayload>(EMPTY_ADMIN_CATALOG);
  const [adminUsers, setAdminUsers] = useState<AdminUser[]>([]);
  const loadedAdminDomainsRef = useRef<Set<AdminDomain>>(new Set());
  const loadingAdminDomainsRef = useRef<Set<AdminDomain>>(new Set());
  const adminSessionGenerationRef = useRef(0);
  const adminAuthRef = useRef(adminAuth);
  const permissionsRef = useRef(permissions);
  const activeRoleIdRef = useRef(activeRoleId);
  useEffect(() => {
    adminAuthRef.current = adminAuth;
    permissionsRef.current = permissions;
    activeRoleIdRef.current = activeRoleId;
  }, [activeRoleId, adminAuth, permissions]);

  const { notifyError } = useNotifications();

  useEffect(() => {
    if (viewFromPath(window.location.pathname) !== "admin") return;
    const nextSearch = buildAdminTabSearch(adminTab, window.location.search);
    if (nextSearch !== window.location.search) {
      window.history.replaceState(
        window.history.state,
        "",
        `/admin${nextSearch}${window.location.hash}`
      );
    }
  }, [adminTab]);

  useEffect(() => {
    const onPopState = () => {
      if (viewFromPath(window.location.pathname) !== "admin") {
        return;
      }
      let nextTab = parseAdminTabSearch(window.location.search);
      if (adminAuthRef.current === "authenticated" && permissionsRef.current) {
        const targetConfig = adminTabs.find((item) => item.tab === nextTab);
        if (
          !targetConfig ||
          !canAccessTab(permissionsRef.current, activeRoleIdRef.current, targetConfig, "read")
        ) {
          nextTab =
            adminTabs.find((item) =>
              canAccessTab(permissionsRef.current, activeRoleIdRef.current, item, "read")
            )?.tab ?? nextTab;
        }
      }
      setAdminTab(nextTab);
    };

    window.addEventListener("popstate", onPopState);
    return () => window.removeEventListener("popstate", onPopState);
  }, []);

  const selectAdminTab = (nextTab: AdminTab) => {
    if (adminAuth === "authenticated" && permissions) {
      const targetConfig = adminTabs.find((item) => item.tab === nextTab);
      if (!targetConfig || !canAccessTab(permissions, activeRoleId, targetConfig, "read")) {
        return;
      }
    }
    setAdminTab(nextTab);
  };

  const applyAdminData = ({
    adminUsersData,
    auditEventsData,
    auditPageSize,
    catalogData,
    dashboardData,
    invoicesData,
    operationalInvoicesData,
    ordersData,
    operationalOrdersData,
    orderReturnsData,
    paymentsData,
    stockExceptionsData,
    permissionsData,
    promotionsData,
    salesData,
    salesSummaryData,
    systemSettingsData,
    customerProfileData,
    vouchersData
  }: {
    adminUsersData: AdminUser[];
    auditEventsData: AuditEvent[];
    auditPageSize: number;
    catalogData: AdminCatalogPayload;
    dashboardData: AdminDashboardPayload;
    invoicesData: PagedResponse<Invoice>;
    operationalInvoicesData?: Invoice[];
    ordersData: PagedResponse<Order>;
    operationalOrdersData?: Order[];
    orderReturnsData?: OrderReturn[];
    paymentsData: Payment[];
    stockExceptionsData?: PaymentStockException[];
    permissionsData: PermissionsPayload;
    promotionsData: Promotion[];
    salesData: PagedResponse<SalesRecord>;
    salesSummaryData: SalesSummaryPayload;
    systemSettingsData: SystemSetting[];
    customerProfileData: PagedResponse<CustomerPortalProfile>;
    vouchersData: Voucher[];
  }) => {
    setAdminUsers(adminUsersData);
    setAdminCatalog(catalogData);
    setDashboard(dashboardData);
    setPromotions(promotionsData);
    setVouchers(vouchersData);
    setActivityFeed(auditEventsData.map(auditEventToActivityItem));
    setOldestAuditEventId(
      auditEventsData.length > 0 ? auditEventsData[auditEventsData.length - 1].id : null
    );
    setHasMoreActivity(auditEventsData.length >= auditPageSize);
    setOrders(ordersData.items);
    setOrdersNextCursor(ordersData.next_cursor);
    setOperationalOrders(operationalOrdersData ?? ordersData.items);
    setOrderReturns(orderReturnsData ?? []);
    setPayments(paymentsData);
    setStockExceptions(stockExceptionsData ?? []);
    setSales(salesData.items);
    setSalesNextCursor(salesData.next_cursor);
    setSalesSummary(salesSummaryData);
    setInvoices(invoicesData.items);
    setInvoicesNextCursor(invoicesData.next_cursor);
    setOperationalInvoices(operationalInvoicesData ?? invoicesData.items);
    setSystemSettings(systemSettingsData);
    setCustomerProfiles(customerProfileData.items);
    setCustomerProfilesNextCursor(customerProfileData.next_cursor);
    setPermissions(permissionsData);
  };

  const loadAdminDomains = async (
    requestedDomains: readonly AdminDomain[],
    authOverride?: AdminAuthSnapshot,
    options?: { force?: boolean; preserveSearchQueries?: boolean }
  ) => {
    const authSnapshot: AdminAuthSnapshot | null =
      authOverride ??
      (currentAdmin && permissions
        ? {
            user: currentAdmin.user,
            role: currentAdmin.role,
            pages: currentAdmin.pages,
            permissions: currentAdmin.permissions
          }
        : null);
    if (!authSnapshot) {
      return;
    }

    const force = Boolean(options?.force);
    const pending = requestedDomains.filter(
      (domain) =>
        (force || !loadedAdminDomainsRef.current.has(domain)) &&
        !loadingAdminDomainsRef.current.has(domain)
    );
    if (pending.length === 0) {
      return;
    }

    const sessionGeneration = adminSessionGenerationRef.current;
    const adminApi = await loadAdminApi();
    if (adminSessionGenerationRef.current !== sessionGeneration) {
      return;
    }
    const effectivePermissions = authOverride
      ? permissionsFromAuth(authOverride)
      : (permissions ?? permissionsFromAuth(authSnapshot));
    const roleId = authSnapshot.role.id;
    const preserveSearch = Boolean(options?.preserveSearchQueries);

    const activeOrdersQuery = preserveSearch ? ordersSearchQuery.trim() || undefined : undefined;
    const activeSalesQuery = preserveSearch ? salesSearchQuery.trim() || undefined : undefined;
    const activeInvoicesQuery = preserveSearch
      ? invoicesSearchQuery.trim() || undefined
      : undefined;
    const activeCustomersQuery = preserveSearch
      ? customerProfilesSearchQuery.trim() || undefined
      : undefined;

    pending.forEach((domain) => loadingAdminDomainsRef.current.add(domain));
    try {
      await Promise.all(
        pending.map(async (domain) => {
          try {
            switch (domain) {
              case "overview": {
                if (!canAccess(effectivePermissions, roleId, "admin-overview", "read")) {
                  if (adminSessionGenerationRef.current !== sessionGeneration) return;
                  setDashboard(EMPTY_ADMIN_DASHBOARD);
                  setActivityFeed([]);
                  setOldestAuditEventId(null);
                  setHasMoreActivity(false);
                  break;
                }
                const canReadAuditEvents = canAccess(
                  effectivePermissions,
                  roleId,
                  "admin-permissions",
                  "read"
                );
                const [dashboardData, auditEventsData] = await Promise.all([
                  adminApi.fetchAdminDashboard(),
                  canReadAuditEvents ? adminApi.fetchAuditEvents() : Promise.resolve([])
                ]);
                if (adminSessionGenerationRef.current !== sessionGeneration) return;
                setDashboard(dashboardData);
                setActivityFeed(auditEventsData.map(auditEventToActivityItem));
                setOldestAuditEventId(
                  auditEventsData.length > 0 ? auditEventsData[auditEventsData.length - 1].id : null
                );
                setHasMoreActivity(auditEventsData.length >= adminApi.AUDIT_EVENTS_PAGE_SIZE);
                break;
              }
              case "catalog": {
                const canReadCatalog =
                  canAccess(effectivePermissions, roleId, "admin-catalog", "read") ||
                  canAccess(effectivePermissions, roleId, "admin-inventory", "read") ||
                  canAccess(effectivePermissions, roleId, "admin-orders", "create") ||
                  canAccess(effectivePermissions, roleId, "admin-orders", "update");
                if (!canReadCatalog) {
                  if (adminSessionGenerationRef.current !== sessionGeneration) return;
                  setAdminCatalog(EMPTY_ADMIN_CATALOG);
                  break;
                }
                const catalogData = await adminApi.fetchAdminCatalog();
                if (adminSessionGenerationRef.current !== sessionGeneration) return;
                setAdminCatalog(catalogData);
                break;
              }
              case "orders": {
                const canReadOrders =
                  canAccess(effectivePermissions, roleId, "admin-orders", "read") ||
                  canAccess(effectivePermissions, roleId, "admin-fulfillment", "read") ||
                  canAccess(effectivePermissions, roleId, "admin-invoices", "create") ||
                  canAccess(effectivePermissions, roleId, "admin-payments", "create");
                if (!canReadOrders) {
                  if (adminSessionGenerationRef.current !== sessionGeneration) return;
                  setOrders([]);
                  setOrdersNextCursor(null);
                  setOperationalOrders([]);
                  if (!canAccess(effectivePermissions, roleId, "admin-inventory", "read")) {
                    setOrderReturns([]);
                  }
                  break;
                }
                const canReadReturns =
                  canAccess(effectivePermissions, roleId, "admin-orders", "read") ||
                  canAccess(effectivePermissions, roleId, "admin-fulfillment", "read") ||
                  canAccess(effectivePermissions, roleId, "admin-inventory", "read");
                const [ordersData, operationalOrdersPage, returnsData] = await Promise.all([
                  adminApi.fetchOrders({ q: activeOrdersQuery }),
                  activeOrdersQuery ? adminApi.fetchOrders() : Promise.resolve(null),
                  canReadReturns ? adminApi.fetchOrderReturns() : Promise.resolve([])
                ]);
                if (adminSessionGenerationRef.current !== sessionGeneration) return;
                setOrders(ordersData.items);
                setOrdersNextCursor(ordersData.next_cursor);
                setOperationalOrders(operationalOrdersPage?.items ?? ordersData.items);
                setOrderReturns(returnsData);
                break;
              }
              case "payments": {
                if (!canAccess(effectivePermissions, roleId, "admin-payments", "read")) {
                  if (adminSessionGenerationRef.current !== sessionGeneration) return;
                  setPayments([]);
                  setStockExceptions([]);
                  break;
                }
                const [paymentsData, exceptionsData] = await Promise.all([
                  adminApi.fetchPayments(),
                  adminApi.fetchPaymentStockExceptions()
                ]);
                if (adminSessionGenerationRef.current !== sessionGeneration) return;
                setPayments(paymentsData);
                setStockExceptions(exceptionsData);
                break;
              }
              case "sales": {
                if (!canAccess(effectivePermissions, roleId, "admin-sales", "read")) {
                  if (adminSessionGenerationRef.current !== sessionGeneration) return;
                  setSales([]);
                  setSalesNextCursor(null);
                  setSalesSummary(EMPTY_SALES_SUMMARY);
                  break;
                }
                const [salesData, salesSummaryData] = await Promise.all([
                  adminApi.fetchSales({ q: activeSalesQuery }),
                  adminApi.fetchSalesSummary()
                ]);
                if (adminSessionGenerationRef.current !== sessionGeneration) return;
                setSales(salesData.items);
                setSalesNextCursor(salesData.next_cursor);
                setSalesSummary(salesSummaryData);
                break;
              }
              case "invoices": {
                if (!canAccess(effectivePermissions, roleId, "admin-invoices", "read")) {
                  if (adminSessionGenerationRef.current !== sessionGeneration) return;
                  setInvoices([]);
                  setInvoicesNextCursor(null);
                  setOperationalInvoices([]);
                  break;
                }
                const [invoicesData, operationalInvoicesPage] = await Promise.all([
                  adminApi.fetchInvoices({ q: activeInvoicesQuery }),
                  activeInvoicesQuery ? adminApi.fetchInvoices() : Promise.resolve(null)
                ]);
                if (adminSessionGenerationRef.current !== sessionGeneration) return;
                setInvoices(invoicesData.items);
                setInvoicesNextCursor(invoicesData.next_cursor);
                setOperationalInvoices(operationalInvoicesPage?.items ?? invoicesData.items);
                break;
              }
              case "campaigns": {
                if (!canAccess(effectivePermissions, roleId, "admin-campaigns", "read")) {
                  if (adminSessionGenerationRef.current !== sessionGeneration) return;
                  setPromotions([]);
                  setVouchers([]);
                  break;
                }
                const [promotionsData, vouchersData] = await Promise.all([
                  adminApi.fetchPromotions(),
                  adminApi.fetchVouchers()
                ]);
                if (adminSessionGenerationRef.current !== sessionGeneration) return;
                setPromotions(promotionsData);
                setVouchers(vouchersData);
                break;
              }
              case "customers": {
                if (!canAccess(effectivePermissions, roleId, "admin-customers", "read")) {
                  if (adminSessionGenerationRef.current !== sessionGeneration) return;
                  setCustomerProfiles([]);
                  setCustomerProfilesNextCursor(null);
                  break;
                }
                const customerProfileData = await adminApi.fetchCustomerPortalProfiles({
                  q: activeCustomersQuery
                });
                if (adminSessionGenerationRef.current !== sessionGeneration) return;
                setCustomerProfiles(customerProfileData.items);
                setCustomerProfilesNextCursor(customerProfileData.next_cursor);
                break;
              }
              case "settings": {
                const canReadSettings =
                  canAccess(effectivePermissions, roleId, "admin-settings", "read") ||
                  canAccess(effectivePermissions, roleId, "admin-invoices", "read");
                if (!canReadSettings) {
                  if (adminSessionGenerationRef.current !== sessionGeneration) return;
                  setSystemSettings([]);
                  break;
                }
                const systemSettingsData = await adminApi.fetchSystemSettings();
                if (adminSessionGenerationRef.current !== sessionGeneration) return;
                setSystemSettings(systemSettingsData);
                break;
              }
              case "permissions": {
                if (!canAccess(effectivePermissions, roleId, "admin-permissions", "read")) {
                  if (adminSessionGenerationRef.current !== sessionGeneration) return;
                  setAdminUsers([]);
                  setPermissions(effectivePermissions);
                  break;
                }
                const [adminUsersData, permissionsData] = await Promise.all([
                  adminApi.fetchAdminUsers(),
                  adminApi.fetchPermissions()
                ]);
                if (adminSessionGenerationRef.current !== sessionGeneration) return;
                setAdminUsers(adminUsersData);
                setPermissions(permissionsData);
                break;
              }
            }
            if (adminSessionGenerationRef.current === sessionGeneration) {
              loadedAdminDomainsRef.current.add(domain);
            }
          } finally {
            loadingAdminDomainsRef.current.delete(domain);
          }
        })
      );
    } finally {
      pending.forEach((domain) => loadingAdminDomainsRef.current.delete(domain));
    }
  };

  const loadAdminData = async (
    auth: AdminAuthSnapshot,
    options?: { preserveSearchQueries?: boolean }
  ) => {
    const ownPermissions = permissionsFromAuth(auth);
    const roleId = auth.role.id;
    let resolvedTab = adminTab;
    const currentTabConfig = adminTabs.find((item) => item.tab === adminTab);
    if (!currentTabConfig || !canAccessTab(ownPermissions, roleId, currentTabConfig, "read")) {
      const nextTab = adminTabs.find((item) => canAccessTab(ownPermissions, roleId, item, "read"));
      if (nextTab) {
        resolvedTab = nextTab.tab;
      }
    }

    setCurrentAdmin({
      user: auth.user,
      role: auth.role,
      pages: auth.pages,
      permissions: auth.permissions
    });
    setPermissions(ownPermissions);
    setActiveRoleId(roleId);
    if (resolvedTab !== adminTab) {
      setAdminTab(resolvedTab);
    }

    const preserveSearch = Boolean(options?.preserveSearchQueries);
    if (!preserveSearch) {
      lastSearchedOrdersRef.current = "";
      lastSearchedSalesRef.current = "";
      lastSearchedInvoicesRef.current = "";
      lastSearchedCustomersRef.current = "";
    }

    if (!dashboard) {
      setDashboard(EMPTY_ADMIN_DASHBOARD);
    }
    if (!salesSummary) {
      setSalesSummary(EMPTY_SALES_SUMMARY);
    }

    const targetDomains =
      preserveSearch && loadedAdminDomainsRef.current.size > 0
        ? Array.from(
            new Set<AdminDomain>([
              ...loadedAdminDomainsRef.current,
              ...ADMIN_TAB_DOMAINS[resolvedTab]
            ])
          )
        : ADMIN_TAB_DOMAINS[resolvedTab];

    await loadAdminDomains(targetDomains, auth, {
      force: true,
      preserveSearchQueries: preserveSearch
    });
  };

  const loadDemoAdminData = async () => {
    const sessionGeneration = ++adminSessionGenerationRef.current;
    const adminApi = await loadAdminApi();
    if (adminSessionGenerationRef.current !== sessionGeneration) return;
    const [
      adminUsersData,
      auditEventsData,
      catalogData,
      dashboardData,
      ordersData,
      orderReturnsData,
      paymentsData,
      stockExceptionsData,
      promotionsData,
      salesData,
      salesSummaryData,
      invoicesData,
      systemSettingsData,
      customerProfileData,
      vouchersData,
      permissionsData
    ] = await Promise.all([
      adminApi.fetchAdminUsers(),
      adminApi.fetchAuditEvents(),
      adminApi.fetchAdminCatalog(),
      adminApi.fetchAdminDashboard(),
      adminApi.fetchOrders(),
      adminApi.fetchOrderReturns(),
      adminApi.fetchPayments(),
      adminApi.fetchPaymentStockExceptions(),
      adminApi.fetchPromotions(),
      adminApi.fetchSales(),
      adminApi.fetchSalesSummary(),
      adminApi.fetchInvoices(),
      adminApi.fetchSystemSettings(),
      adminApi.fetchCustomerPortalProfiles(),
      adminApi.fetchVouchers(),
      adminApi.fetchPermissions()
    ]);

    setCurrentAdmin(null);
    setActiveRoleId(null);
    if (adminSessionGenerationRef.current !== sessionGeneration) return;
    applyAdminData({
      adminUsersData,
      auditEventsData,
      auditPageSize: adminApi.AUDIT_EVENTS_PAGE_SIZE,
      catalogData,
      dashboardData,
      ordersData,
      orderReturnsData,
      paymentsData,
      stockExceptionsData,
      promotionsData,
      salesData,
      salesSummaryData,
      invoicesData,
      systemSettingsData,
      customerProfileData,
      vouchersData,
      permissionsData
    });
  };

  const loadMoreOrders = async () => {
    if (ordersNextCursor === null || isLoadingMoreOrders) {
      return;
    }

    setIsLoadingMoreOrders(true);
    try {
      const { fetchOrders } = await loadAdminApi();
      const activeQuery = ordersSearchQuery.trim();
      const page = await fetchOrders({
        before: ordersNextCursor,
        q: activeQuery || undefined
      });
      setOrders((current) => appendUniqueByKey(current, page.items, (order) => order.id));
      if (!activeQuery) {
        setOperationalOrders((current) =>
          appendUniqueByKey(current, page.items, (order) => order.id)
        );
      }
      setOrdersNextCursor(page.next_cursor);
    } catch (error) {
      notifyError(error, {
        operation: "load more orders",
        scope: "admin",
        dedupeKey: "admin:orders:more:error"
      });
    } finally {
      setIsLoadingMoreOrders(false);
    }
  };

  const loadMoreSales = async () => {
    if (salesNextCursor === null || isLoadingMoreSales) {
      return;
    }

    setIsLoadingMoreSales(true);
    try {
      const { fetchSales } = await loadAdminApi();
      const page = await fetchSales({
        before: salesNextCursor,
        q: salesSearchQuery.trim() || undefined
      });
      setSales((current) => appendUniqueByKey(current, page.items, (sale) => sale.order_id));
      setSalesNextCursor(page.next_cursor);
    } catch (error) {
      notifyError(error, {
        operation: "load more sales",
        scope: "admin",
        dedupeKey: "admin:sales:more:error"
      });
    } finally {
      setIsLoadingMoreSales(false);
    }
  };

  const loadMoreInvoices = async () => {
    if (invoicesNextCursor === null || isLoadingMoreInvoices) {
      return;
    }

    setIsLoadingMoreInvoices(true);
    try {
      const { fetchInvoices } = await loadAdminApi();
      const activeQuery = invoicesSearchQuery.trim();
      const page = await fetchInvoices({
        before: invoicesNextCursor,
        q: activeQuery || undefined
      });
      setInvoices((current) => appendUniqueByKey(current, page.items, (invoice) => invoice.id));
      if (!activeQuery) {
        setOperationalInvoices((current) =>
          appendUniqueByKey(current, page.items, (invoice) => invoice.id)
        );
      }
      setInvoicesNextCursor(page.next_cursor);
    } catch (error) {
      notifyError(error, {
        operation: "load more invoices",
        scope: "admin",
        dedupeKey: "admin:invoices:more:error"
      });
    } finally {
      setIsLoadingMoreInvoices(false);
    }
  };

  const loadMoreCustomerProfiles = async () => {
    if (customerProfilesNextCursor === null || isLoadingMoreCustomerProfiles) {
      return;
    }

    setIsLoadingMoreCustomerProfiles(true);
    try {
      const { fetchCustomerPortalProfiles } = await loadAdminApi();
      const page = await fetchCustomerPortalProfiles({
        before: customerProfilesNextCursor,
        q: customerProfilesSearchQuery.trim() || undefined
      });
      setCustomerProfiles((current) =>
        appendUniqueByKey(current, page.items, (profile) => profile.id)
      );
      setCustomerProfilesNextCursor(page.next_cursor);
    } catch (error) {
      notifyError(error, {
        operation: "load more customer profiles",
        scope: "admin",
        dedupeKey: "admin:customers:more:error"
      });
    } finally {
      setIsLoadingMoreCustomerProfiles(false);
    }
  };

  const lastSearchedOrdersRef = useRef("");
  const lastSearchedSalesRef = useRef("");
  const lastSearchedInvoicesRef = useRef("");
  const lastSearchedCustomersRef = useRef("");

  const resetAdminSession = () => {
    adminSessionGenerationRef.current += 1;
    setAuthToken(null);
    setCurrentAdmin(null);
    setActiveRoleId(null);
    setAdminAuth("unauthenticated");
    setAdminMfaChallengeToken(null);
    setIsChangePasswordOpen(false);
    setOrdersSearchQuery("");
    setSalesSearchQuery("");
    setInvoicesSearchQuery("");
    setCustomerProfilesSearchQuery("");
    lastSearchedOrdersRef.current = "";
    lastSearchedSalesRef.current = "";
    lastSearchedInvoicesRef.current = "";
    lastSearchedCustomersRef.current = "";
    loadedAdminDomainsRef.current.clear();
    loadingAdminDomainsRef.current.clear();
    setOrders([]);
    setOrdersNextCursor(null);
    setOperationalOrders([]);
    setOrderReturns([]);
    setPayments([]);
    setStockExceptions([]);
    setSales([]);
    setSalesNextCursor(null);
    setSalesSummary(null);
    setInvoices([]);
    setInvoicesNextCursor(null);
    setOperationalInvoices([]);
    setCustomerProfiles([]);
    setCustomerProfilesNextCursor(null);
    setAdminUsers([]);
    setPermissions(null);
    setDashboard(null);
    setAdminCatalog(EMPTY_ADMIN_CATALOG);
    setActivityFeed([]);
    setOldestAuditEventId(null);
    setHasMoreActivity(false);
    setPromotions([]);
    setVouchers([]);
    setSystemSettings([]);
  };

  useEffect(() => {
    if (adminAuth !== "authenticated" && adminAuth !== "demo") return;
    if (
      !canAccess(permissions, activeRoleId, "admin-orders", "read") &&
      !canAccess(permissions, activeRoleId, "admin-fulfillment", "read")
    ) {
      return;
    }
    const nextQuery = ordersSearchQuery.trim();
    if (lastSearchedOrdersRef.current === nextQuery) return;

    let cancelled = false;
    const timeout = window.setTimeout(() => {
      void loadAdminApi()
        .then(({ fetchOrders }) => fetchOrders({ q: nextQuery || undefined }))
        .then((page) => {
          if (cancelled) return;
          lastSearchedOrdersRef.current = nextQuery;
          setOrders(page.items);
          setOrdersNextCursor(page.next_cursor);
        })
        .catch((error) => {
          if (!cancelled) {
            notifyError(error, {
              operation: "search orders",
              scope: "orders",
              dedupeKey: "admin:orders:search:error"
            });
          }
        });
    }, 250);

    return () => {
      cancelled = true;
      window.clearTimeout(timeout);
    };
  }, [activeRoleId, adminAuth, notifyError, ordersSearchQuery, permissions]);

  useEffect(() => {
    if (adminAuth !== "authenticated" && adminAuth !== "demo") return;
    if (!canAccess(permissions, activeRoleId, "admin-sales", "read")) return;
    const nextQuery = salesSearchQuery.trim();
    if (lastSearchedSalesRef.current === nextQuery) return;

    let cancelled = false;
    const timeout = window.setTimeout(() => {
      void loadAdminApi()
        .then(({ fetchSales }) => fetchSales({ q: nextQuery || undefined }))
        .then((page) => {
          if (cancelled) return;
          lastSearchedSalesRef.current = nextQuery;
          setSales(page.items);
          setSalesNextCursor(page.next_cursor);
        })
        .catch((error) => {
          if (!cancelled) {
            notifyError(error, {
              operation: "search sales",
              scope: "sales",
              dedupeKey: "admin:sales:search:error"
            });
          }
        });
    }, 250);

    return () => {
      cancelled = true;
      window.clearTimeout(timeout);
    };
  }, [activeRoleId, adminAuth, notifyError, permissions, salesSearchQuery]);

  useEffect(() => {
    if (adminAuth !== "authenticated" && adminAuth !== "demo") return;
    if (!canAccess(permissions, activeRoleId, "admin-invoices", "read")) return;
    const nextQuery = invoicesSearchQuery.trim();
    if (lastSearchedInvoicesRef.current === nextQuery) return;

    let cancelled = false;
    const timeout = window.setTimeout(() => {
      void loadAdminApi()
        .then(({ fetchInvoices }) => fetchInvoices({ q: nextQuery || undefined }))
        .then((page) => {
          if (cancelled) return;
          lastSearchedInvoicesRef.current = nextQuery;
          setInvoices(page.items);
          setInvoicesNextCursor(page.next_cursor);
        })
        .catch((error) => {
          if (!cancelled) {
            notifyError(error, {
              operation: "search invoices",
              scope: "invoices",
              dedupeKey: "admin:invoices:search:error"
            });
          }
        });
    }, 250);

    return () => {
      cancelled = true;
      window.clearTimeout(timeout);
    };
  }, [activeRoleId, adminAuth, invoicesSearchQuery, notifyError, permissions]);

  useEffect(() => {
    if (adminAuth !== "authenticated" && adminAuth !== "demo") return;
    if (!canAccess(permissions, activeRoleId, "admin-customers", "read")) return;
    const nextQuery = customerProfilesSearchQuery.trim();
    if (lastSearchedCustomersRef.current === nextQuery) return;

    let cancelled = false;
    const timeout = window.setTimeout(() => {
      void loadAdminApi()
        .then(({ fetchCustomerPortalProfiles }) =>
          fetchCustomerPortalProfiles({ q: nextQuery || undefined })
        )
        .then((page) => {
          if (cancelled) return;
          lastSearchedCustomersRef.current = nextQuery;
          setCustomerProfiles(page.items);
          setCustomerProfilesNextCursor(page.next_cursor);
        })
        .catch((error) => {
          if (!cancelled) {
            notifyError(error, {
              operation: "search customer profiles",
              scope: "customers",
              dedupeKey: "admin:customers:search:error"
            });
          }
        });
    }, 250);

    return () => {
      cancelled = true;
      window.clearTimeout(timeout);
    };
  }, [activeRoleId, adminAuth, customerProfilesSearchQuery, notifyError, permissions]);

  const handleAdminLogin = async (
    input: AdminLoginInput,
    turnstileToken: string | null
  ): Promise<AdminLoginResponse> => {
    const { login } = await loadAdminApi();
    const response = await login(input, turnstileToken);
    if ("mfa_required" in response) {
      setAdminMfaChallengeToken(response.challenge_token);
      setAdminAuth("mfa-challenge");
      return response;
    }
    setAdminMfaChallengeToken(null);
    adminSessionGenerationRef.current += 1;
    try {
      await loadAdminData(response);
      setAdminAuth("authenticated");
    } catch (error) {
      resetAdminSession();
      throw error;
    }
    return response;
  };

  const handleAdminMfaVerify = async (input: { code?: string; recovery_code?: string }) => {
    if (!adminMfaChallengeToken) throw new Error("The sign-in session expired. Sign in again.");
    const { verifyLogin } = await loadAdminApi();
    const payload = await verifyLogin({ challenge_token: adminMfaChallengeToken, ...input });
    setAdminMfaChallengeToken(null);
    adminSessionGenerationRef.current += 1;
    try {
      await loadAdminData(payload);
      setAdminAuth("authenticated");
    } catch (error) {
      resetAdminSession();
      throw error;
    }
    return payload;
  };

  const handleAdminLogout = async () => {
    try {
      const { logout } = await loadAdminApi();
      await logout();
    } catch (error) {
      console.warn("Unable to notify the API about logout.", error);
      setAuthToken(null);
    } finally {
      resetAdminSession();
    }
  };

  const onResetAdminSession = useEffectEvent(() => {
    resetAdminSession();
  });

  const onRestoreAdminSession = useEffectEvent(async (isCancelled: () => boolean) => {
    try {
      const { fetchMe } = await loadAdminApi();
      const me = await fetchMe();
      if (isCancelled()) return;
      await loadAdminData(me);
      if (!isCancelled()) {
        setAdminAuth("authenticated");
      }
    } catch (error) {
      if (isCancelled()) return;
      if (error instanceof ApiError && error.isNetworkError && import.meta.env.DEV) {
        await loadDemoAdminData();
        if (!isCancelled()) {
          setAdminAuth("demo");
        }
        return;
      }

      if (error instanceof ApiError && error.isNetworkError) {
        setCurrentAdmin(null);
        setActiveRoleId(null);
        setAdminAuth("unauthenticated");
        return;
      }

      resetAdminSession();
    }
  });

  useEffect(() => {
    setOnUnauthorized(() => {
      onResetAdminSession();
    });
    return () => {
      setOnUnauthorized(null);
    };
  }, []);

  useEffect(() => {
    if (adminAuth !== "checking" || !getAuthToken()) {
      return;
    }

    void preloadAdminView();
    let cancelled = false;
    void Promise.resolve().then(() => onRestoreAdminSession(() => cancelled));

    return () => {
      cancelled = true;
    };
  }, [adminAuth]);

  const onSyncAdminTabDomains = useEffectEvent((tab: AdminTab) => {
    void loadAdminDomains(ADMIN_TAB_DOMAINS[tab]).catch((error) => {
      notifyError(error, {
        operation: "load admin tab data",
        scope: "admin",
        dedupeKey: `admin:tab:${tab}:error`
      });
    });
  });

  useEffect(() => {
    if (adminAuth !== "authenticated") {
      return;
    }
    onSyncAdminTabDomains(adminTab);
  }, [adminAuth, adminTab]);

  const syncSalesAfterMutation = () => {
    if (
      !loadedAdminDomainsRef.current.has("sales") ||
      !canAccess(permissions, activeRoleId, "admin-sales", "read")
    ) {
      return;
    }
    const sessionGeneration = adminSessionGenerationRef.current;
    void loadAdminApi()
      .then(({ fetchSales, fetchSalesSummary }) => {
        void fetchSales({ q: salesSearchQuery.trim() || undefined })
          .then((page) => {
            if (adminSessionGenerationRef.current !== sessionGeneration) return;
            setSales(page.items);
            setSalesNextCursor(page.next_cursor);
          })
          .catch(() => {});
        void fetchSalesSummary()
          .then((summary) => {
            if (adminSessionGenerationRef.current !== sessionGeneration) return;
            setSalesSummary(summary);
          })
          .catch(() => {});
      })
      .catch(() => {});
  };

  const syncDashboardAfterMutation = () => {
    if (
      !loadedAdminDomainsRef.current.has("overview") ||
      !canAccess(permissions, activeRoleId, "admin-overview", "read")
    ) {
      return;
    }
    const sessionGeneration = adminSessionGenerationRef.current;
    void loadAdminApi()
      .then(({ fetchAdminDashboard }) => fetchAdminDashboard())
      .then((nextDashboard) => {
        if (adminSessionGenerationRef.current !== sessionGeneration) return;
        setDashboard(nextDashboard);
      })
      .catch(() => {});
  };

  const syncPaymentsAfterMutation = () => {
    if (
      !loadedAdminDomainsRef.current.has("payments") ||
      !canAccess(permissions, activeRoleId, "admin-payments", "read")
    ) {
      return;
    }
    const sessionGeneration = adminSessionGenerationRef.current;
    void loadAdminApi()
      .then(({ fetchPayments }) => fetchPayments())
      .then((nextPayments) => {
        if (adminSessionGenerationRef.current !== sessionGeneration) return;
        setPayments(nextPayments);
      })
      .catch(() => {});
  };

  const syncInvoicesAfterMutation = () => {
    if (
      !loadedAdminDomainsRef.current.has("invoices") ||
      !canAccess(permissions, activeRoleId, "admin-invoices", "read")
    ) {
      return;
    }
    const sessionGeneration = adminSessionGenerationRef.current;
    const activeInvoicesQuery = invoicesSearchQuery.trim() || undefined;
    void loadAdminApi()
      .then(({ fetchInvoices }) => {
        void fetchInvoices({ q: activeInvoicesQuery })
          .then((page) => {
            if (adminSessionGenerationRef.current !== sessionGeneration) return;
            setInvoices(page.items);
            setInvoicesNextCursor(page.next_cursor);
            if (!activeInvoicesQuery) {
              setOperationalInvoices(page.items);
            }
          })
          .catch(() => {});
        if (activeInvoicesQuery) {
          void fetchInvoices()
            .then((page) => {
              if (adminSessionGenerationRef.current !== sessionGeneration) return;
              setOperationalInvoices(page.items);
            })
            .catch(() => {});
        }
      })
      .catch(() => {});
  };

  const syncOrdersAfterMutation = () => {
    if (
      !loadedAdminDomainsRef.current.has("orders") ||
      (!canAccess(permissions, activeRoleId, "admin-orders", "read") &&
        !canAccess(permissions, activeRoleId, "admin-fulfillment", "read") &&
        !canAccess(permissions, activeRoleId, "admin-invoices", "create") &&
        !canAccess(permissions, activeRoleId, "admin-payments", "create"))
    ) {
      return;
    }
    const sessionGeneration = adminSessionGenerationRef.current;
    const activeOrdersQuery = ordersSearchQuery.trim() || undefined;
    void loadAdminApi()
      .then(({ fetchOrders }) => {
        void fetchOrders({ q: activeOrdersQuery })
          .then((page) => {
            if (adminSessionGenerationRef.current !== sessionGeneration) return;
            setOrders(page.items);
            setOrdersNextCursor(page.next_cursor);
            if (!activeOrdersQuery) {
              setOperationalOrders(page.items);
            }
          })
          .catch(() => {});
        if (activeOrdersQuery) {
          void fetchOrders()
            .then((page) => {
              if (adminSessionGenerationRef.current !== sessionGeneration) return;
              setOperationalOrders(page.items);
            })
            .catch(() => {});
        }
      })
      .catch(() => {});
  };

  const refreshCatalog = async () => {
    if (
      adminAuth === "authenticated" &&
      (!loadedAdminDomainsRef.current.has("catalog") ||
        (!canAccess(permissions, activeRoleId, "admin-catalog", "read") &&
          !canAccess(permissions, activeRoleId, "admin-inventory", "read") &&
          !canAccess(permissions, activeRoleId, "admin-orders", "create") &&
          !canAccess(permissions, activeRoleId, "admin-orders", "update")))
    ) {
      return;
    }

    const sessionGeneration = adminSessionGenerationRef.current;
    try {
      const { fetchAdminCatalog } = await loadAdminApi();
      const catalogData = await fetchAdminCatalog();
      if (adminSessionGenerationRef.current !== sessionGeneration) {
        return;
      }
      loadedAdminDomainsRef.current.add("catalog");
      setAdminCatalog(catalogData);
      onInvalidateStorefrontAndOffers({ catalogProducts: catalogData.products });
    } catch (error) {
      notifyError(error, {
        operation: "refresh catalogue",
        scope: "admin",
        dedupeKey: "admin:catalog:refresh:error"
      });
    }
  };

  const createAdminOrder = async (input: CreateOrderInput): Promise<Order> => {
    const { createAdminOrder: createAdminOrderRequest, fetchCustomerPortalProfiles } =
      await loadAdminApi();
    const order = await createAdminOrderRequest(input);

    setOrders((current) => [order, ...current]);
    setOperationalOrders((current) => [order, ...current]);
    if (
      loadedAdminDomainsRef.current.has("customers") &&
      canAccess(permissions, activeRoleId, "admin-customers", "read")
    ) {
      void fetchCustomerPortalProfiles({ q: customerProfilesSearchQuery.trim() || undefined })
        .then((page) => {
          setCustomerProfiles(page.items);
          setCustomerProfilesNextCursor(page.next_cursor);
        })
        .catch(() => {});
    }
    syncSalesAfterMutation();
    syncDashboardAfterMutation();
    void refreshCatalog();
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Admin order #${order.id} created for ${order.customer_name}.`
      },
      ...current
    ]);

    return order;
  };

  const updateAdminOrder = async (orderId: number, input: CreateOrderInput): Promise<Order> => {
    const { updateAdminOrder: updateAdminOrderRequest } = await loadAdminApi();
    const order = await updateAdminOrderRequest(orderId, input);

    setOrders((current) => current.map((item) => (item.id === order.id ? order : item)));
    setOperationalOrders((current) => current.map((item) => (item.id === order.id ? order : item)));
    syncSalesAfterMutation();
    syncDashboardAfterMutation();
    void refreshCatalog();
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Order #${order.id} updated for ${order.customer_name}.`
      },
      ...current
    ]);

    return order;
  };

  const updateOrderFulfillment = async (
    orderId: number,
    input: UpdateOrderFulfillmentInput
  ): Promise<Order> => {
    const { updateOrderFulfillment: updateOrderFulfillmentRequest } = await loadAdminApi();
    const order = await updateOrderFulfillmentRequest(orderId, input);

    setOrders((current) => current.map((item) => (item.id === order.id ? order : item)));
    setOperationalOrders((current) => current.map((item) => (item.id === order.id ? order : item)));
    if (
      order.fulfillment_status === "completed" ||
      order.fulfillment_status === "delivered" ||
      order.fulfillment_status === "canceled"
    ) {
      syncSalesAfterMutation();
    }
    if (order.fulfillment_status === "canceled") {
      void refreshCatalog();
    }
    syncDashboardAfterMutation();
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Order #${order.id} moved to ${fulfillmentLabel(order.fulfillment_status)}.`
      },
      ...current
    ]);

    return order;
  };

  const deleteAdminOrder = async (orderId: number): Promise<void> => {
    const { deleteAdminOrder: deleteAdminOrderRequest, fetchSalesSummary } = await loadAdminApi();
    await deleteAdminOrderRequest(orderId);

    setOrders((current) => current.filter((order) => order.id !== orderId));
    setOperationalOrders((current) => current.filter((order) => order.id !== orderId));
    setPayments((current) => current.filter((payment) => payment.order_id !== orderId));
    setSales((current) => current.filter((sale) => sale.order_id !== orderId));
    setInvoices((current) => current.filter((invoice) => invoice.order_id !== orderId));
    setOperationalInvoices((current) => current.filter((invoice) => invoice.order_id !== orderId));
    if (canAccess(permissions, activeRoleId, "admin-sales", "read")) {
      void fetchSalesSummary()
        .then(setSalesSummary)
        .catch(() => {});
    }
    syncDashboardAfterMutation();
    void refreshCatalog();
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Order #${orderId} was removed from the order book.`
      },
      ...current
    ]);
  };

  const createPayment = async (input: CreatePaymentInput): Promise<Payment> => {
    const { createPayment: createPaymentRequest } = await loadAdminApi();
    const payment = await createPaymentRequest(input);

    setPayments((current) => {
      const exists = current.some((item) => item.id === payment.id);
      return exists
        ? current.map((item) => (item.id === payment.id ? payment : item))
        : [payment, ...current];
    });
    syncSalesAfterMutation();
    syncOrdersAfterMutation();
    syncInvoicesAfterMutation();
    syncDashboardAfterMutation();
    void refreshCatalog();
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Payment #${payment.id} recorded for order #${payment.order_id}.`
      },
      ...current
    ]);

    return payment;
  };

  const updatePayment = async (paymentId: number, input: UpdatePaymentInput): Promise<Payment> => {
    const { updatePayment: updatePaymentRequest } = await loadAdminApi();
    const payment = await updatePaymentRequest(paymentId, input);

    setPayments((current) => current.map((item) => (item.id === payment.id ? payment : item)));
    syncSalesAfterMutation();
    syncOrdersAfterMutation();
    syncInvoicesAfterMutation();
    syncDashboardAfterMutation();
    void refreshCatalog();
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Payment #${payment.id} was updated for order #${payment.order_id}.`
      },
      ...current
    ]);

    return payment;
  };

  const deletePayment = async (paymentId: number): Promise<void> => {
    const { deletePayment: deletePaymentRequest } = await loadAdminApi();
    await deletePaymentRequest(paymentId);

    setPayments((current) => current.filter((payment) => payment.id !== paymentId));
    syncSalesAfterMutation();
    syncOrdersAfterMutation();
    syncInvoicesAfterMutation();
    syncDashboardAfterMutation();
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Payment #${paymentId} was deleted from the ledger.`
      },
      ...current
    ]);
  };

  const reconcilePayment = async (paymentId: number): Promise<GatewayReconciliationResult> => {
    const { fetchPayments, reconcilePayment: reconcilePaymentRequest } = await loadAdminApi();
    const result = await reconcilePaymentRequest(paymentId);
    const updatedPayments = await fetchPayments().catch(() => null);
    if (updatedPayments) {
      setPayments(updatedPayments);
    }
    syncSalesAfterMutation();
    syncOrdersAfterMutation();
    syncInvoicesAfterMutation();
    syncDashboardAfterMutation();
    void refreshCatalog();
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Payment #${paymentId} reconciled via ${result.provider}: ${result.status}.`
      },
      ...current
    ]);
    return result;
  };

  const refundPayment = async (
    paymentId: number,
    input: RefundPaymentInput
  ): Promise<GatewayRefundResult> => {
    const { fetchPayments, refundPayment: refundPaymentRequest } = await loadAdminApi();
    const result = await refundPaymentRequest(paymentId, input);
    const updatedPayments = await fetchPayments().catch(() => null);
    if (updatedPayments) {
      setPayments(updatedPayments);
    }
    syncSalesAfterMutation();
    syncOrdersAfterMutation();
    syncInvoicesAfterMutation();
    syncDashboardAfterMutation();
    void refreshCatalog();
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Payment #${paymentId} refunded via ${result.provider}: ${result.status}.`
      },
      ...current
    ]);
    return result;
  };

  const resolveStockException = async (
    exceptionId: number,
    input: ResolvePaymentStockExceptionInput
  ): Promise<PaymentStockException> => {
    const { resolvePaymentStockException: resolveRequest } = await loadAdminApi();
    const resolved = await resolveRequest(exceptionId, input);

    setStockExceptions((current) =>
      current.map((item) => (item.id === resolved.id ? resolved : item))
    );
    syncOrdersAfterMutation();
    syncPaymentsAfterMutation();
    syncDashboardAfterMutation();
    if (input.action === "reacquire_stock") {
      void refreshCatalog();
    }
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Stock exception #${resolved.id} for order #${resolved.order_id} resolved (${resolved.resolution_action}).`
      },
      ...current
    ]);
    return resolved;
  };

  const createOrderReturn = async (
    orderId: number,
    input: CreateOrderReturnInput
  ): Promise<OrderReturn> => {
    const { createOrderReturn: createReturnRequest } = await loadAdminApi();
    const created = await createReturnRequest(orderId, input);

    setOrderReturns((current) => {
      const exists = current.some((item) => item.id === created.id);
      return exists
        ? current.map((item) => (item.id === created.id ? created : item))
        : [created, ...current];
    });
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Return #${created.id} logged for order #${created.order_id}.`
      },
      ...current
    ]);
    return created;
  };

  const inspectOrderReturn = async (
    returnId: number,
    input: InspectOrderReturnInput
  ): Promise<OrderReturn> => {
    const { inspectOrderReturn: inspectReturnRequest } = await loadAdminApi();
    const inspected = await inspectReturnRequest(returnId, input);

    setOrderReturns((current) =>
      current.map((item) => (item.id === inspected.id ? inspected : item))
    );
    syncDashboardAfterMutation();
    void refreshCatalog();
    const totalAccepted = inspected.items.reduce((sum, item) => sum + item.accepted_quantity, 0);
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Return #${inspected.id} for order #${inspected.order_id} inspected (${totalAccepted} unit(s) restocked).`
      },
      ...current
    ]);
    return inspected;
  };

  const updateSalesDetails = async (
    orderId: number,
    input: UpdateSalesDetailsInput
  ): Promise<SalesRecord> => {
    const { fetchSalesSummary, updateSalesDetails: updateSalesDetailsRequest } =
      await loadAdminApi();
    const sale = await updateSalesDetailsRequest(orderId, input);

    setSales((current) => current.map((item) => (item.order_id === sale.order_id ? sale : item)));
    if (canAccess(permissions, activeRoleId, "admin-sales", "read")) {
      void fetchSalesSummary()
        .then(setSalesSummary)
        .catch(() => {});
    }
    syncOrdersAfterMutation();
    syncInvoicesAfterMutation();
    syncDashboardAfterMutation();

    return sale;
  };

  const updateSalesStatus = async (
    orderId: number,
    input: UpdateSalesStatusInput
  ): Promise<SalesRecord> => {
    const { fetchSalesSummary, updateSalesStatus: updateSalesStatusRequest } = await loadAdminApi();
    const sale = await updateSalesStatusRequest(orderId, input);

    setSales((current) => current.map((item) => (item.order_id === sale.order_id ? sale : item)));
    void fetchSalesSummary()
      .then(setSalesSummary)
      .catch(() => {});
    syncInvoicesAfterMutation();
    syncDashboardAfterMutation();
    if (sale.status === "cancelled") {
      syncOrdersAfterMutation();
      void refreshCatalog();
    }
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Sale #${sale.order_id} moved to ${sale.status}.`
      },
      ...current
    ]);

    return sale;
  };

  const createInvoiceFromOrder = async (
    orderId: number,
    input: CreateInvoiceFromOrderInput
  ): Promise<Invoice> => {
    const { createInvoiceFromOrder: createInvoiceFromOrderRequest, fetchSystemSettings } =
      await loadAdminApi();
    const invoice = await createInvoiceFromOrderRequest(orderId, input);

    setInvoices((current) => [invoice, ...current]);
    setOperationalInvoices((current) => [invoice, ...current]);
    syncOrdersAfterMutation();
    syncSalesAfterMutation();
    syncDashboardAfterMutation();
    if (
      loadedAdminDomainsRef.current.has("settings") &&
      (canAccess(permissions, activeRoleId, "admin-settings", "read") ||
        canAccess(permissions, activeRoleId, "admin-invoices", "read"))
    ) {
      void fetchSystemSettings()
        .then(setSystemSettings)
        .catch(() => {});
    }
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Invoice ${invoice.invoice_number} was created for order #${invoice.order_id}.`
      },
      ...current
    ]);

    return invoice;
  };

  const updateInvoiceBilling = async (
    invoiceId: number,
    input: UpdateInvoiceBillingInput
  ): Promise<Invoice> => {
    const { updateInvoiceBilling: updateInvoiceBillingRequest } = await loadAdminApi();
    const invoice = await updateInvoiceBillingRequest(invoiceId, input);

    setInvoices((current) => current.map((item) => (item.id === invoice.id ? invoice : item)));
    setOperationalInvoices((current) =>
      current.map((item) => (item.id === invoice.id ? invoice : item))
    );

    return invoice;
  };

  const voidInvoice = async (invoiceId: number): Promise<Invoice> => {
    const { voidInvoice: voidInvoiceRequest } = await loadAdminApi();
    const invoice = await voidInvoiceRequest(invoiceId);

    setInvoices((current) => current.map((item) => (item.id === invoice.id ? invoice : item)));
    setOperationalInvoices((current) =>
      current.map((item) => (item.id === invoice.id ? invoice : item))
    );
    syncSalesAfterMutation();
    syncOrdersAfterMutation();
    syncPaymentsAfterMutation();
    syncDashboardAfterMutation();
    setActivityFeed((current) => [
      { happened_at: "Now", detail: `Invoice ${invoice.invoice_number} was voided.` },
      ...current
    ]);

    return invoice;
  };

  const recordInvoicePayment = async (
    invoiceId: number,
    input: RecordInvoicePaymentInput
  ): Promise<Invoice> => {
    const { recordInvoicePayment: recordInvoicePaymentRequest } = await loadAdminApi();
    const invoice = await recordInvoicePaymentRequest(invoiceId, input);

    setInvoices((current) => current.map((item) => (item.id === invoice.id ? invoice : item)));
    setOperationalInvoices((current) =>
      current.map((item) => (item.id === invoice.id ? invoice : item))
    );
    syncSalesAfterMutation();
    syncOrdersAfterMutation();
    syncPaymentsAfterMutation();
    syncDashboardAfterMutation();
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Payment recorded for invoice ${invoice.invoice_number}.`
      },
      ...current
    ]);

    return invoice;
  };

  const exportAutoCountInvoices = async (input: AutoCountExportInput): Promise<void> => {
    const { exportAutoCountInvoices: exportAutoCountInvoicesRequest, fetchInvoices } =
      await loadAdminApi();
    const blob = await exportAutoCountInvoicesRequest(input);
    downloadBlob(blob, `autocount-invoices-${new Date().toISOString().slice(0, 10)}.csv`);

    const activeQuery = invoicesSearchQuery.trim() || undefined;
    const page = await fetchInvoices({ q: activeQuery });
    setInvoices(page.items);
    setInvoicesNextCursor(page.next_cursor);
    if (!activeQuery) {
      setOperationalInvoices(page.items);
    } else {
      void fetchInvoices()
        .then((allPage) => setOperationalInvoices(allPage.items))
        .catch(() => {});
    }
    setActivityFeed((current) => [
      { happened_at: "Now", detail: "AutoCount invoice export was downloaded." },
      ...current
    ]);
  };

  const updateSystemSetting = async (
    key: string,
    input: UpdateSystemSettingInput
  ): Promise<SystemSetting> => {
    const { updateSystemSetting: updateSystemSettingRequest } = await loadAdminApi();
    const setting = await updateSystemSettingRequest(key, input);

    setSystemSettings((current) =>
      current.map((item) => (item.key === setting.key ? setting : item))
    );

    return setting;
  };

  const createRole = async (input: CreateRoleInput): Promise<Role> => {
    const { createRole: createRoleRequest } = await loadAdminApi();
    const role = await createRoleRequest(input);

    setPermissions((current) =>
      current
        ? {
            ...current,
            roles: [...current.roles, role]
          }
        : current
    );
    setActivityFeed((current) => [
      { happened_at: "Now", detail: `${role.name} role was added to the permission matrix.` },
      ...current
    ]);

    return role;
  };

  const updateRole = async (roleId: number, input: UpdateRoleInput): Promise<Role> => {
    const { updateRole: updateRoleRequest } = await loadAdminApi();
    const role = await updateRoleRequest(roleId, input);

    setPermissions((current) =>
      current
        ? {
            ...current,
            roles: current.roles.map((item) => (item.id === role.id ? role : item))
          }
        : current
    );
    setCurrentAdmin((current) =>
      current && current.role.id === role.id ? { ...current, role } : current
    );

    return role;
  };

  const deleteRole = async (roleId: number): Promise<void> => {
    const { deleteRole: deleteRoleRequest } = await loadAdminApi();
    await deleteRoleRequest(roleId);

    setPermissions((current) => {
      if (!current) {
        return current;
      }

      const roles = current.roles.filter((role) => role.id !== roleId);

      return {
        ...current,
        roles,
        permissions: current.permissions.filter((permission) => permission.role_id !== roleId)
      };
    });
  };

  const updateRolePermission = async (
    input: UpdateRolePagePermissionInput
  ): Promise<RolePagePermission> => {
    const { updateRolePermission: updateRolePermissionRequest } = await loadAdminApi();
    const permission = await updateRolePermissionRequest(input);

    setPermissions((current) => (current ? applyPermissionUpdate(current, permission) : current));

    return permission;
  };

  const createAdminUser = async (input: CreateAdminUserInput): Promise<AdminUser> => {
    const { createAdminUser: createAdminUserRequest } = await loadAdminApi();
    const user = await createAdminUserRequest(input);

    setAdminUsers((current) => [...current, user]);
    setActivityFeed((current) => [
      { happened_at: "Now", detail: `${user.display_name} was added as an admin user.` },
      ...current
    ]);

    return user;
  };

  const updateAdminUserProfile = async (
    userId: number,
    input: UpdateAdminUserProfileInput
  ): Promise<AdminUser> => {
    const { updateAdminUserProfile: updateAdminUserProfileRequest } = await loadAdminApi();
    const user = await updateAdminUserProfileRequest(userId, input);

    setAdminUsers((current) => current.map((item) => (item.id === user.id ? user : item)));
    setCurrentAdmin((current) =>
      current && current.user.id === user.id ? { ...current, user } : current
    );

    return user;
  };

  const setAdminUserActive = async (
    userId: number,
    input: SetAdminUserActiveInput
  ): Promise<AdminUser> => {
    const { setAdminUserActive: setAdminUserActiveRequest } = await loadAdminApi();
    const user = await setAdminUserActiveRequest(userId, input);

    setAdminUsers((current) => current.map((item) => (item.id === user.id ? user : item)));
    setCurrentAdmin((current) =>
      current && current.user.id === user.id ? { ...current, user } : current
    );

    return user;
  };

  const resetAdminUserPassword = async (
    userId: number,
    input: AdminResetPasswordInput
  ): Promise<void> => {
    const { resetAdminUserPassword: resetAdminUserPasswordRequest } = await loadAdminApi();
    await resetAdminUserPasswordRequest(userId, input);
  };

  const resetAdminUserMfa = async (userId: number): Promise<void> => {
    const { resetAdminUserMfa: resetAdminUserMfaRequest } = await loadAdminApi();
    await resetAdminUserMfaRequest(userId);
  };

  const changeOwnPassword = async (input: ChangeOwnPasswordInput): Promise<void> => {
    const { changeOwnPassword: changeOwnPasswordRequest } = await loadAdminApi();
    await changeOwnPasswordRequest(input);
    resetAdminSession();
  };

  const createPromotion = async (input: CreatePromotionInput): Promise<Promotion> => {
    const { createPromotion: createPromotionRequest } = await loadAdminApi();
    const promotion = await createPromotionRequest(input);

    setPromotions((current) =>
      current.some((item) => item.id === promotion.id)
        ? current.map((item) => (item.id === promotion.id ? promotion : item))
        : [promotion, ...current]
    );
    setActivityFeed((current) => [
      { happened_at: "Now", detail: `Promotion created: ${promotion.title}.` },
      ...current
    ]);

    onInvalidateStorefrontAndOffers({ refreshOffers: true });

    return promotion;
  };

  const updatePromotion = async (
    promotionId: number,
    input: UpdatePromotionInput
  ): Promise<Promotion> => {
    const { updatePromotion: updatePromotionRequest } = await loadAdminApi();
    const promotion = await updatePromotionRequest(promotionId, input);

    setPromotions((current) =>
      current.map((item) => (item.id === promotion.id ? promotion : item))
    );
    setActivityFeed((current) => [
      { happened_at: "Now", detail: `Promotion updated: ${promotion.title}.` },
      ...current
    ]);
    onInvalidateStorefrontAndOffers({ refreshOffers: true });

    return promotion;
  };

  const deletePromotion = async (promotionId: number): Promise<void> => {
    const promotion = promotions.find((item) => item.id === promotionId);
    const { deletePromotion: deletePromotionRequest } = await loadAdminApi();

    await deletePromotionRequest(promotionId);

    setPromotions((current) => current.filter((item) => item.id !== promotionId));
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Promotion deleted: ${promotion?.title ?? `#${promotionId}`}.`
      },
      ...current
    ]);
    onInvalidateStorefrontAndOffers({ refreshOffers: true });
  };

  const createVoucher = async (input: CreateVoucherInput): Promise<Voucher> => {
    const { createVoucher: createVoucherRequest } = await loadAdminApi();
    const voucher = await createVoucherRequest(input);

    setVouchers((current) =>
      current.some((item) => item.id === voucher.id)
        ? current.map((item) => (item.id === voucher.id ? voucher : item))
        : [voucher, ...current]
    );
    setActivityFeed((current) => [
      { happened_at: "Now", detail: `Voucher created: ${voucher.code}.` },
      ...current
    ]);
    onInvalidateStorefrontAndOffers({ refreshOffers: true });

    return voucher;
  };

  const updateVoucher = async (voucherId: number, input: UpdateVoucherInput): Promise<Voucher> => {
    const { updateVoucher: updateVoucherRequest } = await loadAdminApi();
    const voucher = await updateVoucherRequest(voucherId, input);

    setVouchers((current) => current.map((item) => (item.id === voucher.id ? voucher : item)));
    setActivityFeed((current) => [
      { happened_at: "Now", detail: `Voucher updated: ${voucher.code}.` },
      ...current
    ]);
    onInvalidateStorefrontAndOffers({ refreshOffers: true });

    return voucher;
  };

  const deleteVoucher = async (voucherId: number): Promise<void> => {
    const voucher = vouchers.find((item) => item.id === voucherId);
    const { deleteVoucher: deleteVoucherRequest } = await loadAdminApi();

    await deleteVoucherRequest(voucherId);

    setVouchers((current) => current.filter((item) => item.id !== voucherId));
    setActivityFeed((current) => [
      { happened_at: "Now", detail: `Voucher deleted: ${voucher?.code ?? `#${voucherId}`}.` },
      ...current
    ]);
    onInvalidateStorefrontAndOffers({ refreshOffers: true });
  };

  const refreshAdminData = async () => {
    try {
      if (adminAuth === "demo") {
        await loadDemoAdminData();
        return;
      }
      if (!currentAdmin) return;
      const adminApi = await loadAdminApi();
      const freshMe = await adminApi.fetchMe();
      await loadAdminData(freshMe, { preserveSearchQueries: true });
    } catch (error) {
      notifyError(error, {
        operation: "refresh admin workspace",
        scope: "admin",
        dedupeKey: "admin:data:refresh:error"
      });
    }
  };

  const loadMoreActivity = async () => {
    if (
      oldestAuditEventId === null ||
      isLoadingMoreActivity ||
      !canAccess(permissions, activeRoleId, "admin-permissions", "read")
    ) {
      return;
    }

    setIsLoadingMoreActivity(true);
    try {
      const { AUDIT_EVENTS_PAGE_SIZE, fetchAuditEvents } = await loadAdminApi();
      const events = await fetchAuditEvents(oldestAuditEventId);
      setActivityFeed((current) => [...current, ...events.map(auditEventToActivityItem)]);
      setOldestAuditEventId(events.length > 0 ? events[events.length - 1].id : null);
      setHasMoreActivity(events.length >= AUDIT_EVENTS_PAGE_SIZE);
    } catch (error) {
      notifyError(error, {
        operation: "load more activity",
        scope: "admin",
        dedupeKey: "admin:activity:more:error"
      });
    } finally {
      setIsLoadingMoreActivity(false);
    }
  };

  const createCategory = async (input: CreateCategoryInput): Promise<Category> => {
    const { createCategory: createCategoryRequest } = await loadAdminApi();
    const category = await createCategoryRequest(input);

    setAdminCatalog((current) =>
      current
        ? {
            ...current,
            categories: current.categories.some((item) => item.slug === category.slug)
              ? current.categories
              : [...current.categories, category]
          }
        : current
    );
    onUpsertStorefrontCategory(category);
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Category created: ${category.name}.`
      },
      ...current
    ]);

    return category;
  };

  const updateCategory = async (slug: string, input: UpdateCategoryInput): Promise<Category> => {
    const { updateCategory: updateCategoryRequest } = await loadAdminApi();
    const category = await updateCategoryRequest(slug, input);

    setAdminCatalog((current) =>
      current
        ? {
            ...current,
            categories: current.categories.map((item) =>
              item.slug === category.slug ? category : item
            )
          }
        : current
    );
    onReplaceStorefrontCategory(category);
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Category updated: ${category.name}.`
      },
      ...current
    ]);

    return category;
  };

  const deleteCategory = async (slug: string): Promise<void> => {
    const category = adminCatalog?.categories.find((item) => item.slug === slug);
    const { deleteCategory: deleteCategoryRequest } = await loadAdminApi();

    await deleteCategoryRequest(slug);

    setAdminCatalog((current) =>
      current
        ? {
            ...current,
            categories: current.categories.filter((item) => item.slug !== slug)
          }
        : current
    );
    onRemoveStorefrontCategory(slug);
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Category deleted: ${category?.name ?? slug}.`
      },
      ...current
    ]);
  };

  const createProduct = async (input: CreateProductInput): Promise<Product> => {
    const { createProduct: createProductRequest } = await loadAdminApi();
    const product = await createProductRequest(input);

    setAdminCatalog((current) =>
      current
        ? {
            ...current,
            products: current.products.some((item) => item.id === product.id)
              ? current.products.map((item) => (item.id === product.id ? product : item))
              : [...current.products, product]
          }
        : current
    );
    onSyncProductInStorefront(product, "create");
    syncDashboardAfterMutation();

    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Product created: ${product.name}${product.featured ? " and published to the storefront." : "."}`
      },
      ...current
    ]);

    return product;
  };

  const updateProduct = async (productId: number, input: UpdateProductInput): Promise<Product> => {
    const { updateProduct: updateProductRequest } = await loadAdminApi();
    const product = await updateProductRequest(productId, input);

    setAdminCatalog((current) =>
      current
        ? {
            ...current,
            products: current.products.map((item) => (item.id === product.id ? product : item))
          }
        : current
    );
    onSyncProductInStorefront(product, "update");
    syncDashboardAfterMutation();
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Product updated: ${product.name}.`
      },
      ...current
    ]);

    return product;
  };

  const updateProductStock = async (
    productId: number,
    input: UpdateProductStockInput
  ): Promise<Product> => {
    const { updateProductStock: updateProductStockRequest } = await loadAdminApi();
    const product = await updateProductStockRequest(productId, input);

    setAdminCatalog((current) =>
      current
        ? {
            ...current,
            products: current.products.map((item) => (item.id === product.id ? product : item))
          }
        : current
    );
    onSyncProductInStorefront(product, "update");
    syncDashboardAfterMutation();
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Stock updated for ${product.name}: ${product.stock_quantity} on hand.`
      },
      ...current
    ]);

    return product;
  };

  const deleteProduct = async (productId: number): Promise<void> => {
    const product = adminCatalog?.products.find((item) => item.id === productId);
    const { deleteProduct: deleteProductRequest } = await loadAdminApi();

    await deleteProductRequest(productId);

    setAdminCatalog((current) =>
      current
        ? {
            ...current,
            products: current.products.filter((item) => item.id !== productId)
          }
        : current
    );
    onRemoveProductFromStorefront(productId);
    syncDashboardAfterMutation();
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `Product deleted: ${product?.name ?? `#${productId}`}.`
      },
      ...current
    ]);
  };

  const createCustomerPortalProfile = async (
    input: CreateCustomerPortalProfileInput
  ): Promise<CustomerPortalProfile> => {
    const { createCustomerPortalProfile: createCustomerPortalProfileRequest } =
      await loadAdminApi();
    const profile = await createCustomerPortalProfileRequest(input);

    setCustomerProfiles((current) => [profile, ...current]);
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `${profile.customer_name} customer portal profile was created.`
      },
      ...current
    ]);

    return profile;
  };

  const updateCustomerPortalProfile = async (
    profileId: number,
    input: UpdateCustomerPortalProfileInput
  ): Promise<CustomerPortalProfile> => {
    const { updateCustomerPortalProfile: updateCustomerPortalProfileRequest } =
      await loadAdminApi();
    const profile = await updateCustomerPortalProfileRequest(profileId, input);

    setCustomerProfiles((current) =>
      current.map((item) => (item.id === profile.id ? profile : item))
    );
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `${profile.customer_name} customer portal profile was updated.`
      },
      ...current
    ]);

    return profile;
  };

  const deleteCustomerPortalProfile = async (profileId: number): Promise<void> => {
    const profile = customerProfiles.find((item) => item.id === profileId);
    const { deleteCustomerPortalProfile: deleteCustomerPortalProfileRequest } =
      await loadAdminApi();

    await deleteCustomerPortalProfileRequest(profileId);

    setCustomerProfiles((current) => current.filter((item) => item.id !== profileId));
    setActivityFeed((current) => [
      {
        happened_at: "Now",
        detail: `${profile?.customer_name ?? "Customer"} portal profile was deleted.`
      },
      ...current
    ]);
  };

  const backToStore = () => (SHOP_ENABLED ? onOpenShop() : onOpenView("landing"));

  if (adminAuth === "unauthenticated" || adminAuth === "mfa-challenge") {
    return (
      <Suspense
        fallback={
          <main className="loading-shell admin-loading-shell">Loading admin console...</main>
        }
      >
        <AdminLoginScreen
          challengeToken={adminAuth === "mfa-challenge" ? adminMfaChallengeToken : null}
          onBackToStore={backToStore}
          onCancelChallenge={() => {
            setAdminMfaChallengeToken(null);
            setAdminAuth("unauthenticated");
          }}
          onLogin={handleAdminLogin}
          onVerify={handleAdminMfaVerify}
        />
      </Suspense>
    );
  }

  if (adminAuth === "checking" || !dashboard) {
    return <main className="loading-shell admin-loading-shell">Loading admin console...</main>;
  }

  return (
    <Suspense
      fallback={<main className="loading-shell admin-loading-shell">Loading admin console...</main>}
    >
      <AdminView
        activityFeed={activityFeed}
        activeRoleId={activeRoleId}
        adminTab={adminTab}
        adminUsers={adminUsers}
        categories={adminCatalog.categories}
        currentAdmin={currentAdmin}
        customerProfiles={customerProfiles}
        dashboard={dashboard}
        demoMode={adminAuth === "demo"}
        hasMoreActivity={hasMoreActivity}
        isChangePasswordOpen={isChangePasswordOpen}
        isLoadingMoreActivity={isLoadingMoreActivity}
        isLoadingMoreCustomerProfiles={isLoadingMoreCustomerProfiles}
        isLoadingMoreInvoices={isLoadingMoreInvoices}
        isLoadingMoreOrders={isLoadingMoreOrders}
        isLoadingMoreSales={isLoadingMoreSales}
        onLoadMoreActivity={() => void loadMoreActivity()}
        onBackToStore={backToStore}
        onChangeOwnPassword={changeOwnPassword}
        onChangeTab={selectAdminTab}
        onCloseChangePassword={() => setIsChangePasswordOpen(false)}
        onCreateAdminOrder={createAdminOrder}
        onCreateAdminUser={createAdminUser}
        onCreateCategory={createCategory}
        onCreateCustomerPortalProfile={createCustomerPortalProfile}
        onCreateInvoiceFromOrder={createInvoiceFromOrder}
        onCreateOrderReturn={createOrderReturn}
        onCreatePayment={createPayment}
        onCreateProduct={createProduct}
        onCreatePromotion={createPromotion}
        onCreateRole={createRole}
        onCreateVoucher={createVoucher}
        onDeleteAdminOrder={deleteAdminOrder}
        onDeleteCategory={deleteCategory}
        onDeleteCustomerPortalProfile={deleteCustomerPortalProfile}
        onDeletePayment={deletePayment}
        onDeleteProduct={deleteProduct}
        onDeletePromotion={deletePromotion}
        onDeleteRole={deleteRole}
        onDeleteVoucher={deleteVoucher}
        onExportAutoCountInvoices={exportAutoCountInvoices}
        onInspectOrderReturn={inspectOrderReturn}
        onLogout={() => void handleAdminLogout()}
        onLoadMoreCustomerProfiles={() => void loadMoreCustomerProfiles()}
        onLoadMoreInvoices={() => void loadMoreInvoices()}
        onLoadMoreOrders={() => void loadMoreOrders()}
        onLoadMoreSales={() => void loadMoreSales()}
        onOpenChangePassword={() => setIsChangePasswordOpen(true)}
        onReconcilePayment={reconcilePayment}
        onRecordInvoicePayment={recordInvoicePayment}
        onRefreshCatalog={refreshCatalog}
        onRefreshData={refreshAdminData}
        onRefundPayment={refundPayment}
        onResolveStockException={resolveStockException}
        onResetAdminUserMfa={resetAdminUserMfa}
        onResetAdminUserPassword={resetAdminUserPassword}
        onSetAdminUserActive={setAdminUserActive}
        onUpdateAdminOrder={updateAdminOrder}
        onUpdateAdminUserProfile={updateAdminUserProfile}
        onUpdateCategory={updateCategory}
        onUpdateOrderFulfillment={updateOrderFulfillment}
        onUpdateInvoiceBilling={updateInvoiceBilling}
        onUpdatePayment={updatePayment}
        onUpdateProduct={updateProduct}
        onUpdateProductStock={updateProductStock}
        onUpdatePromotion={updatePromotion}
        onUpdateRole={updateRole}
        onUpdateRolePermission={updateRolePermission}
        onUpdateSalesDetails={updateSalesDetails}
        onUpdateSalesStatus={updateSalesStatus}
        onUpdateSystemSetting={updateSystemSetting}
        onUpdateVoucher={updateVoucher}
        onVoidInvoice={voidInvoice}
        hasMoreCustomerProfiles={customerProfilesNextCursor !== null}
        hasMoreInvoices={invoicesNextCursor !== null}
        hasMoreOrders={ordersNextCursor !== null}
        hasMoreSales={salesNextCursor !== null}
        operationalInvoices={operationalInvoices}
        operationalOrders={operationalOrders}
        orders={orders}
        orderReturns={orderReturns}
        ordersSearchQuery={ordersSearchQuery}
        onOrdersSearchQueryChange={setOrdersSearchQuery}
        payments={payments}
        stockExceptions={stockExceptions}
        invoices={invoices}
        invoicesSearchQuery={invoicesSearchQuery}
        onInvoicesSearchQueryChange={setInvoicesSearchQuery}
        sales={sales}
        salesSearchQuery={salesSearchQuery}
        onSalesSearchQueryChange={setSalesSearchQuery}
        customerProfilesSearchQuery={customerProfilesSearchQuery}
        onCustomerProfilesSearchQueryChange={setCustomerProfilesSearchQuery}
        salesSummary={salesSummary}
        systemSettings={systemSettings}
        permissions={permissions}
        products={adminCatalog.products}
        promotions={promotions}
        onUpdateCustomerPortalProfile={updateCustomerPortalProfile}
        vouchers={vouchers}
      />
    </Suspense>
  );
}
