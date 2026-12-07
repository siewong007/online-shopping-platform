import type { InspectOrderReturnItemInput, Order, OrderReturn } from "./types";

export function remainingReturnableByProduct(
  order: Order,
  existingReturns: OrderReturn[]
): Map<number, number> {
  const accounted = new Map<number, number>();
  for (const ret of existingReturns) {
    if (ret.order_id !== order.id) continue;
    for (const item of ret.items) {
      const qty = ret.status === "requested" ? item.requested_quantity : item.received_quantity;
      accounted.set(item.product_id, (accounted.get(item.product_id) ?? 0) + qty);
    }
  }

  const remaining = new Map<number, number>();
  for (const line of order.items) {
    const prev = accounted.get(line.product_id) ?? 0;
    remaining.set(line.product_id, Math.max(line.quantity - prev, 0));
  }
  return remaining;
}

export function totalRemainingReturnableUnits(
  order: Order,
  existingReturns: OrderReturn[]
): number {
  let total = 0;
  for (const qty of remainingReturnableByProduct(order, existingReturns).values()) {
    total += qty;
  }
  return total;
}

export function totalInspectAcceptedUnits(items: InspectOrderReturnItemInput[]): number {
  return items.reduce((sum, item) => sum + Math.max(item.accepted_quantity, 0), 0);
}
