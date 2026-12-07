import type { Invoice } from "./types";
import type { Order } from "@/modules/orders/types";

export function selectUninvoicedOrders(orders: Order[], invoices: Invoice[]): Order[] {
  const invoicedOrderIds = new Set(
    invoices.filter((invoice) => invoice.status !== "void").map((invoice) => invoice.order_id)
  );
  return orders.filter(
    (order) => !invoicedOrderIds.has(order.id) && order.fulfillment_status !== "canceled"
  );
}
