import { describe, expect, test } from "bun:test";

import { selectUninvoicedOrders } from "../../src/modules/invoices/invoiceHelpers";
import type { Invoice } from "../../src/modules/invoices/types";
import {
  remainingReturnableByProduct,
  totalInspectAcceptedUnits,
  totalRemainingReturnableUnits
} from "../../src/modules/orders/returnsHelpers";
import type { Order, OrderReturn } from "../../src/modules/orders/types";

function makeOrder(overrides: Partial<Order> = {}): Order {
  return {
    id: 101,
    customer_name: "Tan Wei Ming",
    customer_email: "tan@example.com",
    subtotal_cents: 12000,
    fulfillment_status: "completed",
    fulfillment_method: "pickup",
    created_at: "2026-12-01T08:00:00Z",
    items: [
      { product_id: 1, product_name: "Hammer Drill", unit_price_cents: 5000, quantity: 4 },
      { product_id: 2, product_name: "Safety Goggles", unit_price_cents: 1000, quantity: 2 }
    ],
    fulfillment_history: [],
    ...overrides
  };
}

function makeInvoice(overrides: Partial<Invoice> = {}): Invoice {
  return {
    id: 1,
    invoice_number: "INV-0001",
    order_id: 101,
    status: "void",
    billing_name: "Tan Wei Ming",
    billing_email: "tan@example.com",
    billing_address: "Sibu",
    buyer_tin: null,
    buyer_registration_number: null,
    buyer_sst_registration_number: null,
    subtotal_cents: 12000,
    discount_cents: 0,
    tax_cents: 0,
    shipping_cents: 0,
    total_cents: 12000,
    amount_paid_cents: 0,
    issued_at: "2026-12-01T08:00:00Z",
    due_at: "2026-12-08T08:00:00Z",
    voided_at: "2026-12-01T09:00:00Z",
    exported_to_autocount_at: null,
    line_items: [],
    payments: [],
    ...overrides
  };
}

function makeReturn(overrides: Partial<OrderReturn> = {}): OrderReturn {
  return {
    id: 11,
    order_id: 101,
    customer_name: "Tan Wei Ming",
    customer_email: "tan@example.com",
    order_fulfillment_status: "completed",
    status: "requested",
    reason: "Damaged handle",
    inspection_note: "",
    idempotency_key: "ret-1",
    created_by: "admin",
    inspected_by: "",
    inspected_at: null,
    restocked_at: null,
    created_at: "2026-12-02T08:00:00Z",
    updated_at: "2026-12-02T08:00:00Z",
    items: [],
    ...overrides
  };
}

describe("selectUninvoicedOrders", () => {
  test("keeps orders whose only existing invoice is void and excludes canceled or active orders", () => {
    const orders = [
      makeOrder({ id: 101, fulfillment_status: "completed" }),
      makeOrder({ id: 102, fulfillment_status: "completed" }),
      makeOrder({ id: 103, fulfillment_status: "canceled" }),
      makeOrder({ id: 104, fulfillment_status: "picking" })
    ];
    const invoices = [
      makeInvoice({ id: 1, order_id: 101, status: "void" }),
      makeInvoice({ id: 2, order_id: 102, status: "unpaid", voided_at: null }),
      makeInvoice({ id: 3, order_id: 104, status: "void" }),
      makeInvoice({ id: 4, order_id: 104, status: "paid", voided_at: null })
    ];

    const selectable = selectUninvoicedOrders(orders, invoices);
    expect(selectable.map((order) => order.id)).toEqual([101]);
  });
});

describe("returnsHelpers", () => {
  test("tracks remaining returnable units across requested, inspected, and unrelated returns", () => {
    const order = makeOrder({ id: 101 });
    const existingReturns = [
      makeReturn({
        id: 1,
        order_id: 101,
        status: "inspected",
        items: [
          {
            id: 1,
            return_id: 1,
            product_id: 1,
            product_name: "Hammer Drill",
            ordered_quantity: 4,
            requested_quantity: 3,
            received_quantity: 2,
            accepted_quantity: 1,
            rejected_quantity: 1,
            condition_note: "",
            restocked_at: "2026-12-03T08:00:00Z"
          }
        ]
      }),
      makeReturn({
        id: 2,
        order_id: 101,
        status: "requested",
        items: [
          {
            id: 2,
            return_id: 2,
            product_id: 1,
            product_name: "Hammer Drill",
            ordered_quantity: 4,
            requested_quantity: 1,
            received_quantity: 0,
            accepted_quantity: 0,
            rejected_quantity: 0,
            condition_note: "",
            restocked_at: null
          },
          {
            id: 3,
            return_id: 2,
            product_id: 2,
            product_name: "Safety Goggles",
            ordered_quantity: 2,
            requested_quantity: 5,
            received_quantity: 0,
            accepted_quantity: 0,
            rejected_quantity: 0,
            condition_note: "",
            restocked_at: null
          }
        ]
      }),
      makeReturn({
        id: 3,
        order_id: 999,
        status: "requested",
        items: [
          {
            id: 4,
            return_id: 3,
            product_id: 1,
            product_name: "Hammer Drill",
            ordered_quantity: 4,
            requested_quantity: 4,
            received_quantity: 0,
            accepted_quantity: 0,
            rejected_quantity: 0,
            condition_note: "",
            restocked_at: null
          }
        ]
      })
    ];

    const byProduct = remainingReturnableByProduct(order, existingReturns);
    expect(byProduct.get(1)).toBe(1);
    expect(byProduct.get(2)).toBe(0);
    expect(totalRemainingReturnableUnits(order, existingReturns)).toBe(1);
  });

  test("sums non-negative accepted quantities during inspection", () => {
    expect(
      totalInspectAcceptedUnits([
        { product_id: 1, received_quantity: 3, accepted_quantity: 2, rejected_quantity: 1 },
        { product_id: 2, received_quantity: 1, accepted_quantity: -1, rejected_quantity: 2 }
      ])
    ).toBe(2);
  });
});
