import { describe, expect, test } from "bun:test";

import {
  assignableRolesForActor,
  canManageAdminUser,
  canManageRole,
  isRoleSubsetOfActor
} from "../../src/app/adminHelpers";
import { legalSlugFromPath, productIdFromPath, viewFromPath } from "../../src/app/routing";
import { buildOperationsQueueItem } from "../../src/modules/dashboard/components/operationsQueue";
import { pickupWhatsAppHref } from "../../src/modules/storefront/helpers";
import type { Order } from "../../src/modules/orders/types";
import type { Payment } from "../../src/modules/payments/types";
import { buildRouteSeo } from "../../src/shared/seo";
import type { PermissionsPayload, Product } from "../../src/types";

const samplePermissionsPayload: PermissionsPayload = {
  roles: [
    { id: 1, name: "Super Admin", description: "Full", is_super_admin: true, created_at: "" },
    {
      id: 2,
      name: "Store Manager",
      description: "Operations",
      is_super_admin: false,
      created_at: ""
    },
    {
      id: 3,
      name: "Fulfillment Lead",
      description: "Fulfillment",
      is_super_admin: false,
      created_at: ""
    },
    { id: 4, name: "Accountant", description: "Finance", is_super_admin: false, created_at: "" }
  ],
  pages: [
    { id: 1, slug: "admin-orders", name: "Orders", description: "" },
    { id: 2, slug: "admin-invoices", name: "Invoices", description: "" }
  ],
  permissions: [
    {
      role_id: 2,
      page_id: 1,
      can_create: true,
      can_read: true,
      can_update: true,
      can_delete: false
    },
    {
      role_id: 2,
      page_id: 2,
      can_create: false,
      can_read: true,
      can_update: false,
      can_delete: false
    },
    {
      role_id: 3,
      page_id: 1,
      can_create: false,
      can_read: true,
      can_update: true,
      can_delete: false
    },
    {
      role_id: 4,
      page_id: 2,
      can_create: true,
      can_read: true,
      can_update: true,
      can_delete: false
    }
  ]
};

describe("adminHelpers role subset and management helpers", () => {
  test("computes subset roles accurately for non-super-admins", () => {
    expect(isRoleSubsetOfActor(samplePermissionsPayload, 2, 3)).toBe(true);
    expect(isRoleSubsetOfActor(samplePermissionsPayload, 2, 4)).toBe(false);
    expect(isRoleSubsetOfActor(samplePermissionsPayload, 2, 1)).toBe(false);
    expect(isRoleSubsetOfActor(samplePermissionsPayload, 1, 4)).toBe(true);
  });

  test("gates role editing, user management, and assignable roles against actor scope", () => {
    expect(canManageRole(samplePermissionsPayload, 2, 3)).toBe(true);
    expect(canManageRole(samplePermissionsPayload, 2, 2)).toBe(false);
    expect(canManageRole(samplePermissionsPayload, 2, 1)).toBe(false);
    expect(canManageRole(samplePermissionsPayload, 1, 1)).toBe(false);
    expect(canManageRole(samplePermissionsPayload, 1, 4)).toBe(true);

    expect(canManageAdminUser(samplePermissionsPayload, 2, 3)).toBe(true);
    expect(canManageAdminUser(samplePermissionsPayload, 2, 4)).toBe(false);

    expect(assignableRolesForActor(samplePermissionsPayload, 2).map((role) => role.name)).toEqual([
      "Store Manager",
      "Fulfillment Lead"
    ]);
    expect(assignableRolesForActor(samplePermissionsPayload, 1)).toHaveLength(4);
  });
});

describe("routing trailing-slash and PostgreSQL integer ID handling", () => {
  test("hides /shop, PDP, and /admin routes as not-found when feature flags are off", () => {
    expect(viewFromPath("/")).toBe("landing");
    expect(viewFromPath("/privacy/")).toBe("legal");
    expect(viewFromPath("/shop")).toBe("not-found");
    expect(viewFromPath("/shop/")).toBe("not-found");
    expect(viewFromPath("/shop/products/42/")).toBe("not-found");
    expect(viewFromPath("/admin")).toBe("not-found");
    expect(viewFromPath("/admin/")).toBe("not-found");
  });

  test("accepts trailing slashes on storefront, legal, admin, and PDP routes when enabled", () => {
    const enabled = { shopEnabled: true, adminEnabled: true };
    expect(viewFromPath("/shop/", enabled)).toBe("store");
    expect(viewFromPath("/admin/", enabled)).toBe("admin");
    expect(viewFromPath("/privacy/", enabled)).toBe("legal");
    expect(legalSlugFromPath("/privacy/")).toBe("privacy");
    expect(viewFromPath("/shop/products/42/", enabled)).toBe("product");
    expect(productIdFromPath("/shop/products/42/")).toBe(42);
  });

  test("rejects zero and out-of-i32-range product IDs cleanly", () => {
    expect(productIdFromPath("/shop/products/0")).toBeNull();
    expect(productIdFromPath("/shop/products/2147483647")).toBe(2147483647);
    expect(productIdFromPath("/shop/products/999999999999")).toBeNull();
    expect(
      viewFromPath("/shop/products/999999999999", { shopEnabled: true, adminEnabled: true })
    ).toBe("not-found");
  });
});

describe("SEO localization and PDP 404 indexing", () => {
  test("localizes legal metadata and marks productNotFound routes noindex", () => {
    const bmPrivacy = buildRouteSeo({ view: "legal", legalSlug: "privacy", lang: "bm" });
    const enPrivacy = buildRouteSeo({ view: "legal", legalSlug: "privacy", lang: "en" });
    expect(bmPrivacy.title).not.toBe(enPrivacy.title);
    expect(bmPrivacy.canonicalUrl).toBe("https://ekowayhardware.com/privacy");

    const notFoundPdp = buildRouteSeo({
      view: "product",
      legalSlug: null,
      productNotFound: true
    });
    expect(notFoundPdp.robots).toBe("noindex, nofollow");
    expect(notFoundPdp.title).toContain("Product not found");
  });
});

describe("pickupWhatsAppHref and buildOperationsQueueItem", () => {
  const product: Product = {
    id: 10,
    name: "Hammer",
    category_slug: "tools",
    price_cents: 2500,
    badge: "Stock",
    description: "",
    tone: "Brand",
    featured: true,
    stock_quantity: 5,
    low_stock_threshold: 1,
    image_url: "",
    avg_rating: null,
    review_count: 0
  };

  test("includes quote discount, shipping, and delivery address in WhatsApp summary", () => {
    const href = pickupWhatsAppHref(
      [{ product, quantity: 2 }],
      "Tan Wei",
      "0123456789",
      "tan@example.com",
      {
        fulfillmentMethod: "delivery",
        shippingAddress: {
          recipient_name: "Tan Wei",
          phone: "0123456789",
          address_line1: "12 Jalan Pedada",
          address_line2: "",
          city: "Sibu",
          state: "Sarawak",
          postal_code: "96000",
          country_code: "MY"
        },
        quote: {
          items: [],
          subtotal_cents: 5000,
          discount_cents: 500,
          tax_cents: 0,
          shipping_cents: 800,
          total_cents: 5300,
          applied_offers: [],
          shipping_options: [],
          requires_shipping_selection: false
        }
      }
    );
    const decoded = decodeURIComponent(href);
    expect(decoded).toContain("delivery order:");
    expect(decoded).toContain("Discount: -RM 5.00");
    expect(decoded).toContain("Shipping: RM 8.00");
    expect(decoded).toContain("Total RM 53.00");
    expect(decoded).toContain(
      "Delivery address: Tan Wei, 0123456789, 12 Jalan Pedada, 96000 Sibu Sarawak"
    );
  });

  test("marks canceled orders Resolved and hides unpermitted payment status as Restricted", () => {
    const baseOrder: Order = {
      id: 77,
      customer_name: "Alice",
      customer_email: "alice@example.com",
      subtotal_cents: 2500,
      discount_cents: 0,
      shipping_cents: 0,
      tax_cents: 0,
      total_cents: 2500,
      channel: "web",
      fulfillment_method: "pickup",
      fulfillment_status: "canceled",
      created_at: "2026-11-25T10:00:00Z",
      items: [],
      fulfillment_history: []
    };
    const failedPayment: Payment = {
      id: 9,
      order_id: 77,
      order_customer_name: "Alice",
      order_customer_email: "alice@example.com",
      order_subtotal_cents: 2500,
      idempotency_key: "pay-77",
      provider: "hitpay",
      amount_cents: 2500,
      amount_refunded_cents: 0,
      method: "HitPay",
      status: "Failed",
      reference: "HP-1",
      notes: "",
      processed_at: null,
      created_at: "2026-11-25T10:01:00Z",
      updated_at: "2026-11-25T10:02:00Z"
    };

    const canceledQueueItem = buildOperationsQueueItem(baseOrder, failedPayment, true);
    expect(canceledQueueItem.priority).toBe("Resolved");
    expect(canceledQueueItem.requiresAction).toBe(false);
    expect(canceledQueueItem.issue).toBe("Order cancelled");

    const restrictedQueueItem = buildOperationsQueueItem(
      { ...baseOrder, fulfillment_status: "received" },
      null,
      false
    );
    expect(restrictedQueueItem.paymentStatus).toBe("Restricted");
    expect(restrictedQueueItem.priority).toBe("Medium");
  });
});
