import { type FormEvent, useMemo, useState } from "react";

import { orderTotalCents } from "@/app/adminHelpers";
import { ConfirmModal } from "@/shared/components/ConfirmModal";
import { ManagementTable } from "@/shared/components/ManagementTable";
import { RecordModal } from "@/shared/components/RecordModal";
import { currencyFromCents, formatOrderDate } from "@/shared/formatters";
import { useNotifications } from "@/shared/notifications";
import type {
  CreateOrderInput,
  CreateOrderReturnInput,
  FulfillmentMethod,
  FulfillmentStatus,
  InspectOrderReturnInput,
  InspectOrderReturnItemInput,
  Order,
  OrderReturn,
  OrderReturnStatus,
  UpdateOrderFulfillmentInput
} from "../types";
import {
  remainingReturnableByProduct,
  totalInspectAcceptedUnits,
  totalRemainingReturnableUnits
} from "../returnsHelpers";
import type { Product } from "@/modules/storefront/types";

type OrderFormLine = {
  key: string;
  product_id: string;
  quantity: string;
};

type OrderFormState = {
  customer_name: string;
  customer_email: string;
  customer_phone: string;
  fulfillment_method: FulfillmentMethod;
  items: OrderFormLine[];
};

type OrderControlPanelProps = {
  canCreate: boolean;
  canDelete: boolean;
  canInspectReturns?: boolean;
  canSwitchToOrdersOrFulfillment?: boolean;
  canSwitchToSales?: boolean;
  canUpdate: boolean;
  canUpdateFulfillment?: boolean;
  canUpdateOrder?: boolean;
  hasMore: boolean;
  isLoadingMore: boolean;
  onClearSelectedOrderIdsFilter?: () => void;
  onCreateOrder: (input: CreateOrderInput) => Promise<Order>;
  onCreateOrderReturn?: (orderId: number, input: CreateOrderReturnInput) => Promise<OrderReturn>;
  onDeleteOrder: (orderId: number) => Promise<void>;
  onInspectOrderReturn?: (returnId: number, input: InspectOrderReturnInput) => Promise<OrderReturn>;
  onLoadMore: () => void;
  onSearchQueryChange?: (q: string) => void;
  onSwitchTab?: (tab: "orders" | "fulfillment" | "sales") => void;
  onUpdateOrder: (orderId: number, input: CreateOrderInput) => Promise<Order>;
  onUpdateFulfillment: (orderId: number, input: UpdateOrderFulfillmentInput) => Promise<Order>;
  orderReturns?: OrderReturn[];
  orders: Order[];
  products: Product[];
  searchQuery?: string;
  selectedOrderIdsFilter?: number[] | null;
  variant?: "orders" | "fulfillment";
};

// Mirrors FULFILLMENT_PICKUP_TRANSITIONS / FULFILLMENT_DELIVERY_TRANSITIONS in
// backend/src/db/orders.rs — the backend is authoritative and re-validates on submit; this
// copy only limits which options the "Advance" modal offers.
const fulfillmentTransitions: Record<
  FulfillmentMethod,
  Record<FulfillmentStatus, FulfillmentStatus[]>
> = {
  pickup: {
    received: ["picking", "canceled"],
    picking: ["packed", "canceled"],
    packed: ["ready_for_pickup", "canceled"],
    ready_for_pickup: ["completed", "canceled"],
    out_for_delivery: [],
    completed: [],
    delivered: [],
    canceled: []
  },
  delivery: {
    received: ["picking", "canceled"],
    picking: ["packed", "canceled"],
    packed: ["out_for_delivery", "canceled"],
    ready_for_pickup: [],
    out_for_delivery: ["delivered", "canceled"],
    completed: [],
    delivered: [],
    canceled: []
  }
};

function fulfillmentLabel(value: string): string {
  return value
    .split("_")
    .map((part) => `${part.charAt(0).toUpperCase()}${part.slice(1)}`)
    .join(" ");
}

function fulfillmentTone(status: FulfillmentStatus): "danger" | "live" | "warning" | undefined {
  if (status === "completed" || status === "delivered") {
    return "live";
  }

  if (status === "canceled") {
    return "danger";
  }

  if (status === "packed" || status === "ready_for_pickup" || status === "out_for_delivery") {
    return "warning";
  }

  return undefined;
}

type OrderStatusFilter =
  "all" | "received" | "picking" | "packed" | "ready_or_delivery" | "completed";

const orderStatusFilters: { key: OrderStatusFilter; label: string }[] = [
  { key: "all", label: "All" },
  { key: "received", label: "Received" },
  { key: "picking", label: "Picking" },
  { key: "packed", label: "Packed" },
  { key: "ready_or_delivery", label: "Ready / Delivery" },
  { key: "completed", label: "Completed" }
];

function matchesOrderStatusFilter(order: Order, filter: OrderStatusFilter): boolean {
  if (filter === "all") return true;
  if (filter === "ready_or_delivery") {
    return (
      order.fulfillment_status === "ready_for_pickup" ||
      order.fulfillment_status === "out_for_delivery"
    );
  }
  if (filter === "completed") {
    return order.fulfillment_status === "completed" || order.fulfillment_status === "delivered";
  }
  return order.fulfillment_status === filter;
}

function nextFulfillmentStatuses(order: Order): FulfillmentStatus[] {
  return fulfillmentTransitions[order.fulfillment_method]?.[order.fulfillment_status] ?? [];
}

function newOrderLine(productId: string, quantity = 1): OrderFormLine {
  return {
    key: `${Date.now()}-${Math.random().toString(16).slice(2)}`,
    product_id: productId,
    quantity: String(quantity)
  };
}

function emptyOrderForm(products: Product[]): OrderFormState {
  return {
    customer_name: "",
    customer_email: "",
    customer_phone: "",
    fulfillment_method: "pickup",
    items: [newOrderLine(products[0]?.id ? String(products[0].id) : "")]
  };
}

function orderToForm(order: Order): OrderFormState {
  return {
    customer_name: order.customer_name,
    customer_email: order.customer_email,
    customer_phone: order.customer_phone ?? "",
    fulfillment_method: order.fulfillment_method,
    items: order.items.map((item) => newOrderLine(String(item.product_id), item.quantity))
  };
}

function normalizeOrderForm(form: OrderFormState): CreateOrderInput {
  const items = form.items.map((item) => {
    const productId = Number(item.product_id);
    const quantity = Number(item.quantity);

    if (!Number.isInteger(productId) || productId <= 0) {
      throw new Error("Select a product for every order line.");
    }

    if (!Number.isInteger(quantity) || quantity <= 0) {
      throw new Error("Each order line quantity must be a whole number above zero.");
    }

    return { product_id: productId, quantity };
  });

  return {
    customer_name: form.customer_name.trim(),
    customer_email: form.customer_email.trim(),
    customer_phone: form.customer_phone.trim(),
    fulfillment_method: form.fulfillment_method,
    items
  };
}

export function OrderControlPanel({
  canCreate,
  canDelete,
  canInspectReturns = false,
  canSwitchToOrdersOrFulfillment = true,
  canSwitchToSales = true,
  canUpdate,
  canUpdateFulfillment,
  canUpdateOrder,
  hasMore,
  isLoadingMore,
  onClearSelectedOrderIdsFilter,
  onCreateOrder,
  onCreateOrderReturn,
  onDeleteOrder,
  onInspectOrderReturn,
  onLoadMore,
  onSearchQueryChange,
  onSwitchTab,
  onUpdateOrder,
  onUpdateFulfillment,
  orderReturns = [],
  orders,
  products,
  searchQuery,
  selectedOrderIdsFilter = null,
  variant = "orders"
}: OrderControlPanelProps) {
  const { notify, notifyError } = useNotifications();
  const [editingOrderId, setEditingOrderId] = useState<number | null>(null);
  const [form, setForm] = useState<OrderFormState>(() => emptyOrderForm(products));
  const [isEditorOpen, setIsEditorOpen] = useState(false);
  const [isSaving, setIsSaving] = useState(false);
  const [deletingOrderId, setDeletingOrderId] = useState<number | null>(null);
  const [fulfillmentOrderId, setFulfillmentOrderId] = useState<number | null>(null);
  const [fulfillmentDraft, setFulfillmentDraft] = useState<{
    to_status: FulfillmentStatus;
    note: string;
  }>({ to_status: "picking", note: "" });
  const [savingFulfillmentId, setSavingFulfillmentId] = useState<number | null>(null);
  const [historyOrderId, setHistoryOrderId] = useState<number | null>(null);
  const [confirmDeleteOrder, setConfirmDeleteOrder] = useState<Order | null>(null);
  const [orderSearch, setOrderSearch] = useState("");
  const [statusFilter, setStatusFilter] = useState<OrderStatusFilter>("all");
  const [returnFilter, setReturnFilter] = useState<"all" | OrderReturnStatus>("all");
  const [creatingReturnOrder, setCreatingReturnOrder] = useState<Order | null>(null);
  const [returnReason, setReturnReason] = useState("");
  const [returnQuantities, setReturnQuantities] = useState<Record<number, string>>({});
  const [isSubmittingReturn, setIsSubmittingReturn] = useState(false);
  const [inspectingReturn, setInspectingReturn] = useState<OrderReturn | null>(null);
  const [inspectionNote, setInspectionNote] = useState("");
  const [inspectionDrafts, setInspectionDrafts] = useState<InspectOrderReturnItemInput[]>([]);
  const [isSubmittingInspection, setIsSubmittingInspection] = useState(false);
  const canEditOrder = canUpdateOrder ?? canUpdate;
  const canAdvanceFulfillment = canUpdateFulfillment ?? canUpdate;
  const filteredReturns = useMemo(
    () =>
      returnFilter === "all"
        ? orderReturns
        : orderReturns.filter((item) => item.status === returnFilter),
    [orderReturns, returnFilter]
  );
  const pendingReturnCount = useMemo(
    () => orderReturns.filter((item) => item.status === "requested").length,
    [orderReturns]
  );

  const openCreateReturnModal = (order: Order) => {
    const remainingMap = remainingReturnableByProduct(order, orderReturns);
    const initial: Record<number, string> = {};
    for (const line of order.items) {
      initial[line.product_id] = String(remainingMap.get(line.product_id) ?? 0);
    }
    setCreatingReturnOrder(order);
    setReturnReason("");
    setReturnQuantities(initial);
  };

  const handleSubmitReturn = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!creatingReturnOrder || !onCreateOrderReturn || !canAdvanceFulfillment) return;
    const items = creatingReturnOrder.items
      .map((line) => ({
        product_id: line.product_id,
        requested_quantity: Number(returnQuantities[line.product_id] ?? "0")
      }))
      .filter(
        (entry) => Number.isInteger(entry.requested_quantity) && entry.requested_quantity > 0
      );

    if (items.length === 0) {
      notify({
        severity: "warning",
        title: "No return items selected",
        message: "Enter a quantity above zero for at least one item.",
        scope: "orders"
      });
      return;
    }

    setIsSubmittingReturn(true);
    try {
      const created = await onCreateOrderReturn(creatingReturnOrder.id, {
        reason: returnReason.trim(),
        items
      });
      setCreatingReturnOrder(null);
      notify({
        severity: "success",
        title: "Return logged",
        message: `Return #${created.id} for order #${created.order_id} is ready for inspection.`,
        scope: "orders",
        dedupeKey: `orders:return:${created.id}:created`
      });
    } catch (error) {
      notifyError(error, {
        operation: "create return request",
        scope: "orders",
        dedupeKey: `orders:${creatingReturnOrder.id}:return:error`
      });
    } finally {
      setIsSubmittingReturn(false);
    }
  };

  const openInspectReturnModal = (ret: OrderReturn) => {
    setInspectingReturn(ret);
    setInspectionNote("");
    setInspectionDrafts(
      ret.items.map((item) => ({
        product_id: item.product_id,
        received_quantity: item.requested_quantity,
        accepted_quantity: item.requested_quantity,
        rejected_quantity: 0,
        condition_note: ""
      }))
    );
  };

  const updateInspectionLine = (productId: number, patch: Partial<InspectOrderReturnItemInput>) => {
    setInspectionDrafts((current) =>
      current.map((line) => (line.product_id === productId ? { ...line, ...patch } : line))
    );
  };

  const handleSubmitInspection = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!inspectingReturn || !onInspectOrderReturn || !canInspectReturns) return;
    setIsSubmittingInspection(true);
    try {
      const updated = await onInspectOrderReturn(inspectingReturn.id, {
        inspection_note: inspectionNote.trim(),
        items: inspectionDrafts
      });
      const acceptedTotal = updated.items.reduce((sum, item) => sum + item.accepted_quantity, 0);
      setInspectingReturn(null);
      notify({
        severity: "success",
        title: "Return inspected",
        message: `Return #${updated.id} completed inspection (${acceptedTotal} unit(s) restocked).`,
        scope: "orders",
        dedupeKey: `orders:return:${updated.id}:inspected`
      });
    } catch (error) {
      notifyError(error, {
        operation: "inspect order return",
        scope: "orders",
        dedupeKey: `orders:return:${inspectingReturn.id}:inspect:error`
      });
    } finally {
      setIsSubmittingInspection(false);
    }
  };
  const canSave = editingOrderId === null ? canCreate : canEditOrder;
  const editingOrder =
    editingOrderId === null ? null : (orders.find((order) => order.id === editingOrderId) ?? null);
  const fulfillmentOrder =
    fulfillmentOrderId === null
      ? null
      : (orders.find((order) => order.id === fulfillmentOrderId) ?? null);
  const fulfillmentNextStatuses = fulfillmentOrder ? nextFulfillmentStatuses(fulfillmentOrder) : [];
  const historyOrder =
    historyOrderId === null ? null : (orders.find((order) => order.id === historyOrderId) ?? null);
  const filteredOrders = useMemo(() => {
    const selectedSet =
      selectedOrderIdsFilter && selectedOrderIdsFilter.length > 0
        ? new Set(selectedOrderIdsFilter)
        : null;
    return orders.filter((order) => {
      if (selectedSet && !selectedSet.has(order.id)) return false;
      return matchesOrderStatusFilter(order, statusFilter);
    });
  }, [orders, selectedOrderIdsFilter, statusFilter]);
  const orderSearchText = (order: Order) =>
    `#${order.id} ${order.customer_name} ${order.customer_email} ${order.customer_phone ?? ""} ${fulfillmentLabel(order.fulfillment_status)} ${fulfillmentLabel(order.fulfillment_method)} ${order.items.map((item) => item.product_name).join(" ")}`;
  const effectiveOrderSearch = searchQuery ?? orderSearch;
  const searchedOrderCount = useMemo(() => {
    if (onSearchQueryChange) {
      return filteredOrders.length;
    }

    const query = effectiveOrderSearch.trim().toLocaleLowerCase();
    if (!query) {
      return filteredOrders.length;
    }

    return filteredOrders.filter((order) =>
      `#${order.id} ${order.customer_name} ${order.customer_email} ${order.customer_phone ?? ""} ${fulfillmentLabel(order.fulfillment_status)} ${fulfillmentLabel(order.fulfillment_method)} ${order.items.map((item) => item.product_name).join(" ")}`
        .toLocaleLowerCase()
        .includes(query)
    ).length;
  }, [effectiveOrderSearch, filteredOrders, onSearchQueryChange]);
  const previewSubtotal = form.items.reduce((sum, item) => {
    const product = products.find((candidate) => candidate.id === Number(item.product_id));
    const quantity = Number(item.quantity);
    return product && Number.isFinite(quantity) ? sum + product.price_cents * quantity : sum;
  }, 0);

  const [prevProducts, setPrevProducts] = useState(products);
  if (prevProducts !== products) {
    setPrevProducts(products);
    if (products.length > 0 && form.items.some((item) => item.product_id === "")) {
      setForm((current) => ({
        ...current,
        items: current.items.map((item) =>
          item.product_id === "" ? { ...item, product_id: String(products[0].id) } : item
        )
      }));
    }
  }

  const resetForm = () => {
    setEditingOrderId(null);
    setForm(emptyOrderForm(products));
    setIsEditorOpen(false);
  };

  const updateLine = (lineKey: string, patch: Partial<OrderFormLine>) => {
    setForm((current) => ({
      ...current,
      items: current.items.map((item) => (item.key === lineKey ? { ...item, ...patch } : item))
    }));
  };

  const removeLine = (lineKey: string) => {
    setForm((current) => ({
      ...current,
      items:
        current.items.length === 1
          ? current.items
          : current.items.filter((item) => item.key !== lineKey)
    }));
  };

  const editOrder = (order: Order) => {
    setEditingOrderId(order.id);
    setForm(orderToForm(order));
    setIsEditorOpen(true);
  };

  const createOrder = () => {
    setEditingOrderId(null);
    setForm(emptyOrderForm(products));
    setIsEditorOpen(true);
  };

  const openFulfillmentEditor = (order: Order) => {
    const nextStatuses = nextFulfillmentStatuses(order);

    if (nextStatuses.length === 0) {
      notify({
        severity: "info",
        title: "Order already final",
        message: `Order #${order.id} is already in a final state, so no fulfillment change is needed.`,
        scope: "orders",
        dedupeKey: `orders:${order.id}:final`
      });
      return;
    }

    setFulfillmentOrderId(order.id);
    setFulfillmentDraft({ to_status: nextStatuses[0], note: "" });
  };

  const closeFulfillmentEditor = () => {
    setFulfillmentOrderId(null);
    setFulfillmentDraft({ to_status: "picking", note: "" });
  };

  const handleSubmitOrder = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();

    if (!canSave) {
      notify({
        severity: "error",
        title: "Order not saved",
        message: "The active role cannot save this order change.",
        scope: "orders",
        dedupeKey: "orders:save:permission"
      });
      return;
    }

    const wasCreating = editingOrderId === null;
    setIsSaving(true);

    try {
      const payload = normalizeOrderForm(form);
      const order =
        editingOrderId === null
          ? await onCreateOrder(payload)
          : await onUpdateOrder(editingOrderId, payload);

      if (editingOrderId === null) {
        setForm(emptyOrderForm(products));
      } else {
        setForm(orderToForm(order));
      }

      setIsEditorOpen(false);
      setEditingOrderId(null);
      notify({
        severity: "success",
        title: wasCreating ? "Order created" : "Order updated",
        message: `Order #${order.id} was ${wasCreating ? "created" : "updated"} successfully.`,
        scope: "orders",
        dedupeKey: `orders:${order.id}:${wasCreating ? "create" : "update"}:success`
      });
    } catch (error) {
      notifyError(error, {
        operation: wasCreating ? "create order" : "update order",
        scope: "orders",
        dedupeKey: `orders:${editingOrderId ?? "new"}:save:error`
      });
    } finally {
      setIsSaving(false);
    }
  };

  const handleSubmitFulfillment = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();

    if (!fulfillmentOrder || !canAdvanceFulfillment) {
      notify({
        severity: "error",
        title: "Fulfillment not changed",
        message: "The active role cannot change fulfillment status.",
        scope: "orders",
        dedupeKey: "orders:fulfillment:permission"
      });
      return;
    }

    setSavingFulfillmentId(fulfillmentOrder.id);

    try {
      const updated = await onUpdateFulfillment(fulfillmentOrder.id, {
        to_status: fulfillmentDraft.to_status,
        note: fulfillmentDraft.note.trim()
      });

      setHistoryOrderId(updated.id);
      setFulfillmentOrderId(null);
      notify({
        severity: "success",
        title: "Fulfillment updated",
        message: `Order #${updated.id} was moved to ${fulfillmentLabel(updated.fulfillment_status)} successfully.`,
        scope: "orders",
        dedupeKey: `orders:${updated.id}:fulfillment:success`
      });
    } catch (error) {
      notifyError(error, {
        operation: "update order fulfillment",
        scope: "orders",
        dedupeKey: `orders:${fulfillmentOrder.id}:fulfillment:error`
      });
    } finally {
      setSavingFulfillmentId(null);
    }
  };

  const requestDeleteOrder = (order: Order) => {
    if (!canDelete) {
      notify({
        severity: "error",
        title: "Order not deleted",
        message: "The active role cannot delete orders.",
        scope: "orders",
        dedupeKey: "orders:delete:permission"
      });
      return;
    }

    setConfirmDeleteOrder(order);
  };

  const executeDeleteOrder = async () => {
    if (!confirmDeleteOrder || !canDelete) {
      setConfirmDeleteOrder(null);
      return;
    }

    const order = confirmDeleteOrder;
    setDeletingOrderId(order.id);

    try {
      await onDeleteOrder(order.id);
      if (editingOrderId === order.id) {
        resetForm();
      }
      if (historyOrderId === order.id) {
        setHistoryOrderId(null);
      }
      notify({
        severity: "success",
        title: "Order deleted",
        message: `Order #${order.id} was deleted successfully.`,
        scope: "orders",
        dedupeKey: `orders:${order.id}:delete:success`
      });
    } catch (error) {
      notifyError(error, {
        operation: "delete order",
        scope: "orders",
        dedupeKey: `orders:${order.id}:delete:error`
      });
    } finally {
      setDeletingOrderId(null);
      setConfirmDeleteOrder(null);
    }
  };

  const orderColumns = [
    {
      key: "id",
      label: "Order",
      align: "right" as const,
      sortValue: (order: Order) => order.id,
      render: (order: Order) => `#${order.id}`
    },
    {
      key: "customer",
      label: "Customer",
      sortValue: (order: Order) => order.customer_name,
      render: (order: Order) => (
        <div className="table-cell-main">
          <strong>{order.customer_name}</strong>
          <span>{order.customer_email}</span>
        </div>
      )
    },
    {
      key: "items",
      label: "Items",
      sortValue: (order: Order) => order.items.reduce((sum, item) => sum + item.quantity, 0),
      render: (order: Order) => (
        <div className="table-cell-list">
          {order.items.map((item, index) => (
            <span key={`${order.id}-${item.product_id}-${index}`}>
              {item.product_name} x {item.quantity}
            </span>
          ))}
        </div>
      )
    },
    {
      key: "subtotal",
      label: "Total",
      align: "right" as const,
      sortValue: (order: Order) => orderTotalCents(order),
      render: (order: Order) => currencyFromCents(orderTotalCents(order))
    },
    {
      key: "fulfillment",
      label: "Fulfillment",
      sortValue: (order: Order) => `${order.fulfillment_status}-${order.fulfillment_method}`,
      render: (order: Order) => (
        <div className="table-cell-main">
          <span className={`status-pill ${fulfillmentTone(order.fulfillment_status) ?? ""}`}>
            {fulfillmentLabel(order.fulfillment_status)}
          </span>
          <span>{fulfillmentLabel(order.fulfillment_method)}</span>
        </div>
      )
    },
    {
      key: "created",
      label: "Created",
      sortValue: (order: Order) => order.created_at,
      render: (order: Order) => formatOrderDate(order.created_at)
    },
    {
      key: "actions",
      label: "Actions",
      render: (order: Order) => (
        <div className="management-action-stack">
          <button
            className="solid-button table-action"
            disabled={!canAdvanceFulfillment || nextFulfillmentStatuses(order).length === 0}
            onClick={() => openFulfillmentEditor(order)}
            type="button"
          >
            Advance
          </button>
          <button
            className="outline-button table-action"
            onClick={() => setHistoryOrderId(order.id)}
            type="button"
          >
            History
          </button>
          {onCreateOrderReturn && order.fulfillment_status !== "received" ? (
            <button
              className="outline-button table-action"
              disabled={
                !canAdvanceFulfillment || totalRemainingReturnableUnits(order, orderReturns) === 0
              }
              onClick={() => openCreateReturnModal(order)}
              type="button"
            >
              Return
            </button>
          ) : null}
          <button
            className="outline-button table-action"
            disabled={
              !canEditOrder ||
              order.fulfillment_status === "completed" ||
              order.fulfillment_status === "delivered" ||
              order.fulfillment_status === "canceled"
            }
            onClick={() => editOrder(order)}
            type="button"
          >
            Edit
          </button>
          <button
            className="outline-button danger-button table-action"
            disabled={!canDelete || deletingOrderId === order.id}
            onClick={() => requestDeleteOrder(order)}
            type="button"
          >
            {deletingOrderId === order.id ? "Deleting..." : "Delete"}
          </button>
        </div>
      )
    }
  ];

  return (
    <section className="admin-section active">
      <article className="dashboard-panel">
        <div className="panel-header">
          <div>
            <p className="eyebrow">
              {variant === "fulfillment" ? "Fulfillment queue" : "Order book"}
            </p>
            <h3>
              {variant === "fulfillment"
                ? "Manage orders and their fulfillment flow"
                : "Create, edit and remove checkout orders"}
            </h3>
          </div>
          <div className="admin-actions">
            {selectedOrderIdsFilter &&
            selectedOrderIdsFilter.length > 0 &&
            onClearSelectedOrderIdsFilter ? (
              <button
                className="outline-button"
                onClick={onClearSelectedOrderIdsFilter}
                type="button"
              >
                Show all orders ({selectedOrderIdsFilter.length} selected)
              </button>
            ) : null}
            {onSwitchTab && canSwitchToOrdersOrFulfillment ? (
              <button
                className="outline-button"
                onClick={() => onSwitchTab(variant === "fulfillment" ? "orders" : "fulfillment")}
                type="button"
              >
                {variant === "fulfillment" ? "Open Order book" : "Open Fulfillment queue"}
              </button>
            ) : null}
            {onSwitchTab && canSwitchToSales ? (
              <button className="outline-button" onClick={() => onSwitchTab("sales")} type="button">
                Open Sales ledger
              </button>
            ) : null}
            <span
              className={`status-pill ${canCreate || canEditOrder || canAdvanceFulfillment || canDelete ? "live" : ""}`}
            >
              {orders.length} {orders.length === 1 ? "order" : "orders"}
            </span>
            {variant !== "fulfillment" ? (
              <button
                className="solid-button"
                disabled={!canCreate}
                onClick={createOrder}
                type="button"
              >
                Create Order
              </button>
            ) : null}
          </div>
        </div>

        {orders.length === 0 && !searchQuery?.trim() ? (
          <p>No orders have been placed yet.</p>
        ) : (
          <ManagementTable
            columns={orderColumns}
            emptyMessage="No orders match the current filter."
            filterSlot={
              <div
                className="management-filter-pills"
                role="group"
                aria-label="Filter by fulfillment status"
              >
                {orderStatusFilters.map((pill) => (
                  <button
                    aria-pressed={statusFilter === pill.key}
                    className={
                      statusFilter === pill.key
                        ? "solid-button table-action"
                        : "outline-button table-action"
                    }
                    key={pill.key}
                    onClick={() => setStatusFilter(pill.key)}
                    type="button"
                  >
                    {pill.label}
                  </button>
                ))}
              </div>
            }
            getRowKey={(order) => order.id}
            getSearchText={orderSearchText}
            hasMore={hasMore}
            initialSortDirection="desc"
            initialSortKey="id"
            isLoadingMore={isLoadingMore}
            onLoadMore={onLoadMore}
            onSearchChange={(next) => {
              setOrderSearch(next);
              onSearchQueryChange?.(next);
            }}
            rows={filteredOrders}
            searchPlaceholder="Search order #, customer, or item..."
            searchValue={searchQuery ?? orderSearch}
            serverFiltered={Boolean(onSearchQueryChange)}
            summaryText={`${searchedOrderCount} of ${orders.length} ${orders.length === 1 ? "order" : "orders"}`}
            tableLabel={
              variant === "fulfillment" ? "Fulfillment management table" : "Order management table"
            }
          />
        )}
      </article>

      <article className="dashboard-panel">
        <div className="panel-header">
          <div>
            <p className="eyebrow">Return inspection & restock ledger</p>
            <h3>Inspect returned hardware before restocking</h3>
          </div>
          <span className={`status-pill ${pendingReturnCount > 0 ? "warning" : "live"}`}>
            {pendingReturnCount} pending inspection
          </span>
        </div>

        <ManagementTable
          columns={[
            {
              key: "id",
              label: "Return",
              align: "right" as const,
              sortValue: (ret: OrderReturn) => ret.id,
              render: (ret: OrderReturn) => `#${ret.id} (Order #${ret.order_id})`
            },
            {
              key: "customer",
              label: "Customer",
              sortValue: (ret: OrderReturn) => ret.customer_name,
              render: (ret: OrderReturn) => (
                <div className="table-cell-main">
                  <strong>{ret.customer_name}</strong>
                  <span>{ret.reason}</span>
                </div>
              )
            },
            {
              key: "items",
              label: "Items",
              sortValue: (ret: OrderReturn) =>
                ret.items.reduce((sum, item) => sum + item.requested_quantity, 0),
              render: (ret: OrderReturn) => (
                <div className="table-cell-list">
                  {ret.items.map((item) => (
                    <span key={item.id}>
                      {item.product_name}: req {item.requested_quantity}
                      {ret.status !== "requested"
                        ? ` (rcv ${item.received_quantity} / +${item.accepted_quantity} stock / ${item.rejected_quantity} rej)`
                        : ""}
                    </span>
                  ))}
                </div>
              )
            },
            {
              key: "status",
              label: "Status",
              sortValue: (ret: OrderReturn) => ret.status,
              render: (ret: OrderReturn) => (
                <div className="table-cell-main">
                  <span
                    className={`status-pill ${ret.status === "requested" ? "warning" : "live"}`}
                  >
                    {ret.status}
                  </span>
                  {ret.inspected_by ? (
                    <span>
                      By {ret.inspected_by}
                      {ret.restocked_at ? " · restocked" : ""}
                    </span>
                  ) : null}
                </div>
              )
            },
            {
              key: "actions",
              label: "Actions",
              render: (ret: OrderReturn) =>
                ret.status === "requested" && onInspectOrderReturn ? (
                  <button
                    className="solid-button table-action"
                    disabled={!canInspectReturns}
                    onClick={() => openInspectReturnModal(ret)}
                    type="button"
                  >
                    Inspect & Restock
                  </button>
                ) : (
                  <span className="table-muted">{ret.status}</span>
                )
            }
          ]}
          emptyMessage="No order returns match the current filter."
          filterSlot={
            <div className="management-filter-pills" role="group" aria-label="Filter returns">
              {(["all", "requested", "inspected"] as const).map((status) => {
                const count =
                  status === "all"
                    ? orderReturns.length
                    : orderReturns.filter((item) => item.status === status).length;
                return (
                  <button
                    aria-pressed={returnFilter === status}
                    className={
                      returnFilter === status
                        ? "solid-button table-action"
                        : "outline-button table-action"
                    }
                    key={status}
                    onClick={() => setReturnFilter(status)}
                    type="button"
                  >
                    {status === "requested"
                      ? `Pending (${count})`
                      : status === "inspected"
                        ? `Inspected (${count})`
                        : `All (${count})`}
                  </button>
                );
              })}
            </div>
          }
          getRowKey={(ret) => ret.id}
          getSearchText={(ret) =>
            `#${ret.id} #${ret.order_id} ${ret.customer_name} ${ret.customer_email} ${ret.reason} ${ret.items.map((item) => item.product_name).join(" ")}`
          }
          initialSortDirection="desc"
          initialSortKey="id"
          rows={filteredReturns}
          searchPlaceholder="Search return #, order #, customer, or reason..."
          tableLabel="Order return inspection table"
        />
      </article>

      <RecordModal
        eyebrow={editingOrderId === null ? "New order" : `Order #${editingOrderId}`}
        isBusy={isSaving}
        isOpen={isEditorOpen}
        onClose={resetForm}
        size="wide"
        statusLabel={canSave ? "Writable" : "Read only"}
        statusTone={canSave ? "live" : undefined}
        title={editingOrderId === null ? "Build customer order" : "Modify order"}
      >
        {isEditorOpen ? (
          <form className="admin-form" onSubmit={handleSubmitOrder}>
            <div className="admin-form-grid">
              <label className="admin-field">
                Customer name
                <input
                  disabled={!canSave}
                  value={form.customer_name}
                  onChange={(event) =>
                    setForm((current) => ({ ...current, customer_name: event.target.value }))
                  }
                  required
                />
              </label>

              <label className="admin-field">
                Customer email
                <input
                  disabled={!canSave}
                  type="email"
                  value={form.customer_email}
                  onChange={(event) =>
                    setForm((current) => ({ ...current, customer_email: event.target.value }))
                  }
                  required
                />
              </label>

              <label className="admin-field">
                Customer phone
                <input
                  disabled={!canSave}
                  type="tel"
                  value={form.customer_phone}
                  onChange={(event) =>
                    setForm((current) => ({ ...current, customer_phone: event.target.value }))
                  }
                  placeholder="Optional"
                />
              </label>

              <label className="admin-field">
                Fulfillment method
                <select
                  disabled={!canSave}
                  value={form.fulfillment_method}
                  onChange={(event) =>
                    setForm((current) => ({
                      ...current,
                      fulfillment_method: event.target.value as FulfillmentMethod
                    }))
                  }
                >
                  <option value="pickup">Pickup</option>
                  {editingOrder?.fulfillment_method === "delivery" ? (
                    <option value="delivery">Delivery</option>
                  ) : null}
                </select>
              </label>
            </div>

            <div className="order-line-editor">
              {form.items.map((item, index) => (
                <div className="order-line-row" key={item.key}>
                  <label className="admin-field">
                    Item {index + 1}
                    <select
                      disabled={!canSave}
                      value={item.product_id}
                      onChange={(event) => updateLine(item.key, { product_id: event.target.value })}
                      required
                    >
                      {products.map((product) => (
                        <option key={product.id} value={product.id}>
                          {product.name} · {currencyFromCents(product.price_cents)} (
                          {product.stock_quantity} left)
                        </option>
                      ))}
                    </select>
                  </label>

                  <label className="admin-field">
                    Qty
                    <input
                      disabled={!canSave}
                      min="1"
                      step="1"
                      type="number"
                      value={item.quantity}
                      onChange={(event) => updateLine(item.key, { quantity: event.target.value })}
                      required
                    />
                  </label>

                  <button
                    className="outline-button"
                    disabled={!canSave || form.items.length === 1}
                    onClick={() => removeLine(item.key)}
                    type="button"
                  >
                    Remove
                  </button>
                </div>
              ))}
            </div>

            <div className="order-form-footer">
              <button
                className="outline-button"
                disabled={!canSave}
                onClick={() =>
                  setForm((current) => ({
                    ...current,
                    items: [
                      ...current.items,
                      newOrderLine(products[0]?.id ? String(products[0].id) : "")
                    ]
                  }))
                }
                type="button"
              >
                Add Item
              </button>
              <strong>{currencyFromCents(previewSubtotal)}</strong>
            </div>

            <div className="form-actions split-actions record-form-actions-sticky">
              <button className="solid-button" disabled={!canSave || isSaving} type="submit">
                {isSaving ? "Saving..." : editingOrderId === null ? "Create Order" : "Save Order"}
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
        eyebrow={fulfillmentOrder ? `Order #${fulfillmentOrder.id}` : "Fulfillment"}
        isBusy={Boolean(fulfillmentOrder && savingFulfillmentId === fulfillmentOrder.id)}
        isOpen={Boolean(fulfillmentOrder)}
        onClose={closeFulfillmentEditor}
        statusLabel={canAdvanceFulfillment ? "Writable" : "Read only"}
        statusTone={canAdvanceFulfillment ? "live" : undefined}
        title="Advance fulfillment"
      >
        {fulfillmentOrder ? (
          <form className="admin-form" onSubmit={handleSubmitFulfillment}>
            <div className="order-status-summary">
              <span
                className={`status-pill ${fulfillmentTone(fulfillmentOrder.fulfillment_status) ?? ""}`}
              >
                {fulfillmentLabel(fulfillmentOrder.fulfillment_status)}
              </span>
              <strong>{fulfillmentLabel(fulfillmentOrder.fulfillment_method)}</strong>
            </div>

            <label className="admin-field">
              Move to
              <select
                disabled={!canAdvanceFulfillment}
                value={fulfillmentDraft.to_status}
                onChange={(event) =>
                  setFulfillmentDraft((current) => ({
                    ...current,
                    to_status: event.target.value as FulfillmentStatus
                  }))
                }
              >
                {fulfillmentNextStatuses.map((status) => (
                  <option key={status} value={status}>
                    {fulfillmentLabel(status)}
                  </option>
                ))}
              </select>
            </label>

            <label className="admin-field">
              Note
              <textarea
                disabled={!canAdvanceFulfillment}
                onChange={(event) =>
                  setFulfillmentDraft((current) => ({ ...current, note: event.target.value }))
                }
                placeholder="Optional handoff note"
                rows={3}
                value={fulfillmentDraft.note}
              />
            </label>

            {fulfillmentDraft.to_status === "canceled" &&
            fulfillmentOrder.fulfillment_status !== "received" ? (
              <p className="return-policy-callout">
                Post-picking policy: cancelling from{" "}
                <strong>{fulfillmentLabel(fulfillmentOrder.fulfillment_status)}</strong> releases
                offers only and does NOT automatically restock inventory. Log a return to inspect
                and restock returned items.
              </p>
            ) : null}

            <div className="form-actions split-actions record-form-actions-sticky">
              <button
                className="solid-button"
                disabled={
                  !canAdvanceFulfillment ||
                  fulfillmentNextStatuses.length === 0 ||
                  savingFulfillmentId === fulfillmentOrder.id
                }
                type="submit"
              >
                {savingFulfillmentId === fulfillmentOrder.id ? "Saving..." : "Advance Status"}
              </button>
              <button
                className="outline-button"
                disabled={savingFulfillmentId === fulfillmentOrder.id}
                onClick={closeFulfillmentEditor}
                type="button"
              >
                Cancel
              </button>
            </div>
          </form>
        ) : null}
      </RecordModal>

      <RecordModal
        eyebrow="Fulfillment history"
        isOpen={Boolean(historyOrder)}
        onClose={() => setHistoryOrderId(null)}
        statusLabel={historyOrder ? fulfillmentLabel(historyOrder.fulfillment_status) : undefined}
        statusTone={historyOrder ? fulfillmentTone(historyOrder.fulfillment_status) : undefined}
        title={
          historyOrder
            ? `Order #${historyOrder.id} · ${historyOrder.customer_name}`
            : "Fulfillment history"
        }
      >
        {historyOrder ? (
          historyOrder.fulfillment_history.length === 0 ? (
            <p>No fulfillment transitions have been recorded yet.</p>
          ) : (
            <div className="order-history-list">
              {historyOrder.fulfillment_history.map((entry) => (
                <div className="order-history-item" key={entry.id}>
                  <span>
                    {entry.from_status ? fulfillmentLabel(entry.from_status) : "New"} to{" "}
                    {fulfillmentLabel(entry.to_status)}
                  </span>
                  <strong>{entry.changed_by}</strong>
                  <small>{formatOrderDate(entry.happened_at)}</small>
                  {entry.note ? <p>{entry.note}</p> : null}
                </div>
              ))}
            </div>
          )
        ) : null}
      </RecordModal>

      <RecordModal
        eyebrow={creatingReturnOrder ? `Order #${creatingReturnOrder.id}` : "Log return"}
        isBusy={isSubmittingReturn}
        isOpen={creatingReturnOrder !== null}
        onClose={() => {
          if (!isSubmittingReturn) setCreatingReturnOrder(null);
        }}
        size="wide"
        statusLabel={canAdvanceFulfillment ? "Writable" : "Read only"}
        statusTone={canAdvanceFulfillment ? "live" : undefined}
        title={
          creatingReturnOrder ? `Log hardware return for #${creatingReturnOrder.id}` : "Log return"
        }
      >
        {creatingReturnOrder ? (
          <form className="admin-form" onSubmit={(event) => void handleSubmitReturn(event)}>
            <label className="admin-field">
              Return reason
              <input
                disabled={!canAdvanceFulfillment || isSubmittingReturn}
                placeholder="Customer returned unused fittings / wrong voltage"
                required
                value={returnReason}
                onChange={(event) => setReturnReason(event.target.value)}
              />
            </label>
            <div className="return-inspection-list">
              {(() => {
                const remainingMap = remainingReturnableByProduct(
                  creatingReturnOrder,
                  orderReturns
                );
                return creatingReturnOrder.items.map((line) => {
                  const maxQty = remainingMap.get(line.product_id) ?? 0;
                  return (
                    <div className="return-inspection-row" key={line.product_id}>
                      <div className="return-inspection-row-head">
                        <strong>{line.product_name}</strong>
                        <span>Max returnable: {maxQty}</span>
                      </div>
                      <label className="admin-field">
                        Return quantity
                        <input
                          disabled={!canAdvanceFulfillment || isSubmittingReturn || maxQty === 0}
                          max={maxQty}
                          min={0}
                          step={1}
                          type="number"
                          value={returnQuantities[line.product_id] ?? "0"}
                          onChange={(event) =>
                            setReturnQuantities((current) => ({
                              ...current,
                              [line.product_id]: event.target.value
                            }))
                          }
                        />
                      </label>
                    </div>
                  );
                });
              })()}
            </div>
            <div className="form-actions split-actions record-form-actions-sticky">
              <button
                className="solid-button"
                disabled={!canAdvanceFulfillment || isSubmittingReturn}
                type="submit"
              >
                {isSubmittingReturn ? "Logging..." : "Create Return Request"}
              </button>
              <button
                className="outline-button"
                disabled={isSubmittingReturn}
                onClick={() => setCreatingReturnOrder(null)}
                type="button"
              >
                Cancel
              </button>
            </div>
          </form>
        ) : null}
      </RecordModal>

      <RecordModal
        eyebrow={inspectingReturn ? `Return #${inspectingReturn.id}` : "Inspect return"}
        isBusy={isSubmittingInspection}
        isOpen={inspectingReturn !== null}
        onClose={() => {
          if (!isSubmittingInspection) setInspectingReturn(null);
        }}
        size="wide"
        statusLabel={canInspectReturns ? "Writable" : "Read only"}
        statusTone={canInspectReturns ? "live" : undefined}
        title={
          inspectingReturn
            ? `Inspect & restock order #${inspectingReturn.order_id}`
            : "Inspect return"
        }
      >
        {inspectingReturn ? (
          <form className="admin-form" onSubmit={(event) => void handleSubmitInspection(event)}>
            <p className="return-policy-callout">
              Only <strong>Accepted</strong> units return to sellable stock (
              {totalInspectAcceptedUnits(inspectionDrafts)} unit(s) total). Rejected units remain
              out of stock.
            </p>
            <label className="admin-field">
              Inspection summary note
              <input
                disabled={!canInspectReturns || isSubmittingInspection}
                placeholder="Checked seals, blades, and packaging condition"
                value={inspectionNote}
                onChange={(event) => setInspectionNote(event.target.value)}
              />
            </label>
            <div className="return-inspection-list">
              {inspectingReturn.items.map((item) => {
                const draft = inspectionDrafts.find(
                  (entry) => entry.product_id === item.product_id
                ) ?? {
                  product_id: item.product_id,
                  received_quantity: item.requested_quantity,
                  accepted_quantity: item.requested_quantity,
                  rejected_quantity: 0,
                  condition_note: ""
                };
                return (
                  <div className="return-inspection-row" key={item.id}>
                    <div className="return-inspection-row-head">
                      <strong>{item.product_name}</strong>
                      <span>Requested: {item.requested_quantity}</span>
                    </div>
                    <div className="return-inspection-grid">
                      <label className="admin-field">
                        Received
                        <input
                          disabled={!canInspectReturns || isSubmittingInspection}
                          max={item.requested_quantity}
                          min={0}
                          step={1}
                          type="number"
                          value={draft.received_quantity}
                          onChange={(event) =>
                            updateInspectionLine(item.product_id, {
                              received_quantity: Math.max(0, Number(event.target.value) || 0)
                            })
                          }
                        />
                      </label>
                      <label className="admin-field">
                        Accepted (restock)
                        <input
                          disabled={!canInspectReturns || isSubmittingInspection}
                          max={draft.received_quantity}
                          min={0}
                          step={1}
                          type="number"
                          value={draft.accepted_quantity}
                          onChange={(event) =>
                            updateInspectionLine(item.product_id, {
                              accepted_quantity: Math.max(0, Number(event.target.value) || 0)
                            })
                          }
                        />
                      </label>
                      <label className="admin-field">
                        Rejected (scrap)
                        <input
                          disabled={!canInspectReturns || isSubmittingInspection}
                          max={draft.received_quantity}
                          min={0}
                          step={1}
                          type="number"
                          value={draft.rejected_quantity}
                          onChange={(event) =>
                            updateInspectionLine(item.product_id, {
                              rejected_quantity: Math.max(0, Number(event.target.value) || 0)
                            })
                          }
                        />
                      </label>
                    </div>
                    <label className="admin-field">
                      Condition note
                      <input
                        disabled={!canInspectReturns || isSubmittingInspection}
                        placeholder="Optional condition note (opened box, bent teeth, etc.)"
                        value={draft.condition_note ?? ""}
                        onChange={(event) =>
                          updateInspectionLine(item.product_id, {
                            condition_note: event.target.value
                          })
                        }
                      />
                    </label>
                  </div>
                );
              })}
            </div>
            <div className="form-actions split-actions record-form-actions-sticky">
              <button
                className="solid-button"
                disabled={!canInspectReturns || isSubmittingInspection}
                type="submit"
              >
                {isSubmittingInspection ? "Restocking..." : "Complete Inspection & Restock"}
              </button>
              <button
                className="outline-button"
                disabled={isSubmittingInspection}
                onClick={() => setInspectingReturn(null)}
                type="button"
              >
                Cancel
              </button>
            </div>
          </form>
        ) : null}
      </RecordModal>

      <ConfirmModal
        confirmLabel="Delete order"
        eyebrow="Order removal"
        isConfirming={confirmDeleteOrder !== null && deletingOrderId === confirmDeleteOrder.id}
        isOpen={confirmDeleteOrder !== null}
        message={
          confirmDeleteOrder
            ? `Delete order #${confirmDeleteOrder.id} for ${confirmDeleteOrder.customer_name}?`
            : ""
        }
        onCancel={() => setConfirmDeleteOrder(null)}
        onConfirm={executeDeleteOrder}
        title={confirmDeleteOrder ? `Delete order #${confirmDeleteOrder.id}` : "Delete order"}
        tone="danger"
      />
    </section>
  );
}
