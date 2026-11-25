import { describe, expect, test } from "bun:test";

import { adminTabs, orderTotalCents, permissionsFromAuth } from "../../src/app/adminHelpers";
import { PAGE_REGISTRY } from "../../src/data/pageRegistry";
import { reconcileCartStock } from "../../src/modules/storefront/helpers";
import type { CartItem, Product } from "../../src/types";

describe("admin RBAC registry and helpers", () => {
  test("aligns PAGE_REGISTRY IDs 1..14 with PostgreSQL permission_pages order", () => {
    expect(PAGE_REGISTRY.map((page) => [page.id, page.slug])).toEqual([
      [1, "admin-overview"],
      [2, "admin-inventory"],
      [3, "admin-fulfillment"],
      [4, "admin-campaigns"],
      [5, "admin-catalog"],
      [6, "admin-orders"],
      [7, "admin-permissions"],
      [8, "storefront"],
      [9, "admin-customers"],
      [10, "admin-payments"],
      [11, "admin-settings"],
      [12, "admin-sales"],
      [13, "admin-invoices"],
      [14, "admin-support"]
    ]);
  });

  test("prefers server-returned pages in permissionsFromAuth when non-empty", () => {
    const customPages = [
      { id: 99, slug: "admin-overview", name: "Overview", description: "Custom server page" }
    ];
    const resolved = permissionsFromAuth({
      user: {
        id: 1,
        username: "staff",
        display_name: "Staff",
        role_id: 2,
        is_active: true,
        created_at: "",
        updated_at: ""
      },
      role: {
        id: 2,
        name: "Custom",
        description: "",
        is_super_admin: false,
        created_at: ""
      },
      pages: customPages,
      permissions: []
    });
    expect(resolved.pages).toBe(customPages);
  });

  test("maps fulfillment and inventory tabs to backend resource pageSlugs", () => {
    expect(adminTabs.find((item) => item.tab === "fulfillment")?.pageSlug).toBe("admin-orders");
    expect(adminTabs.find((item) => item.tab === "inventory")?.pageSlug).toBe("admin-catalog");
  });

  test("computes orderTotalCents from total_cents with subtotal_cents fallback", () => {
    expect(orderTotalCents({ subtotal_cents: 1000, total_cents: 1250 })).toBe(1250);
    expect(orderTotalCents({ subtotal_cents: 1000 })).toBe(1000);
  });
});

describe("reconcileCartStock", () => {
  const baseProduct: Product = {
    id: 5,
    name: "Old Name",
    category_slug: "tools",
    price_cents: 1000,
    badge: "Old",
    description: "Old desc",
    tone: "Brand",
    featured: true,
    stock_quantity: 10,
    low_stock_threshold: 2,
    image_url: "/old.png",
    avg_rating: null,
    review_count: 0
  };

  test("syncs price_cents, name, badge, image_url, and clamps quantity to live stock", () => {
    const initialCart: CartItem[] = [{ product: baseProduct, quantity: 6 }];
    const liveProduct: Product = {
      ...baseProduct,
      name: "New Name",
      price_cents: 1450,
      badge: "New",
      image_url: "/new.png",
      stock_quantity: 4,
      low_stock_threshold: 1
    };

    const reconciled = reconcileCartStock(initialCart, [liveProduct]);
    expect(reconciled).toHaveLength(1);
    expect(reconciled[0].quantity).toBe(4);
    expect(reconciled[0].product.name).toBe("New Name");
    expect(reconciled[0].product.price_cents).toBe(1450);
    expect(reconciled[0].product.badge).toBe("New");
    expect(reconciled[0].product.image_url).toBe("/new.png");
  });
});
