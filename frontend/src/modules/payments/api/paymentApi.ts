import { fallbackPayments } from "../../../data/fallback";
import { deleteJson, fetchJson, postJson, putJson } from "../../../shared/api/http";
import type {
  CreatePaymentInput,
  GatewayReconciliationResult,
  GatewayRefundResult,
  Payment,
  RefundPaymentInput,
  UpdatePaymentInput
} from "../types";

export function fetchPayments(): Promise<Payment[]> {
  return fetchJson("/api/admin/payments", fallbackPayments);
}

export function createPayment(input: CreatePaymentInput): Promise<Payment> {
  return postJson<CreatePaymentInput, Payment>("/api/admin/payments", input);
}

export function updatePayment(paymentId: number, input: UpdatePaymentInput): Promise<Payment> {
  return putJson<UpdatePaymentInput, Payment>(`/api/admin/payments/${paymentId}`, input);
}

export function deletePayment(paymentId: number): Promise<void> {
  return deleteJson(`/api/admin/payments/${paymentId}`);
}

export function reconcilePayment(paymentId: number): Promise<GatewayReconciliationResult> {
  return postJson<Record<string, never>, GatewayReconciliationResult>(
    `/api/admin/payments/${paymentId}/reconcile`,
    {}
  );
}

export function refundPayment(
  paymentId: number,
  input: RefundPaymentInput
): Promise<GatewayRefundResult> {
  return postJson<RefundPaymentInput, GatewayRefundResult>(
    `/api/admin/payments/${paymentId}/refund`,
    input
  );
}
