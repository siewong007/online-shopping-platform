import { type FormEvent, useMemo, useState } from "react";

import { orderTotalCents } from "@/app/adminHelpers";
import { ConfirmModal } from "@/shared/components/ConfirmModal";
import { ManagementTable } from "@/shared/components/ManagementTable";
import { RecordModal } from "@/shared/components/RecordModal";
import { currencyFromCents, formatOrderDate } from "@/shared/formatters";
import { useNotifications } from "@/shared/notifications";
import type { Order } from "@/modules/orders/types";
import type {
  CreatePaymentInput,
  GatewayReconciliationResult,
  GatewayRefundResult,
  Payment,
  PaymentStatus,
  PaymentStockException,
  RefundPaymentInput,
  ResolvePaymentStockExceptionInput,
  UpdatePaymentInput
} from "../types";

const paymentStatuses: PaymentStatus[] = ["Pending", "Captured", "Refunded", "Failed", "Void"];
type PaymentStatusFilter = "All" | "Pending" | "Captured" | "Failed" | "Refunded" | "Void";
const paymentStatusFilterOptions: PaymentStatusFilter[] = [
  "All",
  "Pending",
  "Captured",
  "Failed",
  "Refunded",
  "Void"
];
const paymentMethods = ["Card", "Cash", "ACH", "Gift Card", "Store Credit", "hitpay", "senangpay"];

function isGatewayPaymentMethod(method: string): boolean {
  const normalized = method.trim().toLowerCase();
  return normalized === "hitpay" || normalized === "senangpay";
}

function isGatewayPayment(payment: Pick<Payment, "provider" | "method">): boolean {
  const provider = (payment.provider ?? "").trim().toLowerCase();
  if (provider === "hitpay" || provider === "senangpay") {
    return true;
  }
  if (provider === "manual") {
    return false;
  }
  return isGatewayPaymentMethod(payment.method);
}

function supportsGatewayApiActions(payment: Pick<Payment, "provider" | "method">): boolean {
  const provider = (payment.provider ?? "").trim().toLowerCase();
  return provider === "hitpay";
}

function remainingRefundableCents(
  payment: Pick<Payment, "amount_cents" | "amount_refunded_cents">
): number {
  return Math.max(payment.amount_cents - (payment.amount_refunded_cents ?? 0), 0);
}

type PaymentFormState = {
  order_id: string;
  amount: string;
  method: string;
  status: PaymentStatus;
  reference: string;
  notes: string;
  idempotency_key: string;
};

type PaymentManagementPanelProps = {
  canCreate: boolean;
  canDelete: boolean;
  canUpdate: boolean;
  onCreatePayment: (input: CreatePaymentInput) => Promise<Payment>;
  onDeletePayment: (paymentId: number) => Promise<void>;
  onReconcilePayment?: (paymentId: number) => Promise<GatewayReconciliationResult>;
  onRefundPayment?: (paymentId: number, input: RefundPaymentInput) => Promise<GatewayRefundResult>;
  onResolveStockException?: (
    exceptionId: number,
    input: ResolvePaymentStockExceptionInput
  ) => Promise<PaymentStockException>;
  onUpdatePayment: (paymentId: number, input: UpdatePaymentInput) => Promise<Payment>;
  orders: Order[];
  payments: Payment[];
  stockExceptions?: PaymentStockException[];
};

type StockExceptionFilter = "open" | "resolved" | "all";

function stockExceptionKindLabel(kind: string): string {
  if (kind === "late-payment-stock-shortfall") return "Stock shortfall";
  if (kind === "late-payment-on-canceled-order") return "Paid after cancel";
  if (kind === "late-payment-offer-limit-exceeded") return "Offer limit exceeded";
  return kind;
}

function generateIdempotencyKey(orderId?: string): string {
  const orderPart = orderId && orderId.length > 0 ? orderId : "new";
  return `pay-${orderPart}-${Date.now()}-${Math.random().toString(16).slice(2, 8)}`;
}

function paymentStatusClass(status: PaymentStatus): string {
  if (status === "Captured") {
    return "live";
  }

  if (status === "Pending") {
    return "warning";
  }

  if (status === "Failed") {
    return "danger";
  }

  if (status === "Refunded" || status === "Void") {
    return "neutral table-muted";
  }

  return "";
}

function capturedTotalForOrder(
  payments: Payment[],
  orderId: number,
  excludedPaymentId?: number
): number {
  return payments
    .filter(
      (payment) =>
        payment.order_id === orderId &&
        payment.status === "Captured" &&
        payment.id !== excludedPaymentId
    )
    .reduce((sum, payment) => sum + remainingRefundableCents(payment), 0);
}

function emptyPaymentForm(orders: Order[], payments: Payment[]): PaymentFormState {
  const order = orders[0] ?? null;
  const capturedTotal = order ? capturedTotalForOrder(payments, order.id) : 0;
  const remainingCents = order ? Math.max(orderTotalCents(order) - capturedTotal, 0) : 0;
  const orderId = order ? String(order.id) : "";

  return {
    order_id: orderId,
    amount: (remainingCents / 100).toFixed(2),
    method: paymentMethods[0],
    status: "Captured",
    reference: "",
    notes: "",
    idempotency_key: generateIdempotencyKey(orderId)
  };
}

function paymentToForm(payment: Payment): PaymentFormState {
  return {
    order_id: String(payment.order_id),
    amount: (payment.amount_cents / 100).toFixed(2),
    method: payment.method,
    status: payment.status,
    reference: payment.reference,
    notes: payment.notes,
    idempotency_key: payment.idempotency_key
  };
}

function normalizeCreatePaymentForm(form: PaymentFormState): CreatePaymentInput {
  const orderId = Number(form.order_id);
  const amountCents = Math.round(Number(form.amount) * 100);

  if (!Number.isInteger(orderId) || orderId <= 0) {
    throw new Error("Select an order.");
  }

  if (!Number.isFinite(amountCents) || amountCents <= 0) {
    throw new Error("Enter a payment amount above zero.");
  }

  return {
    order_id: orderId,
    amount_cents: amountCents,
    method: form.method.trim(),
    status: form.status,
    reference: form.reference.trim(),
    notes: form.notes.trim(),
    idempotency_key: form.idempotency_key.trim()
  };
}

function normalizeUpdatePaymentForm(form: PaymentFormState): UpdatePaymentInput {
  const { amount_cents, method, status, reference, notes } = normalizeCreatePaymentForm(form);
  return { amount_cents, method, status, reference, notes };
}

export function PaymentManagementPanel({
  canCreate,
  canDelete,
  canUpdate,
  onCreatePayment,
  onDeletePayment,
  onReconcilePayment,
  onRefundPayment,
  onResolveStockException,
  onUpdatePayment,
  orders,
  payments,
  stockExceptions = []
}: PaymentManagementPanelProps) {
  const { notify, notifyError } = useNotifications();
  const [editingPaymentId, setEditingPaymentId] = useState<number | null>(null);
  const [form, setForm] = useState<PaymentFormState>(() => emptyPaymentForm(orders, payments));
  const [isEditorOpen, setIsEditorOpen] = useState(false);
  const [isSaving, setIsSaving] = useState(false);
  const [deletingPaymentId, setDeletingPaymentId] = useState<number | null>(null);
  const [pendingDeletePayment, setPendingDeletePayment] = useState<Payment | null>(null);
  const [reconcilingPaymentId, setReconcilingPaymentId] = useState<number | null>(null);
  const [refundTargetPayment, setRefundTargetPayment] = useState<Payment | null>(null);
  const [refundDraft, setRefundDraft] = useState({ amount: "", idempotency_key: "" });
  const [isRefunding, setIsRefunding] = useState(false);
  const [statusFilter, setStatusFilter] = useState<PaymentStatusFilter>("All");
  const [exceptionFilter, setExceptionFilter] = useState<StockExceptionFilter>("open");
  const [resolvingException, setResolvingException] = useState<PaymentStockException | null>(null);
  const [resolveDraft, setResolveDraft] = useState<ResolvePaymentStockExceptionInput>({
    action: "acknowledge",
    note: ""
  });
  const [isResolvingException, setIsResolvingException] = useState(false);
  const canSave = editingPaymentId === null ? canCreate : canUpdate;
  const orderById = useMemo(() => new Map(orders.map((order) => [order.id, order])), [orders]);

  const capturedByOrderId = useMemo(() => {
    const totals = new Map<number, number>();
    for (const payment of payments) {
      if (payment.status === "Captured") {
        totals.set(
          payment.order_id,
          (totals.get(payment.order_id) ?? 0) + remainingRefundableCents(payment)
        );
      }
    }
    return totals;
  }, [payments]);

  const editingPayment =
    editingPaymentId === null
      ? null
      : (payments.find((payment) => payment.id === editingPaymentId) ?? null);
  const isEditingGatewayPayment = editingPayment ? isGatewayPayment(editingPayment) : false;
  const selectedOrder =
    form.order_id.trim() !== "" ? (orderById.get(Number(form.order_id)) ?? null) : null;
  const capturedTotal = selectedOrder
    ? Math.max(
        (capturedByOrderId.get(selectedOrder.id) ?? 0) -
          (editingPayment &&
          editingPayment.order_id === selectedOrder.id &&
          editingPayment.status === "Captured"
            ? remainingRefundableCents(editingPayment)
            : 0),
        0
      )
    : 0;
  const previewAmountCents = Math.round(Number(form.amount) * 100);
  const previewCapturedTotal =
    selectedOrder && form.status === "Captured" && Number.isFinite(previewAmountCents)
      ? capturedTotal + previewAmountCents
      : capturedTotal;
  const previewRemaining = selectedOrder
    ? Math.max(orderTotalCents(selectedOrder) - previewCapturedTotal, 0)
    : 0;

  const filteredPayments = useMemo(
    () =>
      statusFilter === "All"
        ? payments
        : payments.filter((payment) => payment.status === statusFilter),
    [payments, statusFilter]
  );

  const openExceptionCount = useMemo(
    () => stockExceptions.filter((item) => !item.resolved_at).length,
    [stockExceptions]
  );
  const filteredExceptions = useMemo(() => {
    if (exceptionFilter === "open") return stockExceptions.filter((item) => !item.resolved_at);
    if (exceptionFilter === "resolved")
      return stockExceptions.filter((item) => Boolean(item.resolved_at));
    return stockExceptions;
  }, [exceptionFilter, stockExceptions]);

  const openResolveModal = (item: PaymentStockException) => {
    const canReacquire = item.order_stock_released && item.order_fulfillment_status !== "canceled";
    setResolvingException(item);
    setResolveDraft({
      action: canReacquire ? "reacquire_stock" : "acknowledge",
      note: ""
    });
  };

  const handleResolveSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!resolvingException || !onResolveStockException || !canUpdate) return;
    setIsResolvingException(true);
    try {
      const updated = await onResolveStockException(resolvingException.id, {
        action: resolveDraft.action,
        note: resolveDraft.note.trim()
      });
      setResolvingException(null);
      notify({
        severity: "success",
        title: "Stock exception resolved",
        message: `Exception #${updated.id} for order #${updated.order_id} was resolved.`,
        scope: "payments",
        dedupeKey: `payments:exception:${updated.id}:resolved`
      });
    } catch (error) {
      notifyError(error, {
        operation: "resolve stock exception",
        scope: "payments",
        dedupeKey: `payments:exception:${resolvingException.id}:error`
      });
    } finally {
      setIsResolvingException(false);
    }
  };

  const paymentSummary = useMemo(() => {
    let captured = 0;
    let pending = 0;
    const statusCounts = new Map<PaymentStatus, number>();

    for (const payment of payments) {
      statusCounts.set(payment.status, (statusCounts.get(payment.status) ?? 0) + 1);
      if (payment.status === "Captured") {
        captured += remainingRefundableCents(payment);
      } else if (payment.status === "Pending") {
        pending += payment.amount_cents;
      }
    }

    return { captured, pending, statusCounts };
  }, [payments]);

  const resetForm = () => {
    setEditingPaymentId(null);
    setForm(emptyPaymentForm(orders, payments));
    setIsEditorOpen(false);
  };

  const selectOrder = (orderId: string) => {
    const order = orderById.get(Number(orderId)) ?? null;
    const capturedForOrder = order ? (capturedByOrderId.get(order.id) ?? 0) : 0;
    const remainingCents = order ? Math.max(orderTotalCents(order) - capturedForOrder, 0) : 0;

    setForm((current) => ({
      ...current,
      order_id: orderId,
      amount: (remainingCents / 100).toFixed(2),
      idempotency_key: generateIdempotencyKey(orderId)
    }));
  };

  const remainingCentsForPayment = (payment: Payment): number => {
    const matchedOrder = orderById.get(payment.order_id);
    const total = matchedOrder ? orderTotalCents(matchedOrder) : payment.order_subtotal_cents;
    return Math.max(total - (capturedByOrderId.get(payment.order_id) ?? 0), 0);
  };

  const handleReconcile = async (payment: Payment) => {
    if (!onReconcilePayment || !canUpdate || reconcilingPaymentId === payment.id) return;
    setReconcilingPaymentId(payment.id);
    try {
      const result = await onReconcilePayment(payment.id);
      notify({
        severity: "success",
        title: result.changed ? "Payment reconciled" : "Payment checked",
        message: `Gateway ${result.provider} status: ${result.status}${result.changed ? " (updated)" : " (no change)"}.`,
        scope: "payments",
        dedupeKey: `payments:${payment.id}:reconcile:success`
      });
    } catch (error) {
      notifyError(error, {
        operation: `reconcile payment #${payment.id}`,
        scope: "payments",
        dedupeKey: `payments:${payment.id}:reconcile:error`
      });
    } finally {
      setReconcilingPaymentId(null);
    }
  };

  const openRefundModal = (payment: Payment) => {
    const refundableCents = remainingRefundableCents(payment);
    setRefundTargetPayment(payment);
    setRefundDraft({
      amount: (refundableCents / 100).toFixed(2),
      idempotency_key: `refund-${payment.id}-${Date.now()}`
    });
  };

  const handleSubmitRefund = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!refundTargetPayment || !onRefundPayment || !canUpdate) return;
    const refundableCents = remainingRefundableCents(refundTargetPayment);
    const trimmedAmount = refundDraft.amount.trim();
    const amountCents = trimmedAmount ? Math.round(Number(trimmedAmount) * 100) : undefined;
    if (
      amountCents !== undefined &&
      (!Number.isFinite(amountCents) || amountCents <= 0 || amountCents > refundableCents)
    ) {
      notify({
        severity: "warning",
        title: "Check refund amount",
        message: "Refund amount must be between 0.01 and the remaining captured balance.",
        scope: "payments",
        dedupeKey: "payments:refund:validation"
      });
      return;
    }
    const idempotencyKey = refundDraft.idempotency_key.trim();
    if (!idempotencyKey) {
      notify({
        severity: "warning",
        title: "Idempotency key required",
        message: "Enter an idempotency key for the gateway refund.",
        scope: "payments",
        dedupeKey: "payments:refund:key"
      });
      return;
    }

    setIsRefunding(true);
    try {
      const result = await onRefundPayment(refundTargetPayment.id, {
        amount_cents: amountCents,
        idempotency_key: idempotencyKey
      });
      setRefundTargetPayment(null);
      notify({
        severity: "success",
        title: result.duplicate ? "Refund already processed" : "Refund issued",
        message: `${currencyFromCents(result.amount_cents)} refund (${result.status}) via ${result.provider}.`,
        scope: "payments",
        dedupeKey: `payments:${result.payment_id}:refund:success`
      });
    } catch (error) {
      notifyError(error, {
        operation: `refund payment #${refundTargetPayment.id}`,
        scope: "payments",
        dedupeKey: `payments:${refundTargetPayment.id}:refund:error`
      });
    } finally {
      setIsRefunding(false);
    }
  };

  const editPayment = (payment: Payment) => {
    setEditingPaymentId(payment.id);
    setForm(paymentToForm(payment));
    setIsEditorOpen(true);
  };

  const createPayment = () => {
    setEditingPaymentId(null);
    setForm(emptyPaymentForm(orders, payments));
    setIsEditorOpen(true);
  };

  const handleSubmitPayment = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();

    if (!canSave) {
      notify({
        severity: "error",
        title: "Payment not saved",
        message: "The active role cannot save this payment change.",
        scope: "payments",
        dedupeKey: "payments:save:permission"
      });
      return;
    }

    const wasCreating = editingPaymentId === null;
    setIsSaving(true);

    try {
      const payment =
        editingPaymentId === null
          ? await onCreatePayment(normalizeCreatePaymentForm(form))
          : await onUpdatePayment(editingPaymentId, normalizeUpdatePaymentForm(form));

      if (editingPaymentId === null) {
        setForm(emptyPaymentForm(orders, [payment, ...payments]));
      } else {
        setForm(paymentToForm(payment));
      }

      setIsEditorOpen(false);
      setEditingPaymentId(null);
      notify({
        severity: "success",
        title: wasCreating ? "Payment recorded" : "Payment updated",
        message: `Payment #${payment.id} was ${wasCreating ? "recorded" : "updated"} successfully.`,
        scope: "payments",
        dedupeKey: `payments:${payment.id}:${wasCreating ? "create" : "update"}:success`
      });
    } catch (error) {
      notifyError(error, {
        operation: wasCreating ? "record payment" : "update payment",
        scope: "payments",
        dedupeKey: `payments:${editingPaymentId ?? "new"}:save:error`
      });
    } finally {
      setIsSaving(false);
    }
  };

  const requestDeletePayment = (payment: Payment) => {
    if (!canDelete) {
      notify({
        severity: "error",
        title: "Payment not deleted",
        message: "The active role cannot delete payments.",
        scope: "payments",
        dedupeKey: "payments:delete:permission"
      });
      return;
    }

    setPendingDeletePayment(payment);
  };

  const confirmDeletePayment = async () => {
    if (!pendingDeletePayment) {
      return;
    }

    const payment = pendingDeletePayment;
    setDeletingPaymentId(payment.id);

    try {
      await onDeletePayment(payment.id);
      if (editingPaymentId === payment.id) {
        resetForm();
      }
      setPendingDeletePayment(null);
      notify({
        severity: "success",
        title: "Payment deleted",
        message: `Payment #${payment.id} was deleted successfully.`,
        scope: "payments",
        dedupeKey: `payments:${payment.id}:delete:success`
      });
    } catch (error) {
      notifyError(error, {
        operation: "delete payment",
        scope: "payments",
        dedupeKey: `payments:${payment.id}:delete:error`
      });
    } finally {
      setDeletingPaymentId(null);
    }
  };

  const paymentColumns = [
    {
      key: "id",
      label: "Payment",
      align: "right" as const,
      sortValue: (payment: Payment) => payment.id,
      render: (payment: Payment) => `#${payment.id}`
    },
    {
      key: "order",
      label: "Order",
      align: "right" as const,
      sortValue: (payment: Payment) => payment.order_id,
      render: (payment: Payment) => `#${payment.order_id}`
    },
    {
      key: "customer",
      label: "Customer",
      sortValue: (payment: Payment) => payment.order_customer_name,
      render: (payment: Payment) => (
        <div className="table-cell-main">
          <strong>{payment.order_customer_name}</strong>
          <span>{payment.order_customer_email}</span>
        </div>
      )
    },
    {
      key: "method",
      label: "Tender",
      sortValue: (payment: Payment) => payment.method,
      render: (payment: Payment) => (
        <div className="table-cell-main">
          <strong>{payment.method}</strong>
          <span>{isGatewayPayment(payment) ? payment.provider : "manual"}</span>
        </div>
      )
    },
    {
      key: "status",
      label: "Status",
      sortValue: (payment: Payment) => payment.status,
      render: (payment: Payment) => (
        <span className={`status-pill ${paymentStatusClass(payment.status)}`}>
          {payment.status}
        </span>
      )
    },
    {
      key: "amount",
      label: "Amount",
      align: "right" as const,
      sortValue: (payment: Payment) => payment.amount_cents,
      render: (payment: Payment) => (
        <div className="table-cell-main">
          <strong>{currencyFromCents(payment.amount_cents)}</strong>
          {(payment.amount_refunded_cents ?? 0) > 0 ? (
            <span>Refunded {currencyFromCents(payment.amount_refunded_cents)}</span>
          ) : null}
        </div>
      )
    },
    {
      key: "remaining",
      label: "Remaining",
      align: "right" as const,
      sortValue: (payment: Payment) => remainingCentsForPayment(payment),
      render: (payment: Payment) => currencyFromCents(remainingCentsForPayment(payment))
    },
    {
      key: "reference",
      label: "Reference",
      sortValue: (payment: Payment) => payment.reference,
      render: (payment: Payment) => payment.reference || "None"
    },
    {
      key: "idempotency",
      label: "Key",
      sortValue: (payment: Payment) => payment.idempotency_key,
      render: (payment: Payment) => (
        <code className="admin-mono-chip" title={payment.idempotency_key}>
          {payment.idempotency_key}
        </code>
      )
    },
    {
      key: "notes",
      label: "Notes",
      sortValue: (payment: Payment) => payment.notes,
      render: (payment: Payment) => payment.notes || "None"
    },
    {
      key: "updated",
      label: "Updated",
      sortValue: (payment: Payment) => payment.updated_at,
      render: (payment: Payment) => formatOrderDate(payment.updated_at)
    },
    {
      key: "actions",
      label: "Actions",
      render: (payment: Payment) => {
        const gateway = isGatewayPayment(payment);
        const supportsApiActions = supportsGatewayApiActions(payment);
        const refundable = remainingRefundableCents(payment);
        return (
          <div className="management-action-stack">
            {supportsApiActions && onReconcilePayment ? (
              <button
                className="outline-button table-action"
                disabled={!canUpdate || reconcilingPaymentId === payment.id}
                onClick={() => void handleReconcile(payment)}
                type="button"
              >
                {reconcilingPaymentId === payment.id ? "Checking..." : "Reconcile"}
              </button>
            ) : null}
            {supportsApiActions &&
            payment.status === "Captured" &&
            refundable > 0 &&
            onRefundPayment ? (
              <button
                className="outline-button table-action"
                disabled={!canUpdate}
                onClick={() => openRefundModal(payment)}
                type="button"
              >
                Refund
              </button>
            ) : null}
            <button
              className="outline-button table-action"
              disabled={!canUpdate || gateway}
              onClick={() => editPayment(payment)}
              title={gateway ? "Gateway payments are updated via Reconcile or Refund" : undefined}
              type="button"
            >
              Edit
            </button>
            <button
              className="outline-button danger-button table-action"
              disabled={!canDelete || gateway || deletingPaymentId === payment.id}
              onClick={() => requestDeletePayment(payment)}
              title={gateway ? "Gateway payments cannot be deleted" : undefined}
              type="button"
            >
              {deletingPaymentId === payment.id ? "Deleting..." : "Delete"}
            </button>
          </div>
        );
      }
    }
  ];

  return (
    <section className="admin-section active">
      <div className="panel-header">
        <div>
          <p className="eyebrow">Payment control</p>
          <h3>Manage payment details</h3>
        </div>
        <span className={`status-pill ${canCreate || canUpdate || canDelete ? "live" : ""}`}>
          {payments.length} rows
        </span>
      </div>

      <div className="metric-grid payment-summary-grid">
        <article className="metric-card">
          <p>Captured</p>
          <strong>{currencyFromCents(paymentSummary.captured)}</strong>
          <span>{paymentSummary.statusCounts.get("Captured") ?? 0} transactions</span>
        </article>
        <article className="metric-card">
          <p>Pending</p>
          <strong>{currencyFromCents(paymentSummary.pending)}</strong>
          <span>{paymentSummary.statusCounts.get("Pending") ?? 0} transactions</span>
        </article>
        <article className="metric-card">
          <p>Orders</p>
          <strong>{orders.length}</strong>
          <span>Available for payment matching</span>
        </article>
      </div>

      <article className="dashboard-panel">
        <div className="panel-header">
          <div>
            <p className="eyebrow">Late-payment stock exceptions</p>
            <h3>Warehouse shortfall & canceled-order capture review</h3>
          </div>
          <span className={`status-pill ${openExceptionCount > 0 ? "warning" : "live"}`}>
            {openExceptionCount} open
          </span>
        </div>

        <ManagementTable
          columns={[
            {
              key: "order",
              label: "Order",
              align: "right" as const,
              sortValue: (item: PaymentStockException) => item.order_id,
              render: (item: PaymentStockException) => `#${item.order_id}`
            },
            {
              key: "customer",
              label: "Customer",
              sortValue: (item: PaymentStockException) => item.customer_name,
              render: (item: PaymentStockException) => (
                <div className="table-cell-main">
                  <strong>{item.customer_name}</strong>
                  <span>{item.customer_email}</span>
                </div>
              )
            },
            {
              key: "kind",
              label: "Exception",
              sortValue: (item: PaymentStockException) => item.kind,
              render: (item: PaymentStockException) => (
                <div className="table-cell-main">
                  <span className={`status-pill ${item.resolved_at ? "live" : "warning"}`}>
                    {stockExceptionKindLabel(item.kind)}
                  </span>
                  <span>
                    {currencyFromCents(item.payment_amount_cents)} ({item.order_fulfillment_status})
                  </span>
                </div>
              )
            },
            {
              key: "details",
              label: "Details",
              sortValue: (item: PaymentStockException) => item.details,
              render: (item: PaymentStockException) => item.details
            },
            {
              key: "status",
              label: "Resolution",
              sortValue: (item: PaymentStockException) => item.resolved_at ?? "",
              render: (item: PaymentStockException) =>
                item.resolved_at ? (
                  <div className="table-cell-main">
                    <span className="status-pill live">{item.resolution_action}</span>
                    <span>
                      {item.resolved_by}: {item.resolution_note}
                    </span>
                  </div>
                ) : (
                  <span className="status-pill danger">Open</span>
                )
            },
            {
              key: "actions",
              label: "Actions",
              render: (item: PaymentStockException) =>
                !item.resolved_at && onResolveStockException ? (
                  <button
                    className="solid-button table-action"
                    disabled={!canUpdate}
                    onClick={() => openResolveModal(item)}
                    type="button"
                  >
                    Resolve
                  </button>
                ) : (
                  <span className="table-muted">{item.resolved_at ? "Resolved" : "Open"}</span>
                )
            }
          ]}
          emptyMessage={
            exceptionFilter === "open"
              ? "No open late-payment stock exceptions."
              : "No stock exceptions match this filter."
          }
          filterSlot={
            <div
              className="admin-filter-pills"
              role="group"
              aria-label="Filter stock exceptions by status"
            >
              {(["open", "resolved", "all"] as StockExceptionFilter[]).map((option) => {
                const count =
                  option === "open"
                    ? openExceptionCount
                    : option === "resolved"
                      ? stockExceptions.length - openExceptionCount
                      : stockExceptions.length;
                const isActive = exceptionFilter === option;
                return (
                  <button
                    aria-pressed={isActive}
                    className={`admin-filter-pill${isActive ? " is-active" : ""}`}
                    key={option}
                    onClick={() => setExceptionFilter(option)}
                    type="button"
                  >
                    {option.charAt(0).toUpperCase() + option.slice(1)} ({count})
                  </button>
                );
              })}
            </div>
          }
          getRowKey={(item) => item.id}
          getSearchText={(item) =>
            `#${item.order_id} ${item.customer_name} ${item.customer_email} ${item.kind} ${item.details} ${item.resolution_note}`
          }
          initialSortDirection="desc"
          initialSortKey="order"
          rows={filteredExceptions}
          searchPlaceholder="Search order #, customer, or exception..."
          tableLabel="Late-payment stock exceptions"
        />
      </article>

      <article className="dashboard-panel">
        <div className="panel-header">
          <div>
            <p className="eyebrow">Payment ledger</p>
            <h3>Recent tenders</h3>
          </div>
          <div className="admin-actions">
            <span className="status-pill">{payments.length} rows</span>
            <button
              className="solid-button"
              disabled={!canCreate}
              onClick={createPayment}
              type="button"
            >
              Record Payment
            </button>
          </div>
        </div>

        <ManagementTable
          columns={paymentColumns}
          emptyMessage={
            payments.length === 0
              ? "No payments have been recorded yet."
              : "No payments match the current filter."
          }
          filterSlot={
            <div className="admin-filter-pills" role="group" aria-label="Filter payments by status">
              {paymentStatusFilterOptions.map((option) => {
                const count =
                  option === "All"
                    ? payments.length
                    : (paymentSummary.statusCounts.get(option) ?? 0);
                const isActive = statusFilter === option;
                return (
                  <button
                    aria-pressed={isActive}
                    className={`admin-filter-pill${isActive ? " is-active" : ""}`}
                    key={option}
                    onClick={() => setStatusFilter(option)}
                    type="button"
                  >
                    {option} ({count})
                  </button>
                );
              })}
            </div>
          }
          getRowKey={(payment) => payment.id}
          getSearchText={(payment) =>
            [
              payment.id,
              `#${payment.id}`,
              payment.order_id,
              `#${payment.order_id}`,
              payment.order_customer_name,
              payment.order_customer_email,
              payment.method,
              payment.status,
              payment.reference,
              payment.idempotency_key,
              payment.notes
            ]
              .filter(Boolean)
              .join(" ")
          }
          initialSortDirection="desc"
          initialSortKey="updated"
          rows={filteredPayments}
          searchPlaceholder="Search payment #, order #, customer, tender, or key..."
          tableLabel="Tender and payment management table"
        />
      </article>

      <RecordModal
        eyebrow={editingPaymentId === null ? "New payment" : `Payment #${editingPaymentId}`}
        isBusy={isSaving}
        isOpen={isEditorOpen}
        onClose={resetForm}
        size="wide"
        statusLabel={canSave ? "Writable" : "Read only"}
        statusTone={canSave ? "live" : undefined}
        title={editingPaymentId === null ? "Record tender" : "Modify tender"}
      >
        {isEditorOpen ? (
          <form className="admin-form" onSubmit={handleSubmitPayment}>
            <label className="admin-field">
              Order
              <select
                disabled={!canSave || editingPaymentId !== null}
                value={form.order_id}
                onChange={(event) => selectOrder(event.target.value)}
                required
              >
                {editingPayment && !orderById.has(editingPayment.order_id) ? (
                  <option value={editingPayment.order_id}>
                    #{editingPayment.order_id} {editingPayment.order_customer_name} -{" "}
                    {currencyFromCents(editingPayment.order_subtotal_cents)}
                  </option>
                ) : null}
                {orders.map((order) => (
                  <option key={order.id} value={order.id}>
                    #{order.id} {order.customer_name} - {currencyFromCents(orderTotalCents(order))}
                  </option>
                ))}
              </select>
            </label>

            <div className="admin-form-grid">
              <label className="admin-field">
                Amount
                <input
                  disabled={!canSave}
                  min="0.01"
                  step="0.01"
                  type="number"
                  value={form.amount}
                  onChange={(event) =>
                    setForm((current) => ({ ...current, amount: event.target.value }))
                  }
                  required
                />
              </label>

              <label className="admin-field">
                Status
                <select
                  disabled={!canSave}
                  value={form.status}
                  onChange={(event) =>
                    setForm((current) => ({
                      ...current,
                      status: event.target.value as PaymentStatus
                    }))
                  }
                >
                  {paymentStatuses
                    .filter(
                      (status) =>
                        !isEditingGatewayPayment ||
                        status !== "Refunded" ||
                        form.status === "Refunded"
                    )
                    .map((status) => (
                      <option key={status} value={status}>
                        {status}
                      </option>
                    ))}
                </select>
              </label>

              <label className="admin-field">
                Method
                <select
                  disabled={!canSave}
                  value={form.method}
                  onChange={(event) =>
                    setForm((current) => ({ ...current, method: event.target.value }))
                  }
                >
                  {(form.method && !paymentMethods.includes(form.method)
                    ? [...paymentMethods, form.method]
                    : paymentMethods
                  ).map((method) => (
                    <option key={method} value={method}>
                      {method}
                    </option>
                  ))}
                </select>
              </label>

              <label className="admin-field">
                Reference
                <input
                  disabled={!canSave}
                  value={form.reference}
                  onChange={(event) =>
                    setForm((current) => ({ ...current, reference: event.target.value }))
                  }
                  placeholder="ch_123 or receipt number"
                />
              </label>
            </div>

            <label className="admin-field">
              Idempotency key
              <input
                disabled={!canSave || editingPaymentId !== null}
                value={form.idempotency_key}
                onChange={(event) =>
                  setForm((current) => ({ ...current, idempotency_key: event.target.value }))
                }
                required
              />
            </label>

            <label className="admin-field">
              Notes
              <textarea
                disabled={!canSave}
                rows={4}
                value={form.notes}
                onChange={(event) =>
                  setForm((current) => ({ ...current, notes: event.target.value }))
                }
              />
            </label>

            {selectedOrder ? (
              <div className="payment-balance-card">
                <div>
                  <span>Order total</span>
                  <strong>{currencyFromCents(orderTotalCents(selectedOrder))}</strong>
                </div>
                <div>
                  <span>Captured after save</span>
                  <strong>{currencyFromCents(previewCapturedTotal)}</strong>
                </div>
                <div>
                  <span>Remaining</span>
                  <strong>{currencyFromCents(previewRemaining)}</strong>
                </div>
              </div>
            ) : null}

            <div className="form-actions split-actions">
              <button className="solid-button" disabled={!canSave || isSaving} type="submit">
                {isSaving
                  ? "Saving..."
                  : editingPaymentId === null
                    ? "Record Payment"
                    : "Save Payment"}
              </button>
              <button
                className="outline-button"
                disabled={isSaving}
                onClick={resetForm}
                type="button"
              >
                Cancel
              </button>
            </div>
          </form>
        ) : null}
      </RecordModal>

      <RecordModal
        eyebrow="Gateway refund"
        isBusy={isRefunding}
        isOpen={refundTargetPayment !== null}
        onClose={() => {
          if (!isRefunding) setRefundTargetPayment(null);
        }}
        statusLabel={canUpdate ? "Writable" : "Read only"}
        statusTone={canUpdate ? "live" : undefined}
        title={
          refundTargetPayment
            ? `Refund payment #${refundTargetPayment.id} (${refundTargetPayment.method})`
            : "Refund payment"
        }
      >
        <form className="admin-form" onSubmit={(event) => void handleSubmitRefund(event)}>
          <label className="admin-field">
            Refund amount (RM — leave blank for full refund)
            <input
              disabled={!canUpdate || isRefunding}
              max={
                refundTargetPayment
                  ? (remainingRefundableCents(refundTargetPayment) / 100).toFixed(2)
                  : undefined
              }
              min="0.01"
              onChange={(event) =>
                setRefundDraft((current) => ({ ...current, amount: event.target.value }))
              }
              step="0.01"
              type="number"
              value={refundDraft.amount}
            />
          </label>
          <label className="admin-field">
            Idempotency key
            <input
              disabled={!canUpdate || isRefunding}
              onChange={(event) =>
                setRefundDraft((current) => ({ ...current, idempotency_key: event.target.value }))
              }
              required
              value={refundDraft.idempotency_key}
            />
          </label>
          <div className="form-actions split-actions">
            <button className="solid-button" disabled={!canUpdate || isRefunding} type="submit">
              {isRefunding ? "Submitting refund..." : "Issue Gateway Refund"}
            </button>
            <button
              className="outline-button"
              disabled={isRefunding}
              onClick={() => setRefundTargetPayment(null)}
              type="button"
            >
              Cancel
            </button>
          </div>
        </form>
      </RecordModal>

      <RecordModal
        eyebrow={resolvingException ? `Exception #${resolvingException.id}` : "Stock exception"}
        isBusy={isResolvingException}
        isOpen={resolvingException !== null}
        onClose={() => {
          if (!isResolvingException) setResolvingException(null);
        }}
        statusLabel={canUpdate ? "Writable" : "Read only"}
        statusTone={canUpdate ? "live" : undefined}
        title={
          resolvingException
            ? `Resolve order #${resolvingException.order_id} exception`
            : "Resolve stock exception"
        }
      >
        {resolvingException ? (
          <form className="admin-form" onSubmit={(event) => void handleResolveSubmit(event)}>
            <p>{resolvingException.details}</p>
            <label className="admin-field">
              Resolution action
              <select
                disabled={!canUpdate || isResolvingException}
                value={resolveDraft.action}
                onChange={(event) =>
                  setResolveDraft((current) => ({
                    ...current,
                    action: event.target.value as "reacquire_stock" | "acknowledge"
                  }))
                }
              >
                {resolvingException.order_stock_released &&
                resolvingException.order_fulfillment_status !== "canceled" ? (
                  <option value="reacquire_stock">
                    Re-reserve warehouse stock now (requires available units)
                  </option>
                ) : null}
                <option value="acknowledge">Acknowledge (handled manually or refunded)</option>
              </select>
            </label>
            <label className="admin-field">
              Resolution note
              <textarea
                disabled={!canUpdate || isResolvingException}
                placeholder={
                  resolveDraft.action === "acknowledge"
                    ? "Required: describe refund ID, stock swap, or customer agreement..."
                    : "Optional note on warehouse allocation..."
                }
                required={resolveDraft.action === "acknowledge"}
                rows={3}
                value={resolveDraft.note}
                onChange={(event) =>
                  setResolveDraft((current) => ({ ...current, note: event.target.value }))
                }
              />
            </label>
            <div className="form-actions split-actions">
              <button
                className="solid-button"
                disabled={!canUpdate || isResolvingException}
                type="submit"
              >
                {isResolvingException ? "Resolving..." : "Confirm Resolution"}
              </button>
              <button
                className="outline-button"
                disabled={isResolvingException}
                onClick={() => setResolvingException(null)}
                type="button"
              >
                Cancel
              </button>
            </div>
          </form>
        ) : null}
      </RecordModal>

      <ConfirmModal
        confirmLabel="Delete payment"
        eyebrow="Payment control"
        isConfirming={
          pendingDeletePayment !== null && deletingPaymentId === pendingDeletePayment.id
        }
        isOpen={pendingDeletePayment !== null}
        message={
          pendingDeletePayment
            ? `Delete payment #${pendingDeletePayment.id} (${currencyFromCents(pendingDeletePayment.amount_cents)}) for order #${pendingDeletePayment.order_id}?`
            : ""
        }
        onCancel={() => {
          if (deletingPaymentId === null) {
            setPendingDeletePayment(null);
          }
        }}
        onConfirm={confirmDeletePayment}
        title={
          pendingDeletePayment ? `Delete payment #${pendingDeletePayment.id}?` : "Delete payment"
        }
        tone="danger"
      />
    </section>
  );
}
