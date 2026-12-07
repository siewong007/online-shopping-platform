import { fallbackOrderReturns, fallbackOrders } from "@/data/fallback";
import { deleteJson, fetchJson, postJson, putJson } from "@/shared/api/http";
import {
  adminListPath,
  normalizePagedResponse,
  type AdminListParams,
  type PagedResponse
} from "@/shared/api/pagination";
import type {
  CreateOrderInput,
  CreateOrderReturnInput,
  InspectOrderReturnInput,
  Order,
  OrderReturn,
  OrderReturnStatus,
  UpdateOrderFulfillmentInput
} from "../types";

export function fetchOrders(params: AdminListParams = {}): Promise<PagedResponse<Order>> {
  return fetchJson<Order[] | PagedResponse<Order>>(
    adminListPath("/api/admin/orders", params),
    fallbackOrders
  ).then(normalizePagedResponse);
}

export function createAdminOrder(input: CreateOrderInput): Promise<Order> {
  return postJson<CreateOrderInput, Order>("/api/admin/orders", input);
}

export function updateAdminOrder(orderId: number, input: CreateOrderInput): Promise<Order> {
  return putJson<CreateOrderInput, Order>(`/api/admin/orders/${orderId}`, input);
}

export function updateOrderFulfillment(
  orderId: number,
  input: UpdateOrderFulfillmentInput
): Promise<Order> {
  return putJson<UpdateOrderFulfillmentInput, Order>(
    `/api/admin/orders/${orderId}/fulfillment`,
    input
  );
}

export function deleteAdminOrder(orderId: number): Promise<void> {
  return deleteJson(`/api/admin/orders/${orderId}`);
}

export function fetchOrderReturns(params?: {
  order_id?: number;
  status?: OrderReturnStatus;
}): Promise<OrderReturn[]> {
  const search = new URLSearchParams();
  if (params?.order_id !== undefined) {
    search.set("order_id", String(params.order_id));
  }
  if (params?.status) {
    search.set("status", params.status);
  }
  const suffix = search.toString() ? `?${search.toString()}` : "";
  return fetchJson(`/api/admin/returns${suffix}`, fallbackOrderReturns);
}

export function createOrderReturn(
  orderId: number,
  input: CreateOrderReturnInput
): Promise<OrderReturn> {
  return postJson<CreateOrderReturnInput, OrderReturn>(
    `/api/admin/orders/${orderId}/returns`,
    input
  );
}

export function inspectOrderReturn(
  returnId: number,
  input: InspectOrderReturnInput
): Promise<OrderReturn> {
  return postJson<InspectOrderReturnInput, OrderReturn>(
    `/api/admin/returns/${returnId}/inspect`,
    input
  );
}
