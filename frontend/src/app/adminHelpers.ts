import { PAGE_REGISTRY } from "../data/pageRegistry";
import type { Order } from "../modules/orders/types";
import type { RecordFormField } from "../shared/components/RecordModal";
import type {
  AdminAuthPayload,
  AdminMePayload,
  ChangeOwnPasswordInput,
  PermissionsPayload,
  Role,
  RolePagePermission
} from "../types";

export type AdminAuthState =
  "checking" | "unauthenticated" | "mfa-challenge" | "authenticated" | "demo";
export type AdminTab =
  | "overview"
  | "team-log"
  | "inventory"
  | "fulfillment"
  | "campaigns"
  | "catalog"
  | "customers"
  | "support"
  | "orders"
  | "payments"
  | "sales"
  | "invoices"
  | "settings"
  | "permissions";

export type AdminTabGroup = "Operations" | "Commerce" | "Catalog & Care" | "Administration";

export type ChangeOwnPasswordFormValues = ChangeOwnPasswordInput & {
  confirm_password: string;
};

export type PermissionAction = "create" | "read" | "update" | "delete";
export type AdminAuthSnapshot = AdminAuthPayload | AdminMePayload;

export type AdminTabConfig = {
  tab: AdminTab;
  label: string;
  pageSlug: string;
  altPageSlug?: string;
  group: AdminTabGroup;
};

export const adminTabs: AdminTabConfig[] = [
  { tab: "overview", label: "Overview", pageSlug: "admin-overview", group: "Operations" },
  {
    tab: "fulfillment",
    label: "Fulfillment",
    pageSlug: "admin-orders",
    altPageSlug: "admin-fulfillment",
    group: "Operations"
  },
  {
    tab: "inventory",
    label: "Inventory",
    pageSlug: "admin-catalog",
    altPageSlug: "admin-inventory",
    group: "Operations"
  },
  { tab: "team-log", label: "Team Log", pageSlug: "admin-overview", group: "Operations" },
  { tab: "orders", label: "Orders", pageSlug: "admin-orders", group: "Commerce" },
  { tab: "sales", label: "Sales", pageSlug: "admin-sales", group: "Commerce" },
  { tab: "payments", label: "Payments", pageSlug: "admin-payments", group: "Commerce" },
  { tab: "invoices", label: "Invoices", pageSlug: "admin-invoices", group: "Commerce" },
  { tab: "catalog", label: "Catalog", pageSlug: "admin-catalog", group: "Catalog & Care" },
  { tab: "campaigns", label: "Campaigns", pageSlug: "admin-campaigns", group: "Catalog & Care" },
  { tab: "customers", label: "Customers", pageSlug: "admin-customers", group: "Catalog & Care" },
  { tab: "support", label: "Support", pageSlug: "admin-support", group: "Catalog & Care" },
  { tab: "settings", label: "Settings", pageSlug: "admin-settings", group: "Administration" },
  {
    tab: "permissions",
    label: "Permissions",
    pageSlug: "admin-permissions",
    group: "Administration"
  }
];

export const changePasswordFields: RecordFormField<ChangeOwnPasswordFormValues>[] = [
  {
    name: "current_password",
    label: "Current password",
    type: "password",
    autoComplete: "current-password",
    required: true
  },
  {
    name: "new_password",
    label: "New password",
    type: "password",
    autoComplete: "new-password",
    required: true,
    minLength: 8,
    helpText: "Minimum 8 characters."
  },
  {
    name: "confirm_password",
    label: "Confirm new password",
    type: "password",
    autoComplete: "new-password",
    required: true,
    validate: (value, values) => (value !== values.new_password ? "Passwords do not match." : null)
  }
];

export function emptyPermission(roleId: number, pageId: number): RolePagePermission {
  return {
    role_id: roleId,
    page_id: pageId,
    can_create: false,
    can_read: false,
    can_update: false,
    can_delete: false
  };
}

export function getRolePermission(
  permissions: PermissionsPayload | null,
  roleId: number | null,
  pageSlug: string
): RolePagePermission | null {
  if (!permissions || roleId === null) {
    return null;
  }

  const role = permissions.roles.find((item) => item.id === roleId);
  const page = permissions.pages.find((item) => item.slug === pageSlug);

  if (!role || !page) {
    return null;
  }

  if (role.is_super_admin) {
    return {
      role_id: role.id,
      page_id: page.id,
      can_create: true,
      can_read: true,
      can_update: true,
      can_delete: true
    };
  }

  return (
    permissions.permissions.find((item) => item.role_id === role.id && item.page_id === page.id) ??
    emptyPermission(role.id, page.id)
  );
}

export function orderTotalCents(order: Pick<Order, "subtotal_cents" | "total_cents">): number {
  return order.total_cents ?? order.subtotal_cents;
}

export function permissionsFromAuth(auth: AdminAuthSnapshot): PermissionsPayload {
  return {
    roles: [auth.role],
    pages: auth.pages.length > 0 ? auth.pages : PAGE_REGISTRY,
    permissions: auth.permissions
  };
}

export function canAccess(
  permissions: PermissionsPayload | null,
  roleId: number | null,
  pageSlug: string,
  action: PermissionAction
): boolean {
  const permission = getRolePermission(permissions, roleId, pageSlug);

  if (!permission) {
    return false;
  }

  if (action === "create") {
    return permission.can_create;
  }

  if (action === "update") {
    return permission.can_update;
  }

  if (action === "delete") {
    return permission.can_delete;
  }

  return permission.can_read;
}

export function canAccessTab(
  permissions: PermissionsPayload | null,
  roleId: number | null,
  tabConfig: Pick<AdminTabConfig, "pageSlug" | "altPageSlug">,
  action: PermissionAction = "read"
): boolean {
  return (
    canAccess(permissions, roleId, tabConfig.pageSlug, action) ||
    Boolean(tabConfig.altPageSlug && canAccess(permissions, roleId, tabConfig.altPageSlug, action))
  );
}

export function applyPermissionUpdate(
  payload: PermissionsPayload,
  permission: RolePagePermission
): PermissionsPayload {
  const existing = payload.permissions.some(
    (item) => item.role_id === permission.role_id && item.page_id === permission.page_id
  );

  return {
    ...payload,
    permissions: existing
      ? payload.permissions.map((item) =>
          item.role_id === permission.role_id && item.page_id === permission.page_id
            ? permission
            : item
        )
      : [...payload.permissions, permission]
  };
}

export function isRoleSubsetOfActor(
  permissions: PermissionsPayload | null,
  actorRoleId: number | null,
  targetRoleId: number | null
): boolean {
  if (!permissions || actorRoleId === null || targetRoleId === null) {
    return false;
  }

  const actorRole = permissions.roles.find((role) => role.id === actorRoleId);
  const targetRole = permissions.roles.find((role) => role.id === targetRoleId);
  if (!actorRole || !targetRole) {
    return false;
  }

  if (actorRole.is_super_admin) {
    return true;
  }
  if (targetRole.is_super_admin) {
    return false;
  }

  return permissions.pages.every((page) => {
    const actorPerm =
      permissions.permissions.find(
        (item) => item.role_id === actorRoleId && item.page_id === page.id
      ) ?? emptyPermission(actorRoleId, page.id);
    const targetPerm =
      permissions.permissions.find(
        (item) => item.role_id === targetRoleId && item.page_id === page.id
      ) ?? emptyPermission(targetRoleId, page.id);

    return (
      (!targetPerm.can_create || actorPerm.can_create) &&
      (!targetPerm.can_read || actorPerm.can_read) &&
      (!targetPerm.can_update || actorPerm.can_update) &&
      (!targetPerm.can_delete || actorPerm.can_delete)
    );
  });
}

export function canManageRole(
  permissions: PermissionsPayload | null,
  actorRoleId: number | null,
  targetRoleId: number | null
): boolean {
  if (!permissions || actorRoleId === null || targetRoleId === null) {
    return false;
  }

  const actorRole = permissions.roles.find((role) => role.id === actorRoleId);
  const targetRole = permissions.roles.find((role) => role.id === targetRoleId);
  if (!actorRole || !targetRole || targetRole.is_super_admin) {
    return false;
  }

  if (actorRole.is_super_admin) {
    return true;
  }

  if (targetRole.id === actorRole.id) {
    return false;
  }

  return isRoleSubsetOfActor(permissions, actorRoleId, targetRoleId);
}

export function canManageAdminUser(
  permissions: PermissionsPayload | null,
  actorRoleId: number | null,
  targetRoleId: number | null
): boolean {
  return isRoleSubsetOfActor(permissions, actorRoleId, targetRoleId);
}

export function assignableRolesForActor(
  permissions: PermissionsPayload | null,
  actorRoleId: number | null
): Role[] {
  if (!permissions || actorRoleId === null) {
    return [];
  }

  const actorRole = permissions.roles.find((role) => role.id === actorRoleId);
  if (!actorRole) {
    return [];
  }

  if (actorRole.is_super_admin) {
    return permissions.roles;
  }

  return permissions.roles.filter(
    (role) => !role.is_super_admin && isRoleSubsetOfActor(permissions, actorRoleId, role.id)
  );
}
