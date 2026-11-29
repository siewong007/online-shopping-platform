import type { Order } from "@/modules/orders/types";
import type { Payment, PaymentStatus } from "@/modules/payments/types";

export type Priority = "High" | "Medium" | "Normal" | "Resolved";

export type QueueItem = {
  assignedTo: string;
  issue: string;
  order: Order;
  payment: Payment | null;
  paymentStatus: PaymentStatus | "Not recorded" | "Restricted";
  priority: Priority;
  requiresAction: boolean;
  updatedAt: string;
  updatedAtMs: number;
};

export function buildOperationsQueueItem(
  order: Order,
  payment: Payment | null,
  canReadPayments = true
): QueueItem {
  const paymentStatus: QueueItem["paymentStatus"] =
    payment?.status ?? (canReadPayments ? "Not recorded" : "Restricted");
  const latestFulfillment = order.fulfillment_history.at(-1);
  let updatedAt = order.created_at;
  let updatedAtMs = Date.parse(order.created_at) || 0;
  for (const candidate of [payment?.updated_at, latestFulfillment?.happened_at]) {
    if (!candidate) continue;
    const candidateMs = Date.parse(candidate) || 0;
    if (candidateMs > updatedAtMs) {
      updatedAt = candidate;
      updatedAtMs = candidateMs;
    }
  }

  if (
    order.fulfillment_status === "canceled" ||
    order.fulfillment_status === "completed" ||
    order.fulfillment_status === "delivered"
  ) {
    return {
      assignedTo: latestFulfillment?.changed_by ?? "System",
      issue: order.fulfillment_status === "canceled" ? "Order cancelled" : "Order completed",
      order,
      payment,
      paymentStatus,
      priority: "Resolved",
      requiresAction: false,
      updatedAt,
      updatedAtMs
    };
  }
  if (paymentStatus === "Failed") {
    return {
      assignedTo: latestFulfillment?.changed_by ?? "Unassigned",
      issue: "Payment could not be verified",
      order,
      payment,
      paymentStatus,
      priority: "High",
      requiresAction: true,
      updatedAt,
      updatedAtMs
    };
  }
  if (paymentStatus === "Not recorded") {
    return {
      assignedTo: "Unassigned",
      issue: "Payment has not been recorded",
      order,
      payment,
      paymentStatus,
      priority: "High",
      requiresAction: true,
      updatedAt,
      updatedAtMs
    };
  }
  if (paymentStatus === "Pending") {
    return {
      assignedTo: latestFulfillment?.changed_by ?? "Unassigned",
      issue: "Payment is awaiting settlement",
      order,
      payment,
      paymentStatus,
      priority: "Medium",
      requiresAction: true,
      updatedAt,
      updatedAtMs
    };
  }
  if (order.fulfillment_status === "received" || order.fulfillment_status === "picking") {
    return {
      assignedTo: latestFulfillment?.changed_by ?? "Unassigned",
      issue:
        order.fulfillment_status === "received"
          ? "Fulfilment has not started"
          : "Picking is still in progress",
      order,
      payment,
      paymentStatus,
      priority: "Medium",
      requiresAction: true,
      updatedAt,
      updatedAtMs
    };
  }
  return {
    assignedTo: latestFulfillment?.changed_by ?? "Unassigned",
    issue: "Fulfilment is progressing",
    order,
    payment,
    paymentStatus,
    priority: "Normal",
    requiresAction: false,
    updatedAt,
    updatedAtMs
  };
}
