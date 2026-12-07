import { useEffect, useMemo, useRef, useState } from "react";

import { orderTotalCents } from "@/app/adminHelpers";
import { downloadBlob } from "@/app/utils";
import { escapeCsvCell } from "@/shared/csv";
import { currencyFromCents, formatOrderDate, formatRelativeTime } from "@/shared/formatters";
import { useNotifications } from "@/shared/notifications";
import type { ActivityItem, AdminDashboardPayload } from "../types";
import type {
  FulfillmentStatus,
  Order,
  OrderReturn,
  UpdateOrderFulfillmentInput
} from "@/modules/orders/types";
import type { Payment, PaymentStockException } from "@/modules/payments/types";
import { buildOperationsQueueItem, type Priority } from "./operationsQueue";

type SavedView =
  | "all"
  | "requires-action"
  | "high-priority"
  | "payment-issues"
  | "payment-failed"
  | "fulfillment-delayed"
  | "recent";
type SortKey = "id" | "customer" | "value" | "priority" | "updated";

type OperationsConsoleProps = {
  activity: ActivityItem[];
  canCreateOrders?: boolean;
  canReadOrders?: boolean;
  canReadPayments?: boolean;
  canRefresh: boolean;
  canUpdateOrders?: boolean;
  dashboard: AdminDashboardPayload;
  demoMode: boolean;
  onOpenFulfillment?: () => void;
  onOpenOrders?: () => void;
  onOpenPayments?: () => void;
  onOpenSelectedOrders?: (orderIds: number[]) => void;
  onRefresh: () => void;
  onUpdateOrderFulfillment?: (
    orderId: number,
    input: UpdateOrderFulfillmentInput
  ) => Promise<Order>;
  orders: Order[];
  orderReturns?: OrderReturn[];
  payments: Payment[];
  stockExceptions?: PaymentStockException[];
};

const NEXT_FULFILLMENT_STAGE: Record<
  "pickup" | "delivery",
  Partial<Record<FulfillmentStatus, FulfillmentStatus>>
> = {
  pickup: {
    received: "picking",
    picking: "packed",
    packed: "ready_for_pickup",
    ready_for_pickup: "completed"
  },
  delivery: {
    received: "picking",
    picking: "packed",
    packed: "out_for_delivery",
    out_for_delivery: "delivered"
  }
};

function nextBulkFulfillmentStatus(order: Order): FulfillmentStatus | null {
  return NEXT_FULFILLMENT_STAGE[order.fulfillment_method]?.[order.fulfillment_status] ?? null;
}

function formatOrderChannel(channel?: string): string {
  const normalized = (channel ?? "web").trim().toLowerCase();
  if (normalized === "admin") return "Admin";
  if (normalized === "pos") return "POS";
  if (normalized === "web" || !normalized) return "Web";
  return `${normalized.charAt(0).toUpperCase()}${normalized.slice(1)}`;
}

const savedViews: { label: string; value: SavedView }[] = [
  { label: "Requires action", value: "requires-action" },
  { label: "High priority", value: "high-priority" },
  { label: "Payment issues", value: "payment-issues" },
  { label: "Payment failed", value: "payment-failed" },
  { label: "Fulfilment delayed", value: "fulfillment-delayed" },
  { label: "Recently updated", value: "recent" }
];

const priorityRank: Record<Priority, number> = { High: 0, Medium: 1, Normal: 2, Resolved: 3 };

function statusClass(value: string): string {
  return value.toLowerCase().replaceAll(" ", "-").replaceAll("_", "-");
}

function sentenceCase(value: string): string {
  return value.replaceAll("_", " ").replace(/^./, (first) => first.toUpperCase());
}

function SvgIcon({
  name
}: {
  name:
    | "alert"
    | "check"
    | "chevron"
    | "clock"
    | "close"
    | "columns"
    | "help"
    | "orders"
    | "refresh"
    | "search";
}) {
  const paths = {
    alert: (
      <>
        <path d="M12 9v4" />
        <path d="M12 17h.01" />
        <path d="M10.3 3.7 2.7 17a2 2 0 0 0 1.7 3h15.2a2 2 0 0 0 1.7-3L13.7 3.7a2 2 0 0 0-3.4 0Z" />
      </>
    ),
    check: <path d="m5 12 4 4L19 6" />,
    chevron: <path d="m9 18 6-6-6-6" />,
    clock: (
      <>
        <circle cx="12" cy="12" r="9" />
        <path d="M12 7v5l3 2" />
      </>
    ),
    close: (
      <>
        <path d="m6 6 12 12" />
        <path d="m18 6-12 12" />
      </>
    ),
    columns: (
      <>
        <rect x="3" y="4" width="18" height="16" rx="2" />
        <path d="M9 4v16M15 4v16" />
      </>
    ),
    help: (
      <>
        <circle cx="12" cy="12" r="9" />
        <path d="M9.8 9a2.4 2.4 0 1 1 3.2 2.3c-.7.3-1 .8-1 1.7" />
        <path d="M12 17h.01" />
      </>
    ),
    orders: (
      <>
        <path d="M6 3h12v18H6z" />
        <path d="M9 8h6M9 12h6M9 16h4" />
      </>
    ),
    refresh: (
      <>
        <path d="M20 7v5h-5" />
        <path d="M4 17v-5h5" />
        <path d="M6.1 9a7 7 0 0 1 11.5-2.6L20 9M4 15l2.4 2.6A7 7 0 0 0 18 15" />
      </>
    ),
    search: (
      <>
        <circle cx="11" cy="11" r="7" />
        <path d="m20 20-4-4" />
      </>
    )
  };
  return (
    <svg
      aria-hidden="true"
      className="console-icon"
      fill="none"
      viewBox="0 0 24 24"
      stroke="currentColor"
      strokeLinecap="round"
      strokeLinejoin="round"
      strokeWidth="1.8"
    >
      {paths[name]}
    </svg>
  );
}

export function OperationsConsole({
  activity,
  canCreateOrders = true,
  canReadOrders = true,
  canReadPayments = true,
  canRefresh,
  canUpdateOrders = false,
  dashboard,
  demoMode,
  onOpenFulfillment,
  onOpenOrders,
  onOpenPayments,
  onOpenSelectedOrders,
  onRefresh,
  onUpdateOrderFulfillment,
  orderReturns = [],
  orders,
  payments,
  stockExceptions = []
}: OperationsConsoleProps) {
  const { notify, notifyError } = useNotifications();
  const [savedView, setSavedView] = useState<SavedView>("requires-action");
  const [query, setQuery] = useState("");
  const [paymentFilter, setPaymentFilter] = useState("all");
  const [methodFilter, setMethodFilter] = useState("all");
  const [priorityFilter, setPriorityFilter] = useState("all");
  const [dateFilter, setDateFilter] = useState("all");
  const [sort, setSort] = useState<{ key: SortKey; direction: "asc" | "desc" }>({
    key: "priority",
    direction: "asc"
  });
  const [selectedIds, setSelectedIds] = useState<Set<number>>(new Set());
  const [isBulkAdvancing, setIsBulkAdvancing] = useState(false);
  const [detailId, setDetailId] = useState<number | null>(null);
  const [showMobileFilters, setShowMobileFilters] = useState(false);
  const [referenceNow, setReferenceNow] = useState(() => Date.now());
  const closeButtonRef = useRef<HTMLButtonElement>(null);
  const drawerRef = useRef<HTMLElement | null>(null);
  const openerRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    const updateClock = () => setReferenceNow(Date.now());
    const intervalId = window.setInterval(updateClock, 60_000);
    return () => {
      window.clearInterval(intervalId);
    };
  }, []);

  const newestPaymentByOrderId = useMemo(() => {
    const map = new Map<number, { payment: Payment; updatedAtMs: number }>();
    for (const payment of payments) {
      const updatedAtMs = Date.parse(payment.updated_at) || 0;
      const existing = map.get(payment.order_id);
      if (!existing || updatedAtMs > existing.updatedAtMs) {
        map.set(payment.order_id, { payment, updatedAtMs });
      }
    }
    return map;
  }, [payments]);

  const queue = useMemo(
    () =>
      orders.map((order) =>
        buildOperationsQueueItem(
          order,
          newestPaymentByOrderId.get(order.id)?.payment ?? null,
          canReadPayments
        )
      ),
    [canReadPayments, newestPaymentByOrderId, orders]
  );

  const {
    paymentIssues,
    delayed,
    requiresAction,
    highPriority,
    latestTimestamp,
    latestTimestampMs
  } = useMemo(() => {
    let issuesCount = 0;
    let delayedCount = 0;
    let actionCount = 0;
    let highCount = 0;
    let maxUpdatedAt = "";
    let maxUpdatedAtMs = 0;

    for (const item of queue) {
      const isCanceled = item.order.fulfillment_status === "canceled";
      if (
        !isCanceled &&
        (item.paymentStatus === "Failed" ||
          item.paymentStatus === "Pending" ||
          item.paymentStatus === "Not recorded")
      ) {
        issuesCount += 1;
      }
      if (
        item.order.fulfillment_status === "received" ||
        item.order.fulfillment_status === "picking"
      ) {
        delayedCount += 1;
      }
      if (item.requiresAction) {
        actionCount += 1;
      }
      if (item.priority === "High") {
        highCount += 1;
      }
      if (item.updatedAtMs > maxUpdatedAtMs) {
        maxUpdatedAtMs = item.updatedAtMs;
        maxUpdatedAt = item.updatedAt;
      }
    }

    return {
      paymentIssues: issuesCount,
      delayed: delayedCount,
      requiresAction: actionCount,
      highPriority: highCount,
      latestTimestamp: maxUpdatedAt,
      latestTimestampMs: maxUpdatedAtMs
    };
  }, [queue]);

  const detailItem = useMemo(
    () => (detailId === null ? null : (queue.find((item) => item.order.id === detailId) ?? null)),
    [detailId, queue]
  );

  const effectiveNow =
    dateFilter !== "all" || savedView === "recent" ? referenceNow || latestTimestampMs : 0;

  const filteredQueue = useMemo(() => {
    const lowerQuery = query.trim().toLowerCase();
    const now = effectiveNow;
    const filtered = queue.filter((item) => {
      const matchesQuery =
        !lowerQuery ||
        [
          item.order.id,
          item.order.customer_name,
          item.order.customer_email,
          item.issue,
          item.assignedTo
        ].some((value) => String(value).toLowerCase().includes(lowerQuery));
      const matchesPayment = paymentFilter === "all" || item.paymentStatus === paymentFilter;
      const matchesMethod =
        methodFilter === "all" || item.order.fulfillment_method === methodFilter;
      const matchesPriority = priorityFilter === "all" || item.priority === priorityFilter;
      const age = now - item.updatedAtMs;
      const matchesDate =
        dateFilter === "all" ||
        (dateFilter === "today" && age <= 86_400_000) ||
        (dateFilter === "7-days" && age <= 604_800_000) ||
        (dateFilter === "30-days" && age <= 2_592_000_000);
      const matchesView =
        savedView === "all" ||
        (savedView === "requires-action" && item.requiresAction) ||
        (savedView === "high-priority" && item.priority === "High") ||
        (savedView === "payment-issues" &&
          item.order.fulfillment_status !== "canceled" &&
          (item.paymentStatus === "Failed" ||
            item.paymentStatus === "Pending" ||
            item.paymentStatus === "Not recorded")) ||
        (savedView === "payment-failed" &&
          item.order.fulfillment_status !== "canceled" &&
          item.paymentStatus === "Failed") ||
        (savedView === "fulfillment-delayed" &&
          (item.order.fulfillment_status === "received" ||
            item.order.fulfillment_status === "picking")) ||
        (savedView === "recent" && age <= 604_800_000);
      return (
        matchesQuery &&
        matchesPayment &&
        matchesMethod &&
        matchesPriority &&
        matchesDate &&
        matchesView
      );
    });

    return [...filtered].sort((left, right) => {
      const factor = sort.direction === "asc" ? 1 : -1;
      if (sort.key === "id") return (left.order.id - right.order.id) * factor;
      if (sort.key === "value")
        return (orderTotalCents(left.order) - orderTotalCents(right.order)) * factor;
      if (sort.key === "priority")
        return (priorityRank[left.priority] - priorityRank[right.priority]) * factor;
      if (sort.key === "updated") return (left.updatedAtMs - right.updatedAtMs) * factor;
      return left.order.customer_name.localeCompare(right.order.customer_name) * factor;
    });
  }, [
    dateFilter,
    effectiveNow,
    methodFilter,
    paymentFilter,
    priorityFilter,
    query,
    queue,
    savedView,
    sort
  ]);

  const visibleSelectedIds = useMemo(() => {
    const visible = new Set(filteredQueue.map((item) => item.order.id));
    return new Set([...selectedIds].filter((id) => visible.has(id)));
  }, [filteredQueue, selectedIds]);

  const allVisibleSelected =
    filteredQueue.length > 0 && filteredQueue.every((item) => selectedIds.has(item.order.id));
  const hasFilters =
    query ||
    paymentFilter !== "all" ||
    methodFilter !== "all" ||
    priorityFilter !== "all" ||
    dateFilter !== "all" ||
    savedView !== "requires-action";
  const isDrawerOpen = detailItem !== null;

  useEffect(() => {
    if (!isDrawerOpen) return;

    openerRef.current =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const previousOverflow = document.body.style.overflow;
    document.body.style.overflow = "hidden";

    const getFocusables = () =>
      Array.from(
        drawerRef.current?.querySelectorAll<HTMLElement>(
          "button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex='-1'])"
        ) ?? []
      ).filter((element) => element.offsetParent !== null);

    const frameId = window.requestAnimationFrame(() => {
      const drawer = drawerRef.current;
      if (!drawer) return;
      (closeButtonRef.current ?? getFocusables()[0] ?? drawer).focus();
    });

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setDetailId(null);
        return;
      }

      if (event.key !== "Tab") {
        return;
      }

      const focusables = getFocusables();
      if (focusables.length === 0) {
        event.preventDefault();
        drawerRef.current?.focus();
        return;
      }

      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      const active = document.activeElement as HTMLElement | null;

      if (!active || !drawerRef.current?.contains(active)) {
        event.preventDefault();
        first.focus();
      } else if (event.shiftKey && active === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && active === last) {
        event.preventDefault();
        first.focus();
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.cancelAnimationFrame(frameId);
      window.removeEventListener("keydown", onKeyDown);
      document.body.style.overflow = previousOverflow;
      if (openerRef.current?.isConnected) {
        openerRef.current.focus();
      }
    };
  }, [isDrawerOpen]);

  const selectView = (view: SavedView) => {
    setSavedView(view);
    setPaymentFilter("all");
    setPriorityFilter("all");
  };

  const clearFilters = () => {
    setQuery("");
    setPaymentFilter("all");
    setMethodFilter("all");
    setPriorityFilter("all");
    setDateFilter("all");
    setSavedView("requires-action");
  };

  const changeSort = (key: SortKey) =>
    setSort((current) =>
      current.key === key
        ? { key, direction: current.direction === "asc" ? "desc" : "asc" }
        : { key, direction: "asc" }
    );
  const sortLabel = (key: SortKey) =>
    sort.key === key ? (sort.direction === "asc" ? "ascending" : "descending") : "none";
  const toggleRow = (id: number) =>
    setSelectedIds((current) => {
      const next = new Set(current);
      if (next.has(id)) {
        next.delete(id);
      } else {
        next.add(id);
      }
      return next;
    });

  const metrics = [
    {
      label: "Orders in view",
      value: orders.length,
      detail: `${dashboard.live_metrics.orders_awaiting_fulfillment} awaiting fulfilment`,
      tone: "neutral",
      view: "all" as SavedView
    },
    {
      label: "Requires action",
      value: requiresAction,
      detail: `${highPriority} high priority`,
      tone: requiresAction ? "warning" : "success",
      view: "requires-action" as SavedView
    },
    {
      label: "Payment issues",
      value: canReadPayments ? paymentIssues : "—",
      detail: !canReadPayments
        ? "Requires payment access"
        : paymentIssues
          ? "Review before fulfilment"
          : "No exceptions",
      tone: !canReadPayments ? "neutral" : paymentIssues ? "danger" : "success",
      view: "payment-issues" as SavedView
    },
    {
      label: "Fulfilment delayed",
      value: delayed,
      detail: delayed ? "Orders need follow-up" : "Flow is on track",
      tone: delayed ? "warning" : "success",
      view: "fulfillment-delayed" as SavedView
    }
  ];

  return (
    <section className="operations-console" aria-labelledby="console-title">
      <header className="console-page-header">
        <div>
          <div className="console-title-row">
            <p className="eyebrow">Store operations</p>
            <span className={`console-health ${demoMode ? "warning" : "live"}`}>
              {demoMode ? "Demo data" : "Systems operational"}
            </span>
          </div>
          <h2 id="console-title">Ekoway Console</h2>
          <p>
            Monitor exceptions, prioritise urgent orders and take action without leaving the queue.
          </p>
        </div>
        <div className="console-header-actions">
          <span className="console-updated">
            <SvgIcon name="clock" />
            Last updated {latestTimestamp ? formatOrderDate(latestTimestamp) : "just now"}
          </span>
          <a
            className="console-icon-button"
            href="#console-help"
            aria-label="Open console help"
            title="Console help"
          >
            <SvgIcon name="help" />
          </a>
          <button
            className="console-secondary-button"
            disabled={!canRefresh}
            onClick={onRefresh}
            title={
              canRefresh
                ? "Refresh operational data"
                : "You do not have permission to refresh operational data"
            }
            type="button"
          >
            <SvgIcon name="refresh" />
            Refresh
          </button>
          {canCreateOrders && onOpenOrders ? (
            <button className="console-primary-button" onClick={onOpenOrders} type="button">
              <SvgIcon name="orders" />
              Create order
            </button>
          ) : null}
        </div>
      </header>

      {demoMode ? (
        <div className="console-banner" role="status">
          <SvgIcon name="alert" />
          <div>
            <strong>Live services are unavailable</strong>
            <span>
              Showing fallback data. Write actions remain disabled until the connection is restored.
            </span>
          </div>
        </div>
      ) : null}

      <div className="console-metric-grid" aria-label="Operational summary">
        {metrics.map((metric) => (
          <button
            className={`console-metric-card ${metric.tone}`}
            key={metric.label}
            onClick={() => selectView(metric.view)}
            type="button"
          >
            <span className="console-metric-label">
              {metric.label}
              <SvgIcon name="chevron" />
            </span>
            <strong>{metric.value}</strong>
            <span>{metric.detail}</span>
          </button>
        ))}
      </div>

      {paymentIssues > 0 ? (
        <aside className="console-exception" aria-label="Active operational alert">
          <span className="console-alert-icon">
            <SvgIcon name="alert" />
          </span>
          <div>
            <span className="console-alert-kicker">Needs attention · Payment operations</span>
            <strong>
              {paymentIssues} {paymentIssues === 1 ? "order has" : "orders have"} an unresolved
              payment exception
            </strong>
            <p>
              Verify settlement or failure details before releasing affected orders to fulfilment.
            </p>
          </div>
          {canReadPayments && onOpenPayments ? (
            <button onClick={onOpenPayments} type="button">
              Review payments <SvgIcon name="chevron" />
            </button>
          ) : null}
        </aside>
      ) : null}

      {(() => {
        const openStockExceptionCount = stockExceptions.filter((item) => !item.resolved_at).length;
        const pendingReturnCount = orderReturns.filter(
          (item) => item.status === "requested"
        ).length;
        if (openStockExceptionCount === 0 && pendingReturnCount === 0) return null;
        return (
          <aside
            className="console-ops-alerts"
            aria-label="Open stock exceptions and return inspections"
          >
            {openStockExceptionCount > 0 ? (
              <div className="console-ops-alert-card">
                <div>
                  <span className="console-alert-kicker">Late-payment stock exceptions</span>
                  <strong>
                    {openStockExceptionCount} open{" "}
                    {openStockExceptionCount === 1 ? "exception" : "exceptions"} waiting for review
                  </strong>
                  <p>Re-reserve warehouse stock or acknowledge after issuing a refund.</p>
                </div>
                {canReadPayments && onOpenPayments ? (
                  <button className="solid-button" onClick={onOpenPayments} type="button">
                    Review stock exceptions
                  </button>
                ) : null}
              </div>
            ) : null}
            {pendingReturnCount > 0 ? (
              <div className="console-ops-alert-card">
                <div>
                  <span className="console-alert-kicker">Return inspection queue</span>
                  <strong>
                    {pendingReturnCount} {pendingReturnCount === 1 ? "return" : "returns"} awaiting
                    condition inspection
                  </strong>
                  <p>Record accepted and rejected quantities to restock sellable units safely.</p>
                </div>
                {canReadOrders && onOpenOrders ? (
                  <button className="outline-button" onClick={onOpenOrders} type="button">
                    Inspect returns
                  </button>
                ) : null}
              </div>
            ) : null}
          </aside>
        );
      })()}

      <section className="console-workspace" aria-labelledby="queue-title">
        <div className="console-section-heading">
          <div>
            <p className="eyebrow">Priority work queue</p>
            <h3 id="queue-title">Orders requiring review</h3>
            <p>
              {filteredQueue.length} {filteredQueue.length === 1 ? "result" : "results"} · sorted by{" "}
              {sort.key}
            </p>
          </div>
        </div>

        <div className="console-saved-views" aria-label="Saved views">
          {savedViews.map((view) => (
            <button
              aria-pressed={savedView === view.value}
              className={savedView === view.value ? "active" : ""}
              key={view.value}
              onClick={() => selectView(view.value)}
              type="button"
            >
              {view.label}
              {view.value === "requires-action" ? <span>{requiresAction}</span> : null}
            </button>
          ))}
        </div>

        <div className={`console-filter-bar ${showMobileFilters ? "filters-open" : ""}`}>
          <label className="console-search">
            <span className="sr-only">Search the work queue</span>
            <SvgIcon name="search" />
            <input
              onChange={(event) => setQuery(event.target.value)}
              placeholder="Search order, customer or issue"
              type="search"
              value={query}
            />
          </label>
          <button
            aria-expanded={showMobileFilters}
            className="console-mobile-filter-toggle"
            onClick={() => setShowMobileFilters((current) => !current)}
            type="button"
          >
            <SvgIcon name="columns" />
            Filters{hasFilters ? <span aria-label="Filters applied">•</span> : null}
          </button>
          <label>
            <span>Payment</span>
            <select
              aria-label="Payment status"
              onChange={(event) => setPaymentFilter(event.target.value)}
              value={paymentFilter}
            >
              <option value="all">All statuses</option>
              <option>Failed</option>
              <option>Pending</option>
              <option>Captured</option>
              <option>Refunded</option>
              <option value="Not recorded">Not recorded</option>
            </select>
          </label>
          <label>
            <span>Fulfilment</span>
            <select
              aria-label="Fulfilment method"
              onChange={(event) => setMethodFilter(event.target.value)}
              value={methodFilter}
            >
              <option value="all">All methods</option>
              <option value="pickup">Pickup</option>
              <option value="delivery">Delivery</option>
            </select>
          </label>
          <label>
            <span>Priority</span>
            <select
              aria-label="Priority"
              onChange={(event) => setPriorityFilter(event.target.value)}
              value={priorityFilter}
            >
              <option value="all">All priorities</option>
              <option>High</option>
              <option>Medium</option>
              <option>Normal</option>
              <option>Resolved</option>
            </select>
          </label>
          <label>
            <span>Updated</span>
            <select
              aria-label="Date range"
              onChange={(event) => setDateFilter(event.target.value)}
              value={dateFilter}
            >
              <option value="all">Any time</option>
              <option value="today">Today</option>
              <option value="7-days">Last 7 days</option>
              <option value="30-days">Last 30 days</option>
            </select>
          </label>
          {hasFilters ? (
            <button className="console-clear-filters" onClick={clearFilters} type="button">
              Clear all filters
            </button>
          ) : null}
        </div>

        {visibleSelectedIds.size > 0 ? (
          <div className="console-bulk-bar" role="status">
            <strong>{visibleSelectedIds.size} selected</strong>
            <span>Bulk actions apply only to the selected orders.</span>
            <div>
              {onUpdateOrderFulfillment && canUpdateOrders ? (
                <button
                  disabled={
                    isBulkAdvancing ||
                    !filteredQueue.some(
                      (item) =>
                        visibleSelectedIds.has(item.order.id) &&
                        nextBulkFulfillmentStatus(item.order) !== null
                    )
                  }
                  onClick={() => {
                    const eligible = filteredQueue
                      .filter((item) => visibleSelectedIds.has(item.order.id))
                      .map((item) => ({
                        order: item.order,
                        next: nextBulkFulfillmentStatus(item.order)
                      }))
                      .filter(
                        (entry): entry is { order: Order; next: FulfillmentStatus } =>
                          entry.next !== null
                      );
                    if (eligible.length === 0) return;
                    setIsBulkAdvancing(true);
                    void (async () => {
                      const succeededIds = new Set<number>();
                      for (const entry of eligible) {
                        try {
                          await onUpdateOrderFulfillment(entry.order.id, {
                            to_status: entry.next,
                            note: "Advanced via bulk action"
                          });
                          succeededIds.add(entry.order.id);
                        } catch (error) {
                          notifyError(error, {
                            operation: `advance order #${entry.order.id}`,
                            scope: "orders"
                          });
                        }
                      }
                      setIsBulkAdvancing(false);
                      if (succeededIds.size > 0) {
                        setSelectedIds(
                          (current) => new Set([...current].filter((id) => !succeededIds.has(id)))
                        );
                        notify({
                          severity: "success",
                          title: "Orders updated",
                          message: `Advanced ${succeededIds.size} ${succeededIds.size === 1 ? "order" : "orders"} to the next stage.`,
                          scope: "orders"
                        });
                      }
                    })();
                  }}
                  type="button"
                >
                  {isBulkAdvancing ? "Advancing..." : "Advance stage"}
                </button>
              ) : null}
              <button
                onClick={() => {
                  const chosen = filteredQueue.filter((item) =>
                    visibleSelectedIds.has(item.order.id)
                  );
                  if (chosen.length === 0) return;
                  const rows = [
                    ["Order #", "Customer", "Email", "Channel", "Method", "Status", "Total (MYR)"]
                      .map(escapeCsvCell)
                      .join(","),
                    ...chosen.map((item) =>
                      [
                        `#${item.order.id}`,
                        item.order.customer_name,
                        item.order.customer_email,
                        formatOrderChannel(item.order.channel),
                        item.order.fulfillment_method,
                        item.order.fulfillment_status,
                        (orderTotalCents(item.order) / 100).toFixed(2)
                      ]
                        .map(escapeCsvCell)
                        .join(",")
                    )
                  ];
                  const blob = new Blob([rows.join("\n")], { type: "text/csv;charset=utf-8" });
                  downloadBlob(blob, `ekoway-selected-orders-${chosen.length}.csv`);
                }}
                type="button"
              >
                Export CSV
              </button>
              {onOpenSelectedOrders || onOpenOrders ? (
                <button
                  onClick={() => {
                    const ids = Array.from(visibleSelectedIds);
                    if (onOpenSelectedOrders) {
                      onOpenSelectedOrders(ids);
                    } else {
                      onOpenOrders?.();
                    }
                  }}
                  type="button"
                >
                  Open in Orders
                </button>
              ) : null}
              <button onClick={() => setSelectedIds(new Set())} type="button">
                Clear selection
              </button>
            </div>
          </div>
        ) : null}

        <div className="console-table-wrap">
          <table className="console-table">
            <caption className="sr-only">Operational order work queue</caption>
            <thead>
              <tr>
                <th className="console-checkbox-cell" scope="col">
                  <input
                    aria-label="Select all visible orders"
                    checked={allVisibleSelected}
                    onChange={() =>
                      setSelectedIds((current) => {
                        const next = new Set(current);
                        if (allVisibleSelected)
                          filteredQueue.forEach((item) => next.delete(item.order.id));
                        else filteredQueue.forEach((item) => next.add(item.order.id));
                        return next;
                      })
                    }
                    type="checkbox"
                  />
                </th>
                <th aria-sort={sortLabel("id")} scope="col">
                  <button onClick={() => changeSort("id")} type="button">
                    Order
                  </button>
                </th>
                <th aria-sort={sortLabel("customer")} scope="col">
                  <button onClick={() => changeSort("customer")} type="button">
                    Customer
                  </button>
                </th>
                <th scope="col">Channel</th>
                <th aria-sort={sortLabel("value")} scope="col">
                  <button onClick={() => changeSort("value")} type="button">
                    Value
                  </button>
                </th>
                <th scope="col">Payment</th>
                <th scope="col">Fulfilment</th>
                <th scope="col">Issue</th>
                <th aria-sort={sortLabel("priority")} scope="col">
                  <button onClick={() => changeSort("priority")} type="button">
                    Priority
                  </button>
                </th>
                <th scope="col">Assigned to</th>
                <th aria-sort={sortLabel("updated")} scope="col">
                  <button onClick={() => changeSort("updated")} type="button">
                    Updated
                  </button>
                </th>
                <th scope="col">
                  <span className="sr-only">Actions</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {filteredQueue.map((item) => (
                <tr
                  className={selectedIds.has(item.order.id) ? "selected" : ""}
                  key={item.order.id}
                >
                  <td className="console-checkbox-cell">
                    <input
                      aria-label={`Select order ${item.order.id}`}
                      checked={selectedIds.has(item.order.id)}
                      onChange={() => toggleRow(item.order.id)}
                      type="checkbox"
                    />
                  </td>
                  <td>
                    <button
                      className="console-order-link"
                      onClick={() => setDetailId(item.order.id)}
                      type="button"
                    >
                      #{item.order.id}
                    </button>
                    <small>{formatOrderDate(item.order.created_at)}</small>
                  </td>
                  <td>
                    <strong>{item.order.customer_name}</strong>
                    <small>{item.order.customer_email}</small>
                  </td>
                  <td>{formatOrderChannel(item.order.channel)}</td>
                  <td className="console-money">
                    {currencyFromCents(orderTotalCents(item.order))}
                  </td>
                  <td>
                    <span className={`console-status ${statusClass(item.paymentStatus)}`}>
                      {item.paymentStatus}
                    </span>
                  </td>
                  <td>
                    <span className="console-status neutral">
                      {sentenceCase(item.order.fulfillment_status)}
                    </span>
                    <small>{sentenceCase(item.order.fulfillment_method)}</small>
                  </td>
                  <td>
                    <span className="console-issue">{item.issue}</span>
                  </td>
                  <td>
                    <span className={`console-priority ${item.priority.toLowerCase()}`}>
                      <i />
                      {item.priority}
                    </span>
                  </td>
                  <td>{item.assignedTo}</td>
                  <td>
                    <span title={item.updatedAt}>{formatRelativeTime(item.updatedAt)}</span>
                  </td>
                  <td>
                    <button
                      className="console-row-action"
                      aria-label={`Open details for order ${item.order.id}`}
                      onClick={() => setDetailId(item.order.id)}
                      type="button"
                    >
                      <SvgIcon name="chevron" />
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          {filteredQueue.length === 0 ? (
            <div className="console-empty">
              <span>
                <SvgIcon name="search" />
              </span>
              <h4>{!canReadOrders ? "Order queue unavailable" : "No matching orders"}</h4>
              <p>
                {!canReadOrders
                  ? "Your role does not include permission to list orders in the operational queue."
                  : "Try another saved view or clear the filters to see more work."}
              </p>
              {canReadOrders ? (
                <button className="console-secondary-button" onClick={clearFilters} type="button">
                  Clear all filters
                </button>
              ) : null}
            </div>
          ) : null}
        </div>

        <div className="console-mobile-list">
          {filteredQueue.map((item) => (
            <article className="console-mobile-card" key={item.order.id}>
              <header>
                <div className="console-mobile-card__select">
                  <input
                    aria-label={`Select order ${item.order.id}`}
                    checked={selectedIds.has(item.order.id)}
                    onChange={() => toggleRow(item.order.id)}
                    type="checkbox"
                  />
                  <button onClick={() => setDetailId(item.order.id)} type="button">
                    #{item.order.id}
                  </button>
                </div>
                <span className={`console-priority ${item.priority.toLowerCase()}`}>
                  <i />
                  {item.priority}
                </span>
              </header>
              <strong>{item.order.customer_name}</strong>
              <p>{item.issue}</p>
              <div>
                <span className={`console-status ${statusClass(item.paymentStatus)}`}>
                  {item.paymentStatus}
                </span>
                <span className="console-status neutral">
                  {sentenceCase(item.order.fulfillment_status)}
                </span>
              </div>
              <footer>
                <strong>{currencyFromCents(orderTotalCents(item.order))}</strong>
                <button onClick={() => setDetailId(item.order.id)} type="button">
                  View details <SvgIcon name="chevron" />
                </button>
              </footer>
            </article>
          ))}
        </div>
      </section>

      <footer className="console-help" id="console-help">
        <SvgIcon name="help" />
        <div>
          <strong>Need help with an exception?</strong>
          <p>
            Open an order to see its timeline and recommended next action. Financial changes are
            completed in Payment management.
          </p>
        </div>
      </footer>

      {detailItem ? (
        <div className="console-drawer-layer" role="presentation">
          <button
            aria-label="Close order details"
            className="console-drawer-scrim"
            onClick={() => setDetailId(null)}
            tabIndex={-1}
            type="button"
          />
          <aside
            aria-labelledby="detail-title"
            aria-modal="true"
            className="console-drawer"
            ref={drawerRef}
            role="dialog"
            tabIndex={-1}
          >
            <header>
              <div>
                <p className="eyebrow">Order #{detailItem.order.id}</p>
                <h3 id="detail-title">{detailItem.order.customer_name}</h3>
                <div>
                  <span className={`console-priority ${detailItem.priority.toLowerCase()}`}>
                    <i />
                    {detailItem.priority}
                  </span>
                  <span className={`console-status ${statusClass(detailItem.paymentStatus)}`}>
                    {detailItem.paymentStatus}
                  </span>
                </div>
              </div>
              <button
                aria-label="Close order details"
                className="console-drawer-close"
                onClick={() => setDetailId(null)}
                ref={closeButtonRef}
                type="button"
              >
                <SvgIcon name="close" />
              </button>
            </header>
            <div className="console-drawer-body">
              <section className="console-next-action">
                <span>
                  <SvgIcon name="alert" />
                </span>
                <div>
                  <p className="eyebrow">Recommended next action</p>
                  <strong>
                    {detailItem.paymentStatus === "Pending"
                      ? "Confirm settlement before releasing fulfilment"
                      : detailItem.paymentStatus === "Failed" ||
                          detailItem.paymentStatus === "Not recorded"
                        ? "Review and resolve the payment exception"
                        : detailItem.requiresAction
                          ? "Review the current fulfilment stage"
                          : "No urgent action is required"}
                  </strong>
                  <p>{detailItem.issue}.</p>
                </div>
              </section>
              <section>
                <h4>Order summary</h4>
                <dl className="console-detail-grid">
                  <div>
                    <dt>Order value</dt>
                    <dd>{currencyFromCents(orderTotalCents(detailItem.order))}</dd>
                  </div>
                  <div>
                    <dt>Channel</dt>
                    <dd>{formatOrderChannel(detailItem.order.channel)}</dd>
                  </div>
                  <div>
                    <dt>Method</dt>
                    <dd>{sentenceCase(detailItem.order.fulfillment_method)}</dd>
                  </div>
                  <div>
                    <dt>Created</dt>
                    <dd>{formatOrderDate(detailItem.order.created_at)}</dd>
                  </div>
                </dl>
                <div className="console-line-items">
                  {detailItem.order.items.map((item) => (
                    <div key={item.product_id}>
                      <span>
                        {item.quantity}× {item.product_name}
                      </span>
                      <strong>{currencyFromCents(item.unit_price_cents * item.quantity)}</strong>
                    </div>
                  ))}
                </div>
              </section>
              <section>
                <h4>Customer</h4>
                <div className="console-contact-card">
                  <div>
                    <strong>{detailItem.order.customer_name}</strong>
                    <span>{detailItem.order.customer_email}</span>
                  </div>
                  <a href={`mailto:${encodeURIComponent(detailItem.order.customer_email)}`}>
                    Contact customer
                  </a>
                </div>
              </section>
              <section>
                <h4>Payment timeline</h4>
                {detailItem.payment ? (
                  <div className="console-timeline">
                    <div>
                      <i />
                      <strong>
                        {detailItem.payment.status} · {detailItem.payment.method}
                      </strong>
                      <span>{detailItem.payment.reference || "No provider reference"}</span>
                      <small>{formatOrderDate(detailItem.payment.updated_at)}</small>
                    </div>
                  </div>
                ) : (
                  <p className="console-muted-state">
                    No payment has been recorded for this order.
                  </p>
                )}
              </section>
              <section>
                <h4>Fulfilment timeline</h4>
                <div className="console-timeline">
                  {detailItem.order.fulfillment_history.length ? (
                    detailItem.order.fulfillment_history
                      .slice()
                      .reverse()
                      .map((event) => (
                        <div key={event.id}>
                          <i />
                          <strong>{sentenceCase(event.to_status)}</strong>
                          <span>{event.note || "Status updated"}</span>
                          <small>
                            {event.changed_by} · {formatOrderDate(event.happened_at)}
                          </small>
                        </div>
                      ))
                  ) : (
                    <div>
                      <i />
                      <strong>Order received</strong>
                      <span>Waiting for the first fulfilment update.</span>
                      <small>{formatOrderDate(detailItem.order.created_at)}</small>
                    </div>
                  )}
                </div>
              </section>
              <section>
                <h4>Relevant system events</h4>
                <div className="console-event-list">
                  {activity.slice(0, 3).map((item, index) => (
                    <div key={`${item.happened_at}-${index}`}>
                      <SvgIcon name="check" />
                      <span>{item.detail}</span>
                      <small>{item.happened_at}</small>
                    </div>
                  ))}
                </div>
              </section>
            </div>
            {onOpenPayments || onOpenFulfillment ? (
              <footer>
                {onOpenPayments ? (
                  <button
                    className="console-secondary-button"
                    onClick={onOpenPayments}
                    type="button"
                  >
                    Open payments
                  </button>
                ) : null}
                {onOpenFulfillment ? (
                  <button
                    className="console-primary-button"
                    onClick={onOpenFulfillment}
                    type="button"
                  >
                    Update fulfilment
                  </button>
                ) : null}
              </footer>
            ) : null}
          </aside>
        </div>
      ) : null}
    </section>
  );
}
