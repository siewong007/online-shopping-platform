import { Fragment, lazy, Suspense, useEffect, useMemo, useState } from "react";

import {
  adminTabs,
  canAccess,
  canAccessTab,
  changePasswordFields,
  type AdminTab,
  type AdminTabGroup,
  type ChangeOwnPasswordFormValues
} from "@/app/adminHelpers";
import { EkowayMark } from "@/shared/components/EkowayMark";
import "./admin.css";
import type {
  CreatePromotionInput,
  CreateVoucherInput,
  Promotion,
  UpdatePromotionInput,
  UpdateVoucherInput,
  Voucher
} from "../offers/types";
import { RecordForm, RecordModal } from "@/shared/components/RecordModal";
import { useNotifications } from "@/shared/notifications";
import type {
  ActivityItem,
  AdminDashboardPayload,
  AdminMePayload,
  AdminResetPasswordInput,
  AdminUser,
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
} from "@/types";

const MfaCard = lazy(() =>
  import("../admin_users/components/TeamPanel").then((m) => ({ default: m.MfaCard }))
);
const TeamPanel = lazy(() =>
  import("../admin_users/components/TeamPanel").then((m) => ({ default: m.TeamPanel }))
);
const CatalogPanel = lazy(() =>
  import("../catalog/components/CatalogPanel").then((m) => ({ default: m.CatalogPanel }))
);
const CustomerPortalPanel = lazy(() =>
  import("../customer_portal/CustomerPortalPanel").then((m) => ({
    default: m.CustomerPortalPanel
  }))
);
const OperationsConsole = lazy(() =>
  import("./components/OperationsConsole").then((m) => ({ default: m.OperationsConsole }))
);
const InvoicesPanel = lazy(() =>
  import("../invoices/components/InvoicesPanel").then((m) => ({ default: m.InvoicesPanel }))
);
const OfferManagementPanel = lazy(() =>
  import("../offers/components/OfferManagementPanel").then((m) => ({
    default: m.OfferManagementPanel
  }))
);
const OrderControlPanel = lazy(() =>
  import("../orders/components/OrderControlPanel").then((m) => ({ default: m.OrderControlPanel }))
);
const PaymentManagementPanel = lazy(() =>
  import("../payments/components/PaymentManagementPanel").then((m) => ({
    default: m.PaymentManagementPanel
  }))
);
const PermissionsPanel = lazy(() =>
  import("../permissions/components/PermissionsPanel").then((m) => ({
    default: m.PermissionsPanel
  }))
);
const SalesPanel = lazy(() =>
  import("../sales/components/SalesPanel").then((m) => ({ default: m.SalesPanel }))
);
const SettingsPanel = lazy(() =>
  import("../settings/components/SettingsPanel").then((m) => ({ default: m.SettingsPanel }))
);
const SupportInboxPanel = lazy(() =>
  import("../support/components/SupportInboxPanel").then((m) => ({ default: m.SupportInboxPanel }))
);

type AdminViewProps = {
  activityFeed: ActivityItem[];
  activeRoleId: number | null;
  adminTab: AdminTab;
  adminUsers: AdminUser[];
  categories: Category[];
  currentAdmin: AdminMePayload | null;
  customerProfiles: CustomerPortalProfile[];
  dashboard: AdminDashboardPayload;
  demoMode: boolean;
  hasMoreCustomerProfiles: boolean;
  hasMoreActivity: boolean;
  hasMoreInvoices: boolean;
  hasMoreOrders: boolean;
  hasMoreSales: boolean;
  isChangePasswordOpen: boolean;
  isLoadingMoreActivity: boolean;
  isLoadingMoreCustomerProfiles: boolean;
  isLoadingMoreInvoices: boolean;
  isLoadingMoreOrders: boolean;
  isLoadingMoreSales: boolean;
  onBackToStore: () => void;
  onChangeOwnPassword: (input: ChangeOwnPasswordInput) => Promise<void>;
  onChangeTab: (tab: AdminTab) => void;
  onCloseChangePassword: () => void;
  onLoadMoreActivity: () => void;
  onCreateAdminOrder: (input: CreateOrderInput) => Promise<Order>;
  onCreateAdminUser: (input: CreateAdminUserInput) => Promise<AdminUser>;
  onCreateCategory: (input: CreateCategoryInput) => Promise<Category>;
  onCreateCustomerPortalProfile: (
    input: CreateCustomerPortalProfileInput
  ) => Promise<CustomerPortalProfile>;
  onCreateInvoiceFromOrder: (
    orderId: number,
    input: CreateInvoiceFromOrderInput
  ) => Promise<Invoice>;
  onCreateOrderReturn?: (orderId: number, input: CreateOrderReturnInput) => Promise<OrderReturn>;
  onCreatePayment: (input: CreatePaymentInput) => Promise<Payment>;
  onCreateProduct: (input: CreateProductInput) => Promise<Product>;
  onCreatePromotion: (input: CreatePromotionInput) => Promise<Promotion>;
  onCreateRole: (input: CreateRoleInput) => Promise<Role>;
  onCreateVoucher: (input: CreateVoucherInput) => Promise<Voucher>;
  onDeleteAdminOrder: (orderId: number) => Promise<void>;
  onDeleteCategory: (slug: string) => Promise<void>;
  onDeleteCustomerPortalProfile: (profileId: number) => Promise<void>;
  onDeletePayment: (paymentId: number) => Promise<void>;
  onDeleteProduct: (productId: number) => Promise<void>;
  onDeletePromotion: (promotionId: number) => Promise<void>;
  onDeleteRole: (roleId: number) => Promise<void>;
  onDeleteVoucher: (voucherId: number) => Promise<void>;
  onExportAutoCountInvoices: (input: AutoCountExportInput) => Promise<void>;
  onInspectOrderReturn?: (returnId: number, input: InspectOrderReturnInput) => Promise<OrderReturn>;
  onLogout: () => void;
  onLoadMoreCustomerProfiles: () => void;
  onLoadMoreInvoices: () => void;
  onLoadMoreOrders: () => void;
  onLoadMoreSales: () => void;
  onOpenChangePassword: () => void;
  onReconcilePayment: (paymentId: number) => Promise<GatewayReconciliationResult>;
  onRecordInvoicePayment: (invoiceId: number, input: RecordInvoicePaymentInput) => Promise<Invoice>;
  onRefreshCatalog: () => Promise<void>;
  onRefreshData: () => Promise<void>;
  onRefundPayment: (paymentId: number, input: RefundPaymentInput) => Promise<GatewayRefundResult>;
  onResolveStockException?: (
    exceptionId: number,
    input: ResolvePaymentStockExceptionInput
  ) => Promise<PaymentStockException>;
  onResetAdminUserMfa?: (userId: number) => Promise<void>;
  onResetAdminUserPassword: (userId: number, input: AdminResetPasswordInput) => Promise<void>;
  onSetAdminUserActive: (userId: number, input: SetAdminUserActiveInput) => Promise<AdminUser>;
  onUpdateAdminOrder: (orderId: number, input: CreateOrderInput) => Promise<Order>;
  onUpdateAdminUserProfile: (
    userId: number,
    input: UpdateAdminUserProfileInput
  ) => Promise<AdminUser>;
  onUpdateCategory: (slug: string, input: UpdateCategoryInput) => Promise<Category>;
  onUpdateCustomerPortalProfile: (
    profileId: number,
    input: UpdateCustomerPortalProfileInput
  ) => Promise<CustomerPortalProfile>;
  onUpdateInvoiceBilling: (invoiceId: number, input: UpdateInvoiceBillingInput) => Promise<Invoice>;
  onUpdatePayment: (paymentId: number, input: UpdatePaymentInput) => Promise<Payment>;
  onUpdateProduct: (productId: number, input: UpdateProductInput) => Promise<Product>;
  onUpdateProductStock: (productId: number, input: UpdateProductStockInput) => Promise<Product>;
  onUpdatePromotion: (promotionId: number, input: UpdatePromotionInput) => Promise<Promotion>;
  onUpdateOrderFulfillment: (orderId: number, input: UpdateOrderFulfillmentInput) => Promise<Order>;
  onUpdateRole: (roleId: number, input: UpdateRoleInput) => Promise<Role>;
  onUpdateRolePermission: (input: UpdateRolePagePermissionInput) => Promise<RolePagePermission>;
  onUpdateSalesDetails: (orderId: number, input: UpdateSalesDetailsInput) => Promise<SalesRecord>;
  onUpdateSalesStatus: (orderId: number, input: UpdateSalesStatusInput) => Promise<SalesRecord>;
  onUpdateSystemSetting: (key: string, input: UpdateSystemSettingInput) => Promise<SystemSetting>;
  onUpdateVoucher: (voucherId: number, input: UpdateVoucherInput) => Promise<Voucher>;
  onVoidInvoice: (invoiceId: number) => Promise<Invoice>;
  operationalInvoices: Invoice[];
  operationalOrders: Order[];
  orderReturns?: OrderReturn[];
  orders: Order[];
  ordersSearchQuery?: string;
  onOrdersSearchQueryChange?: (q: string) => void;
  payments: Payment[];
  stockExceptions?: PaymentStockException[];
  invoices: Invoice[];
  invoicesSearchQuery?: string;
  onInvoicesSearchQueryChange?: (q: string) => void;
  sales: SalesRecord[];
  salesSearchQuery?: string;
  onSalesSearchQueryChange?: (q: string) => void;
  customerProfilesSearchQuery?: string;
  onCustomerProfilesSearchQueryChange?: (q: string) => void;
  salesSummary: SalesSummaryPayload | null;
  systemSettings: SystemSetting[];
  permissions: PermissionsPayload | null;
  products: Product[];
  promotions: Promotion[];
  vouchers: Voucher[];
};

export function AdminView({
  activityFeed,
  activeRoleId,
  adminTab,
  adminUsers,
  categories,
  currentAdmin,
  customerProfiles,
  dashboard,
  demoMode,
  hasMoreCustomerProfiles,
  hasMoreActivity,
  hasMoreInvoices,
  hasMoreOrders,
  hasMoreSales,
  isChangePasswordOpen,
  isLoadingMoreActivity,
  isLoadingMoreCustomerProfiles,
  isLoadingMoreInvoices,
  isLoadingMoreOrders,
  isLoadingMoreSales,
  onBackToStore,
  onChangeOwnPassword,
  onChangeTab,
  onCloseChangePassword,
  onLoadMoreActivity,
  onCreateAdminOrder,
  onCreateAdminUser,
  onCreateCategory,
  onCreateCustomerPortalProfile,
  onCreateInvoiceFromOrder,
  onCreateOrderReturn,
  onCreatePayment,
  onCreateProduct,
  onCreatePromotion,
  onCreateRole,
  onCreateVoucher,
  onDeleteAdminOrder,
  onDeleteCategory,
  onDeleteCustomerPortalProfile,
  onDeletePayment,
  onDeleteProduct,
  onDeletePromotion,
  onDeleteRole,
  onDeleteVoucher,
  onExportAutoCountInvoices,
  onInspectOrderReturn,
  onLogout,
  onLoadMoreCustomerProfiles,
  onLoadMoreInvoices,
  onLoadMoreOrders,
  onLoadMoreSales,
  onOpenChangePassword,
  onReconcilePayment,
  onRecordInvoicePayment,
  onRefreshCatalog,
  onRefreshData,
  onRefundPayment,
  onResolveStockException,
  onResetAdminUserMfa,
  onResetAdminUserPassword,
  onSetAdminUserActive,
  onUpdateAdminOrder,
  onUpdateAdminUserProfile,
  onUpdateCategory,
  onUpdateCustomerPortalProfile,
  onUpdateInvoiceBilling,
  onUpdatePayment,
  onUpdateProduct,
  onUpdateProductStock,
  onUpdatePromotion,
  onUpdateOrderFulfillment,
  onUpdateRole,
  onUpdateRolePermission,
  onUpdateSalesDetails,
  onUpdateSalesStatus,
  onUpdateSystemSetting,
  onUpdateVoucher,
  onVoidInvoice,
  operationalInvoices,
  operationalOrders,
  orderReturns = [],
  orders,
  ordersSearchQuery,
  onOrdersSearchQueryChange,
  payments,
  stockExceptions = [],
  invoices,
  invoicesSearchQuery,
  onInvoicesSearchQueryChange,
  sales,
  salesSearchQuery,
  onSalesSearchQueryChange,
  customerProfilesSearchQuery,
  onCustomerProfilesSearchQueryChange,
  salesSummary,
  systemSettings,
  permissions,
  products,
  promotions,
  vouchers
}: AdminViewProps) {
  const { notify, notifyError } = useNotifications();
  const [permissionEditorRoleId, setPermissionEditorRoleId] = useState<number | null>(activeRoleId);
  const [selectedOrderIdsFilter, setSelectedOrderIdsFilter] = useState<number[] | null>(null);
  const [changePasswordForm, setChangePasswordForm] = useState<ChangeOwnPasswordFormValues>({
    current_password: "",
    new_password: "",
    confirm_password: ""
  });
  const [isSavingChangePassword, setIsSavingChangePassword] = useState(false);
  const [isMfaModalOpen, setIsMfaModalOpen] = useState(false);
  const [mfaStatusVersion, setMfaStatusVersion] = useState(0);
  const [isRefreshingData, setIsRefreshingData] = useState(false);
  const [teamLogQuery, setTeamLogQuery] = useState("");
  const activeRole =
    currentAdmin?.role ?? permissions?.roles.find((role) => role.id === activeRoleId) ?? null;
  const allowWrite = !demoMode;
  const canCreateCatalog =
    allowWrite && canAccess(permissions, activeRoleId, "admin-catalog", "create");
  const canReadCatalog = demoMode || canAccess(permissions, activeRoleId, "admin-catalog", "read");
  const canReadInventory =
    demoMode || canReadCatalog || canAccess(permissions, activeRoleId, "admin-inventory", "read");
  const canUpdateCatalog =
    allowWrite && canAccess(permissions, activeRoleId, "admin-catalog", "update");
  const canUpdateInventory =
    allowWrite &&
    (canUpdateCatalog || canAccess(permissions, activeRoleId, "admin-inventory", "update"));
  const canDeleteCatalog =
    allowWrite && canAccess(permissions, activeRoleId, "admin-catalog", "delete");
  const canCreateCustomers =
    allowWrite && canAccess(permissions, activeRoleId, "admin-customers", "create");
  const canUpdateCustomers =
    allowWrite && canAccess(permissions, activeRoleId, "admin-customers", "update");
  const canDeleteCustomers =
    allowWrite && canAccess(permissions, activeRoleId, "admin-customers", "delete");
  const canReadSupport = demoMode || canAccess(permissions, activeRoleId, "admin-support", "read");
  const canUpdateSupport =
    allowWrite && canAccess(permissions, activeRoleId, "admin-support", "update");
  const canReadOrders = demoMode || canAccess(permissions, activeRoleId, "admin-orders", "read");
  const canReadFulfillment =
    demoMode || canReadOrders || canAccess(permissions, activeRoleId, "admin-fulfillment", "read");
  const canCreateOrders =
    allowWrite && canAccess(permissions, activeRoleId, "admin-orders", "create");
  const canUpdateOrders =
    allowWrite && canAccess(permissions, activeRoleId, "admin-orders", "update");
  const canUpdateFulfillment =
    allowWrite &&
    (canUpdateOrders || canAccess(permissions, activeRoleId, "admin-fulfillment", "update"));
  const canDeleteOrders =
    allowWrite && canAccess(permissions, activeRoleId, "admin-orders", "delete");
  const canReadPayments =
    demoMode || canAccess(permissions, activeRoleId, "admin-payments", "read");
  const canCreatePayments =
    allowWrite && canAccess(permissions, activeRoleId, "admin-payments", "create");
  const canUpdatePayments =
    allowWrite && canAccess(permissions, activeRoleId, "admin-payments", "update");
  const canDeletePayments =
    allowWrite && canAccess(permissions, activeRoleId, "admin-payments", "delete");
  const canReadSales = demoMode || canAccess(permissions, activeRoleId, "admin-sales", "read");
  const canUpdateSales =
    allowWrite && canAccess(permissions, activeRoleId, "admin-sales", "update");
  const canCreateInvoices =
    allowWrite && canAccess(permissions, activeRoleId, "admin-invoices", "create");
  const canUpdateInvoices =
    allowWrite && canAccess(permissions, activeRoleId, "admin-invoices", "update");
  const canUpdateSettings =
    allowWrite && canAccess(permissions, activeRoleId, "admin-settings", "update");
  const canCreateCampaigns =
    allowWrite && canAccess(permissions, activeRoleId, "admin-campaigns", "create");
  const canUpdateCampaigns =
    allowWrite && canAccess(permissions, activeRoleId, "admin-campaigns", "update");
  const canDeleteCampaigns =
    allowWrite && canAccess(permissions, activeRoleId, "admin-campaigns", "delete");
  const canCreateAdminUsers =
    allowWrite && canAccess(permissions, activeRoleId, "admin-permissions", "create");

  const handleRefreshData = async () => {
    if (demoMode || isRefreshingData) return;
    setIsRefreshingData(true);
    try {
      await onRefreshData();
    } finally {
      setIsRefreshingData(false);
    }
  };
  const canUpdateAdminUsers =
    allowWrite && canAccess(permissions, activeRoleId, "admin-permissions", "update");
  const canDeleteAdminUsers =
    allowWrite && canAccess(permissions, activeRoleId, "admin-permissions", "delete");

  const resetChangePasswordForm = () => {
    setChangePasswordForm({
      current_password: "",
      new_password: "",
      confirm_password: ""
    });
  };

  const closeChangePasswordModal = () => {
    resetChangePasswordForm();
    onCloseChangePassword();
  };

  const [prevIsChangePasswordOpen, setPrevIsChangePasswordOpen] = useState(isChangePasswordOpen);
  if (prevIsChangePasswordOpen !== isChangePasswordOpen) {
    setPrevIsChangePasswordOpen(isChangePasswordOpen);
    if (!isChangePasswordOpen) {
      resetChangePasswordForm();
    }
  }

  const handleChangeOwnPassword = async () => {
    setIsSavingChangePassword(true);

    try {
      await onChangeOwnPassword({
        current_password: changePasswordForm.current_password,
        new_password: changePasswordForm.new_password
      });
      resetChangePasswordForm();
      onCloseChangePassword();
      notify({
        severity: "success",
        title: "Password changed",
        message: "Your password was changed successfully.",
        scope: "admin-account",
        dedupeKey: "admin-account:password:success"
      });
    } catch (error) {
      notifyError(error, {
        operation: "change own password",
        scope: "admin-account",
        dedupeKey: "admin-account:password:error"
      });
    } finally {
      setIsSavingChangePassword(false);
    }
  };

  const adminTabGroups: AdminTabGroup[] = [
    "Operations",
    "Commerce",
    "Catalog & Care",
    "Administration"
  ];

  const filteredActivityFeed = useMemo(() => {
    const query = teamLogQuery.trim().toLocaleLowerCase();
    if (!query) {
      return activityFeed;
    }

    return activityFeed.filter(
      (item) =>
        item.happened_at.toLocaleLowerCase().includes(query) ||
        item.detail.toLocaleLowerCase().includes(query)
    );
  }, [activityFeed, teamLogQuery]);

  const effectivePermissionEditorRoleId =
    !permissions || permissions.roles.length === 0
      ? permissionEditorRoleId
      : permissionEditorRoleId !== null &&
          permissions.roles.some((role) => role.id === permissionEditorRoleId)
        ? permissionEditorRoleId
        : permissions.roles[0].id;

  const readableTabs = useMemo(
    () =>
      adminTabs.filter((item) => demoMode || canAccessTab(permissions, activeRoleId, item, "read")),
    [activeRoleId, demoMode, permissions]
  );
  const currentTabConfig = adminTabs.find((item) => item.tab === adminTab);
  const canReadCurrentTab = Boolean(
    currentTabConfig &&
    (demoMode || canAccessTab(permissions, activeRoleId, currentTabConfig, "read"))
  );

  useEffect(() => {
    if (demoMode || !permissions) {
      return;
    }

    if (canReadCurrentTab) {
      return;
    }

    const nextTab = readableTabs[0];
    if (nextTab && nextTab.tab !== adminTab) {
      onChangeTab(nextTab.tab);
    }
  }, [adminTab, canReadCurrentTab, demoMode, onChangeTab, permissions, readableTabs]);

  return (
    <main className="admin-layout">
      <aside className="admin-sidebar no-print">
        <div className="admin-brand">
          <EkowayMark compact />
          <div>
            <p className="eyebrow">Ekoway Hardware · 永光五金</p>
            <h1>Ekoway Console</h1>
          </div>
        </div>

        <nav className="admin-nav" aria-label="Admin">
          {adminTabGroups.map((group) => {
            const groupTabs = adminTabs.filter((item) => item.group === group);
            if (groupTabs.length === 0) {
              return null;
            }

            return (
              <Fragment key={group}>
                <span className="admin-nav-group">{group}</span>
                {groupTabs.map((item) => {
                  const { tab, label } = item;
                  const canReadTab =
                    demoMode || canAccessTab(permissions, activeRoleId, item, "read");

                  return (
                    <button
                      aria-current={adminTab === tab ? "page" : undefined}
                      key={tab}
                      className={`admin-nav-item ${adminTab === tab ? "active" : ""}`}
                      disabled={!canReadTab}
                      onClick={() => onChangeTab(tab)}
                      type="button"
                    >
                      <span>{label}</span>
                      {!canReadTab ? <small>Locked</small> : null}
                    </button>
                  );
                })}
              </Fragment>
            );
          })}
        </nav>

        <div className="sidebar-card">
          <p className="eyebrow">{demoMode ? "Demo mode" : "Signed in"}</p>
          <h3>{currentAdmin?.user.display_name ?? "Read-only demo"}</h3>
          <p>{activeRole?.name ?? "Fallback data"} access</p>
          <p>{activeRole?.description ?? "The API is unreachable, so live writes are disabled."}</p>
          {activeRole?.is_super_admin ? (
            <span className="status-pill live">Ultimate access</span>
          ) : null}
          {demoMode ? <span className="status-pill warning">Fallback</span> : null}
          {!demoMode ? (
            <>
              <button className="outline-button" onClick={onOpenChangePassword} type="button">
                Change Password
              </button>
              <button
                className="outline-button"
                onClick={() => setIsMfaModalOpen(true)}
                type="button"
              >
                Two-Factor Auth
              </button>
            </>
          ) : null}
        </div>

        <button className="outline-button" onClick={onBackToStore} type="button">
          Back to Storefront
        </button>
        {!demoMode ? (
          <button className="outline-button" onClick={onLogout} type="button">
            Logout
          </button>
        ) : null}
      </aside>

      <section className="admin-main">
        <div className="admin-mobile-account-bar no-print">
          <div className="admin-mobile-account-identity">
            <strong>{currentAdmin?.user.display_name ?? "Read-only demo"}</strong>
            <span>
              {activeRole?.name ?? "Fallback data"}
              {demoMode ? " · Fallback" : ""}
            </span>
          </div>
          <div className="admin-mobile-account-actions">
            {!demoMode ? (
              <>
                <button className="outline-button" onClick={onOpenChangePassword} type="button">
                  Password
                </button>
                <button
                  className="outline-button"
                  onClick={() => setIsMfaModalOpen(true)}
                  type="button"
                >
                  2FA
                </button>
              </>
            ) : null}
            <button className="outline-button" onClick={onBackToStore} type="button">
              Storefront
            </button>
            {!demoMode ? (
              <button className="outline-button" onClick={onLogout} type="button">
                Log out
              </button>
            ) : null}
          </div>
        </div>

        {adminTab !== "overview" ? (
          <header className="admin-topbar no-print">
            <div>
              <p className="eyebrow">Store operations</p>
              <h2>{adminTabs.find((item) => item.tab === adminTab)?.label}</h2>
            </div>
            <div className="admin-actions">
              <button
                className="solid-button"
                disabled={demoMode || isRefreshingData}
                onClick={() => void handleRefreshData()}
                type="button"
              >
                {isRefreshingData ? "Refreshing..." : "Refresh data"}
              </button>
            </div>
          </header>
        ) : null}

        {demoMode && adminTab !== "overview" ? (
          <p className="admin-demo-banner no-print">
            API unreachable. Showing fallback admin data with write controls disabled.
          </p>
        ) : null}

        <Suspense
          fallback={
            <div className="admin-panel-skeleton" role="status" aria-live="polite">
              Loading workspace…
            </div>
          }
        >
          {!demoMode && readableTabs.length === 0 ? (
            <section className="admin-section active">
              <article className="dashboard-panel">
                <p className="eyebrow">Access restricted</p>
                <h3>No workspace tabs assigned to your role</h3>
                <p>
                  Your administrator role currently has no readable workspace pages. Ask a Super
                  Admin to grant page access or return to the storefront.
                </p>
              </article>
            </section>
          ) : null}

          {adminTab === "overview" && canReadCurrentTab ? (
            <OperationsConsole
              activity={activityFeed}
              canCreateOrders={canCreateOrders}
              canReadOrders={canReadFulfillment}
              canReadPayments={canReadPayments}
              canRefresh={!demoMode && !isRefreshingData}
              canUpdateOrders={canUpdateFulfillment}
              dashboard={dashboard}
              demoMode={demoMode}
              onOpenFulfillment={canReadFulfillment ? () => onChangeTab("fulfillment") : undefined}
              onOpenOrders={
                canReadOrders
                  ? () => {
                      onOrdersSearchQueryChange?.("");
                      setSelectedOrderIdsFilter(null);
                      onChangeTab("orders");
                    }
                  : undefined
              }
              onOpenPayments={canReadPayments ? () => onChangeTab("payments") : undefined}
              onOpenSelectedOrders={
                canReadOrders
                  ? (orderIds) => {
                      onOrdersSearchQueryChange?.("");
                      setSelectedOrderIdsFilter(orderIds);
                      onChangeTab("orders");
                    }
                  : undefined
              }
              onRefresh={() => void handleRefreshData()}
              onUpdateOrderFulfillment={onUpdateOrderFulfillment}
              orderReturns={orderReturns}
              orders={operationalOrders}
              payments={payments}
              stockExceptions={stockExceptions}
            />
          ) : null}

          {adminTab === "inventory" && canReadCurrentTab ? (
            <CatalogPanel
              canCreate={canCreateCatalog}
              canDelete={canDeleteCatalog}
              canUpdate={canUpdateInventory}
              canUpdateProduct={canUpdateCatalog}
              canUpdateStock={canUpdateInventory}
              categories={categories}
              onCreateCategory={onCreateCategory}
              onCreateProduct={onCreateProduct}
              onDeleteCategory={onDeleteCategory}
              onDeleteProduct={onDeleteProduct}
              onRefreshCatalog={onRefreshCatalog}
              onSwitchTab={canReadCatalog ? onChangeTab : undefined}
              onUpdateCategory={onUpdateCategory}
              onUpdateProduct={onUpdateProduct}
              onUpdateProductStock={onUpdateProductStock}
              products={products}
              variant="inventory"
            />
          ) : null}

          {adminTab === "fulfillment" && canReadCurrentTab ? (
            <OrderControlPanel
              canCreate={canCreateOrders}
              canDelete={canDeleteOrders}
              canInspectReturns={canUpdateFulfillment || canUpdateInventory}
              canSwitchToOrdersOrFulfillment={canReadOrders}
              canSwitchToSales={canReadSales}
              canUpdate={canUpdateFulfillment}
              canUpdateFulfillment={canUpdateFulfillment}
              canUpdateOrder={canUpdateOrders}
              hasMore={hasMoreOrders}
              isLoadingMore={isLoadingMoreOrders}
              onClearSelectedOrderIdsFilter={() => setSelectedOrderIdsFilter(null)}
              onCreateOrder={onCreateAdminOrder}
              onCreateOrderReturn={onCreateOrderReturn}
              onDeleteOrder={onDeleteAdminOrder}
              onInspectOrderReturn={onInspectOrderReturn}
              onLoadMore={onLoadMoreOrders}
              onSearchQueryChange={onOrdersSearchQueryChange}
              onSwitchTab={onChangeTab}
              onUpdateOrder={onUpdateAdminOrder}
              onUpdateFulfillment={onUpdateOrderFulfillment}
              orderReturns={orderReturns}
              orders={orders}
              products={products}
              searchQuery={ordersSearchQuery}
              selectedOrderIdsFilter={selectedOrderIdsFilter}
              variant="fulfillment"
            />
          ) : null}

          {adminTab === "campaigns" && canReadCurrentTab ? (
            <OfferManagementPanel
              canCreate={canCreateCampaigns}
              canDelete={canDeleteCampaigns}
              canUpdate={canUpdateCampaigns}
              demoMode={demoMode}
              onCreatePromotion={onCreatePromotion}
              onCreateVoucher={onCreateVoucher}
              onDeletePromotion={onDeletePromotion}
              onDeleteVoucher={onDeleteVoucher}
              onUpdatePromotion={onUpdatePromotion}
              onUpdateVoucher={onUpdateVoucher}
              promotions={promotions}
              vouchers={vouchers}
            />
          ) : null}

          {adminTab === "catalog" && canReadCurrentTab ? (
            <CatalogPanel
              canCreate={canCreateCatalog}
              canDelete={canDeleteCatalog}
              canUpdate={canUpdateCatalog}
              canUpdateProduct={canUpdateCatalog}
              canUpdateStock={canUpdateInventory}
              categories={categories}
              onCreateCategory={onCreateCategory}
              onCreateProduct={onCreateProduct}
              onDeleteCategory={onDeleteCategory}
              onDeleteProduct={onDeleteProduct}
              onRefreshCatalog={onRefreshCatalog}
              onSwitchTab={canReadInventory ? onChangeTab : undefined}
              onUpdateCategory={onUpdateCategory}
              onUpdateProduct={onUpdateProduct}
              onUpdateProductStock={onUpdateProductStock}
              products={products}
            />
          ) : null}

          {adminTab === "customers" && canReadCurrentTab ? (
            <CustomerPortalPanel
              canCreate={canCreateCustomers}
              canDelete={canDeleteCustomers}
              canUpdate={canUpdateCustomers}
              hasMore={hasMoreCustomerProfiles}
              isLoadingMore={isLoadingMoreCustomerProfiles}
              onCreateCustomerPortalProfile={onCreateCustomerPortalProfile}
              onDeleteCustomerPortalProfile={onDeleteCustomerPortalProfile}
              onLoadMore={onLoadMoreCustomerProfiles}
              onSearchQueryChange={onCustomerProfilesSearchQueryChange}
              onUpdateCustomerPortalProfile={onUpdateCustomerPortalProfile}
              orders={operationalOrders}
              profiles={customerProfiles}
              searchQuery={customerProfilesSearchQuery}
            />
          ) : null}

          {adminTab === "support" && canReadCurrentTab && canReadSupport ? (
            <SupportInboxPanel
              canUpdate={canUpdateSupport}
              currentAdminUserId={currentAdmin?.user.id ?? null}
            />
          ) : null}

          {adminTab === "orders" && canReadCurrentTab ? (
            <OrderControlPanel
              canCreate={canCreateOrders}
              canDelete={canDeleteOrders}
              canInspectReturns={canUpdateFulfillment || canUpdateInventory}
              canSwitchToOrdersOrFulfillment={canReadFulfillment}
              canSwitchToSales={canReadSales}
              canUpdate={canUpdateOrders}
              canUpdateFulfillment={canUpdateFulfillment}
              canUpdateOrder={canUpdateOrders}
              hasMore={hasMoreOrders}
              isLoadingMore={isLoadingMoreOrders}
              onClearSelectedOrderIdsFilter={() => setSelectedOrderIdsFilter(null)}
              onCreateOrder={onCreateAdminOrder}
              onCreateOrderReturn={onCreateOrderReturn}
              onDeleteOrder={onDeleteAdminOrder}
              onInspectOrderReturn={onInspectOrderReturn}
              onLoadMore={onLoadMoreOrders}
              onSearchQueryChange={onOrdersSearchQueryChange}
              onSwitchTab={onChangeTab}
              onUpdateOrder={onUpdateAdminOrder}
              onUpdateFulfillment={onUpdateOrderFulfillment}
              orderReturns={orderReturns}
              orders={orders}
              products={products}
              searchQuery={ordersSearchQuery}
              selectedOrderIdsFilter={selectedOrderIdsFilter}
            />
          ) : null}

          {adminTab === "payments" && canReadCurrentTab ? (
            <PaymentManagementPanel
              canCreate={canCreatePayments}
              canDelete={canDeletePayments}
              canUpdate={canUpdatePayments}
              onCreatePayment={onCreatePayment}
              onDeletePayment={onDeletePayment}
              onReconcilePayment={onReconcilePayment}
              onRefundPayment={onRefundPayment}
              onResolveStockException={onResolveStockException}
              onUpdatePayment={onUpdatePayment}
              orders={operationalOrders}
              payments={payments}
              stockExceptions={stockExceptions}
            />
          ) : null}

          {adminTab === "sales" && canReadCurrentTab ? (
            <SalesPanel
              canUpdate={canUpdateSales}
              hasMore={hasMoreSales}
              isLoadingMore={isLoadingMoreSales}
              onLoadMore={onLoadMoreSales}
              onSearchQueryChange={onSalesSearchQueryChange}
              onUpdateSalesDetails={onUpdateSalesDetails}
              onUpdateSalesStatus={onUpdateSalesStatus}
              sales={sales}
              searchQuery={salesSearchQuery}
              summary={salesSummary}
            />
          ) : null}

          {adminTab === "invoices" && canReadCurrentTab ? (
            <InvoicesPanel
              allInvoices={operationalInvoices}
              canCreate={canCreateInvoices}
              canUpdate={canUpdateInvoices}
              hasMore={hasMoreInvoices}
              invoices={invoices}
              isLoadingMore={isLoadingMoreInvoices}
              onCreateInvoiceFromOrder={onCreateInvoiceFromOrder}
              onExportAutoCountInvoices={onExportAutoCountInvoices}
              onLoadMore={onLoadMoreInvoices}
              onRecordInvoicePayment={onRecordInvoicePayment}
              onSearchQueryChange={onInvoicesSearchQueryChange}
              onUpdateInvoiceBilling={onUpdateInvoiceBilling}
              onVoidInvoice={onVoidInvoice}
              orders={operationalOrders}
              searchQuery={invoicesSearchQuery}
              settings={systemSettings}
            />
          ) : null}

          {adminTab === "settings" && canReadCurrentTab ? (
            <SettingsPanel
              canUpdate={canUpdateSettings}
              onUpdateSetting={onUpdateSystemSetting}
              settings={systemSettings}
            />
          ) : null}

          {adminTab === "permissions" && canReadCurrentTab ? (
            <>
              <PermissionsPanel
                activeRoleId={effectivePermissionEditorRoleId}
                actorIsSuperAdmin={!demoMode && Boolean(activeRole?.is_super_admin)}
                actorRoleId={demoMode ? null : activeRoleId}
                canCreate={canCreateAdminUsers}
                canDelete={canDeleteAdminUsers}
                canUpdate={canUpdateAdminUsers}
                onChangeRole={setPermissionEditorRoleId}
                onCreateRole={onCreateRole}
                onDeleteRole={onDeleteRole}
                onUpdateRole={onUpdateRole}
                onUpdateRolePermission={onUpdateRolePermission}
                permissions={permissions}
              />
              <TeamPanel
                actorRoleId={demoMode ? null : activeRoleId}
                canCreate={canCreateAdminUsers}
                canResetMfa={!demoMode && Boolean(activeRole?.is_super_admin)}
                canUpdate={canUpdateAdminUsers}
                currentUserId={currentAdmin?.user.id ?? -1}
                demoMode={demoMode}
                mfaStatusVersion={mfaStatusVersion}
                onCreateUser={onCreateAdminUser}
                onMfaChanged={() => setMfaStatusVersion((version) => version + 1)}
                onResetUserMfa={onResetAdminUserMfa}
                onResetUserPassword={onResetAdminUserPassword}
                onSetUserActive={onSetAdminUserActive}
                onUpdateUserProfile={onUpdateAdminUserProfile}
                permissions={permissions}
                roles={permissions?.roles ?? []}
                users={adminUsers}
              />
            </>
          ) : null}

          {adminTab === "team-log" && canReadCurrentTab ? (
            <section className="dashboard-panel activity-feed" aria-labelledby="team-log-title">
              <div className="panel-header">
                <div>
                  <p className="eyebrow">Recent activity</p>
                  <h3 id="team-log-title">Team log</h3>
                </div>
                <span className="status-pill">
                  {filteredActivityFeed.length}{" "}
                  {filteredActivityFeed.length === 1 ? "event" : "events"}
                </span>
              </div>

              <div className="management-table-toolbar">
                <label className="management-table-search">
                  <span className="sr-only">Search team log</span>
                  <input
                    aria-label="Search team log"
                    onChange={(event) => setTeamLogQuery(event.target.value)}
                    placeholder="Filter activity by time or action..."
                    type="search"
                    value={teamLogQuery}
                  />
                </label>
                <span className="management-table-summary">
                  {teamLogQuery.trim()
                    ? `${filteredActivityFeed.length} of ${activityFeed.length} loaded`
                    : `${activityFeed.length} loaded`}
                </span>
              </div>

              <div className="activity-list">
                {filteredActivityFeed.length > 0 ? (
                  filteredActivityFeed.map((item, index) => (
                    <div
                      className="activity-log-row"
                      key={`${item.happened_at}-${item.detail}-${index}`}
                    >
                      <strong className="activity-log-time">{item.happened_at}</strong>
                      <span className="activity-log-detail">{item.detail}</span>
                    </div>
                  ))
                ) : activityFeed.length > 0 ? (
                  <p>No activity events match “{teamLogQuery.trim()}”.</p>
                ) : (
                  <p>No team activity has been recorded yet.</p>
                )}
              </div>

              {hasMoreActivity ? (
                <div className="table-pagination-actions">
                  <span className="table-pagination-count">
                    Showing {filteredActivityFeed.length} of {activityFeed.length} loaded
                  </span>
                  <button
                    type="button"
                    className="outline-button"
                    disabled={isLoadingMoreActivity}
                    onClick={onLoadMoreActivity}
                  >
                    {isLoadingMoreActivity ? "Loading..." : "Load more"}
                  </button>
                </div>
              ) : null}
            </section>
          ) : null}
        </Suspense>
      </section>

      <RecordModal
        eyebrow="Account security"
        isOpen={isMfaModalOpen && !demoMode}
        onClose={() => setIsMfaModalOpen(false)}
        title="Two-Factor Authentication"
      >
        <Suspense fallback={<div className="admin-panel-skeleton">Loading security controls…</div>}>
          <MfaCard
            onChanged={() => setMfaStatusVersion((version) => version + 1)}
            statusVersion={mfaStatusVersion}
          />
        </Suspense>
      </RecordModal>

      <RecordModal
        eyebrow="Account security"
        isBusy={isSavingChangePassword}
        isOpen={isChangePasswordOpen}
        onClose={closeChangePasswordModal}
        title="Change Password"
      >
        <RecordForm
          fields={changePasswordFields}
          isSubmitting={isSavingChangePassword}
          onCancel={closeChangePasswordModal}
          onChange={setChangePasswordForm}
          onSubmit={() => void handleChangeOwnPassword()}
          submitLabel="Change Password"
          values={changePasswordForm}
        />
      </RecordModal>
    </main>
  );
}
