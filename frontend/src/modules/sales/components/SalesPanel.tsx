import { useMemo, useState } from "react";

import { ManagementTable } from "../../../shared/components/ManagementTable";
import { currencyFromCents, formatOrderDate } from "../../../shared/formatters";
import { useNotifications } from "../../../shared/notifications";
import type {
  SalesRecord,
  SalesStatus,
  SalesSummaryPayload,
  UpdateSalesDetailsInput,
  UpdateSalesStatusInput
} from "../types";

const salesChannels = ["web", "admin", "pro-desk", "phone", "in-store"];
type SalesStatusFilter = "all" | SalesStatus;
const salesStatusFilters: { label: string; value: SalesStatusFilter }[] = [
  { label: "All", value: "all" },
  { label: "Confirmed", value: "confirmed" },
  { label: "Processing", value: "processing" },
  { label: "Paid", value: "paid" },
  { label: "Fulfilled", value: "fulfilled" },
  { label: "Cancelled", value: "cancelled" }
];

const salesTransitions: Record<SalesStatus, SalesStatus[]> = {
  confirmed: ["processing", "cancelled"],
  processing: ["paid", "cancelled"],
  paid: ["fulfilled", "cancelled"],
  fulfilled: [],
  cancelled: []
};

type SalesPanelProps = {
  canUpdate: boolean;
  hasMore: boolean;
  isLoadingMore: boolean;
  onLoadMore: () => void;
  onSearchQueryChange?: (q: string) => void;
  onUpdateSalesDetails: (orderId: number, input: UpdateSalesDetailsInput) => Promise<SalesRecord>;
  onUpdateSalesStatus: (orderId: number, input: UpdateSalesStatusInput) => Promise<SalesRecord>;
  sales: SalesRecord[];
  searchQuery?: string;
  summary: SalesSummaryPayload | null;
};

type DetailsDraft = {
  channel: string;
  sales_rep: string;
  discount: string;
};

function manualDiscountCentsFor(sale: SalesRecord): number {
  return sale.manual_discount_cents ?? sale.discount_cents;
}

function detailsDraftFor(sale: SalesRecord): DetailsDraft {
  return {
    channel: sale.channel,
    sales_rep: sale.sales_rep,
    discount: (manualDiscountCentsFor(sale) / 100).toFixed(2)
  };
}

function isDetailsDirty(sale: SalesRecord, draft: DetailsDraft): boolean {
  const saved = detailsDraftFor(sale);
  if (draft.channel !== saved.channel || draft.sales_rep !== saved.sales_rep) {
    return true;
  }

  const trimmedDiscount = draft.discount.trim();
  if (!trimmedDiscount) {
    return true;
  }

  const parsedCents = Math.round(Number(trimmedDiscount) * 100);
  return !Number.isFinite(parsedCents) || parsedCents !== manualDiscountCentsFor(sale);
}

function statusPillClass(status: SalesStatus): string {
  if (status === "paid" || status === "fulfilled") {
    return "live";
  }

  if (status === "cancelled") {
    return "danger";
  }

  return "warning";
}

export function SalesPanel({
  canUpdate,
  hasMore,
  isLoadingMore,
  onLoadMore,
  onSearchQueryChange,
  onUpdateSalesDetails,
  onUpdateSalesStatus,
  sales,
  searchQuery,
  summary
}: SalesPanelProps) {
  const { notify, notifyError } = useNotifications();
  const [detailsDrafts, setDetailsDrafts] = useState<Record<number, DetailsDraft>>({});
  const [statusDrafts, setStatusDrafts] = useState<
    Record<number, { status: string; note: string }>
  >({});
  const [savingOrderId, setSavingOrderId] = useState<number | null>(null);
  const [statusFilter, setStatusFilter] = useState<SalesStatusFilter>("all");

  const draftFor = (sale: SalesRecord): DetailsDraft =>
    detailsDrafts[sale.order_id] ?? detailsDraftFor(sale);
  const filteredSales = useMemo(
    () => (statusFilter === "all" ? sales : sales.filter((sale) => sale.status === statusFilter)),
    [sales, statusFilter]
  );
  const dirtyCount = useMemo(
    () =>
      sales.filter((sale) =>
        isDetailsDirty(sale, detailsDrafts[sale.order_id] ?? detailsDraftFor(sale))
      ).length,
    [detailsDrafts, sales]
  );
  const statusDraftFor = (sale: SalesRecord) => {
    const allowedNext = salesTransitions[sale.status];
    const stored = statusDrafts[sale.order_id];
    if (stored && allowedNext.includes(stored.status as SalesStatus)) {
      return stored;
    }
    return {
      status: allowedNext[0] ?? sale.status,
      note: stored?.note ?? ""
    };
  };

  const saveDetails = async (sale: SalesRecord) => {
    if (!canUpdate) {
      notify({
        severity: "error",
        title: "Sale not updated",
        message: "The active role cannot update sales details.",
        scope: "sales",
        dedupeKey: "sales:details:permission"
      });
      return;
    }

    const draft = draftFor(sale);
    const trimmedDiscount = draft.discount.trim();
    const discountCents = Math.round(Number(trimmedDiscount) * 100);

    if (!trimmedDiscount || !Number.isFinite(discountCents) || discountCents < 0) {
      notify({
        severity: "warning",
        title: "Check the discount",
        message: "Discount must be a valid amount zero or greater.",
        scope: "sales",
        dedupeKey: `sales:${sale.order_id}:discount:validation`
      });
      return;
    }

    setSavingOrderId(sale.order_id);

    try {
      const updated = await onUpdateSalesDetails(sale.order_id, {
        channel: draft.channel.trim(),
        sales_rep: draft.sales_rep.trim(),
        discount_cents: discountCents
      });
      setDetailsDrafts((current) => {
        const next = { ...current };
        delete next[updated.order_id];
        return next;
      });
      notify({
        severity: "success",
        title: "Sale details updated",
        message: `Sale #${updated.order_id} details were updated successfully.`,
        scope: "sales",
        dedupeKey: `sales:${updated.order_id}:details:success`
      });
    } catch (error) {
      notifyError(error, {
        operation: "update sale details",
        scope: "sales",
        dedupeKey: `sales:${sale.order_id}:details:error`
      });
    } finally {
      setSavingOrderId(null);
    }
  };

  const updateStatus = async (sale: SalesRecord) => {
    if (!canUpdate) {
      notify({
        severity: "error",
        title: "Status not changed",
        message: "The active role cannot change sales status.",
        scope: "sales",
        dedupeKey: "sales:status:permission"
      });
      return;
    }

    const draft = statusDraftFor(sale);

    setSavingOrderId(sale.order_id);

    try {
      const updated = await onUpdateSalesStatus(sale.order_id, {
        status: draft.status,
        note: draft.note.trim()
      });
      setStatusDrafts((current) => {
        const next = { ...current };
        delete next[updated.order_id];
        return next;
      });
      notify({
        severity: "success",
        title: "Sales status updated",
        message: `Sale #${updated.order_id} was moved to ${updated.status} successfully.`,
        scope: "sales",
        dedupeKey: `sales:${updated.order_id}:status:success`
      });
    } catch (error) {
      notifyError(error, {
        operation: "update sale status",
        scope: "sales",
        dedupeKey: `sales:${sale.order_id}:status:error`
      });
    } finally {
      setSavingOrderId(null);
    }
  };

  const salesColumns = [
    {
      key: "order",
      label: "Order",
      align: "right" as const,
      sortValue: (sale: SalesRecord) => sale.order_id,
      render: (sale: SalesRecord) => {
        const dirty = isDetailsDirty(sale, draftFor(sale));

        return (
          <div className="table-cell-main" style={{ minWidth: "4.5rem" }}>
            <strong>#{sale.order_id}</strong>
            {dirty ? <span className="sales-row-dirty">Unsaved</span> : null}
          </div>
        );
      }
    },
    {
      key: "customer",
      label: "Customer",
      sortValue: (sale: SalesRecord) => sale.customer_name,
      render: (sale: SalesRecord) => (
        <div className="table-cell-main">
          <strong>{sale.customer_name}</strong>
          <span>{sale.customer_email}</span>
        </div>
      )
    },
    {
      key: "status",
      label: "Status",
      sortValue: (sale: SalesRecord) => sale.status,
      render: (sale: SalesRecord) => (
        <span className={`status-pill ${statusPillClass(sale.status)}`}>{sale.status}</span>
      )
    },
    {
      key: "payment",
      label: "Payment",
      sortValue: (sale: SalesRecord) => sale.payment_status,
      render: (sale: SalesRecord) => (
        <span
          className={`status-pill ${
            sale.payment_status === "paid"
              ? "live"
              : sale.payment_status === "refunded"
                ? "danger"
                : "warning"
          }`}
        >
          {sale.payment_status}
        </span>
      )
    },
    {
      key: "channel",
      label: "Channel",
      sortValue: (sale: SalesRecord) => sale.channel,
      render: (sale: SalesRecord) => {
        const draft = draftFor(sale);
        const isTerminal = sale.status === "fulfilled" || sale.status === "cancelled";
        const channelOptions =
          draft.channel && !salesChannels.includes(draft.channel)
            ? [...salesChannels, draft.channel]
            : salesChannels;

        return (
          <select
            className="table-select"
            disabled={!canUpdate || isTerminal}
            onChange={(event) =>
              setDetailsDrafts((current) => ({
                ...current,
                [sale.order_id]: { ...draft, channel: event.target.value }
              }))
            }
            value={draft.channel}
          >
            {channelOptions.map((channel) => (
              <option key={channel} value={channel}>
                {channel}
              </option>
            ))}
          </select>
        );
      }
    },
    {
      key: "sales_rep",
      label: "Sales rep",
      sortValue: (sale: SalesRecord) => sale.sales_rep,
      render: (sale: SalesRecord) => {
        const draft = draftFor(sale);
        const isTerminal = sale.status === "fulfilled" || sale.status === "cancelled";

        return (
          <input
            className="table-input"
            disabled={!canUpdate || isTerminal}
            onChange={(event) =>
              setDetailsDrafts((current) => ({
                ...current,
                [sale.order_id]: { ...draft, sales_rep: event.target.value }
              }))
            }
            placeholder="Optional"
            value={draft.sales_rep}
          />
        );
      }
    },
    {
      key: "discount",
      label: "Manual discount",
      align: "right" as const,
      sortValue: (sale: SalesRecord) => manualDiscountCentsFor(sale),
      render: (sale: SalesRecord) => {
        const draft = draftFor(sale);
        const offerDiscountCents = sale.offer_discount_cents ?? 0;
        const isTerminal = sale.status === "fulfilled" || sale.status === "cancelled";

        return (
          <div className="table-cell-main">
            <input
              aria-label={`Manual discount for order #${sale.order_id}`}
              className="table-input table-money-input"
              disabled={!canUpdate || isTerminal}
              min="0"
              onChange={(event) =>
                setDetailsDrafts((current) => ({
                  ...current,
                  [sale.order_id]: { ...draft, discount: event.target.value }
                }))
              }
              step="0.01"
              type="number"
              value={draft.discount}
            />
            {offerDiscountCents > 0 ? (
              <small>Offers: -{currencyFromCents(offerDiscountCents)}</small>
            ) : null}
          </div>
        );
      }
    },
    {
      key: "subtotal",
      label: "Subtotal",
      align: "right" as const,
      sortValue: (sale: SalesRecord) => sale.subtotal_cents,
      render: (sale: SalesRecord) => currencyFromCents(sale.subtotal_cents)
    },
    {
      key: "tax",
      label: "Tax",
      align: "right" as const,
      sortValue: (sale: SalesRecord) => sale.tax_cents,
      render: (sale: SalesRecord) => currencyFromCents(sale.tax_cents)
    },
    {
      key: "total",
      label: "Total",
      align: "right" as const,
      sortValue: (sale: SalesRecord) => sale.total_cents,
      render: (sale: SalesRecord) => currencyFromCents(sale.total_cents)
    },
    {
      key: "updated",
      label: "Updated",
      sortValue: (sale: SalesRecord) => sale.updated_at,
      render: (sale: SalesRecord) => formatOrderDate(sale.updated_at)
    },
    {
      key: "save",
      label: "Details",
      render: (sale: SalesRecord) => {
        const isSaving = savingOrderId === sale.order_id;
        const isTerminal = sale.status === "fulfilled" || sale.status === "cancelled";
        const dirty = isDetailsDirty(sale, draftFor(sale));

        return (
          <button
            className={`${dirty ? "solid-button" : "outline-button"} table-action`}
            disabled={!canUpdate || isTerminal || isSaving}
            onClick={() => void saveDetails(sale)}
            type="button"
          >
            {isSaving ? "Saving..." : "Save"}
          </button>
        );
      }
    },
    {
      key: "move_to",
      label: "Move to",
      render: (sale: SalesRecord) => {
        const allowedNextStatuses = salesTransitions[sale.status];
        const statusDraft = statusDraftFor(sale);

        if (allowedNextStatuses.length === 0) {
          return <span className="table-muted">Final</span>;
        }

        return (
          <div className="table-control-stack">
            <select
              className="table-select"
              disabled={!canUpdate}
              onChange={(event) =>
                setStatusDrafts((current) => ({
                  ...current,
                  [sale.order_id]: { ...statusDraft, status: event.target.value }
                }))
              }
              value={statusDraft.status}
            >
              {allowedNextStatuses.map((status) => (
                <option key={status} value={status}>
                  {status}
                </option>
              ))}
            </select>
            <input
              className="table-input"
              disabled={!canUpdate}
              onChange={(event) =>
                setStatusDrafts((current) => ({
                  ...current,
                  [sale.order_id]: { ...statusDraft, note: event.target.value }
                }))
              }
              placeholder="Note"
              value={statusDraft.note}
            />
          </div>
        );
      }
    },
    {
      key: "status_action",
      label: "Status action",
      render: (sale: SalesRecord) => {
        const isSaving = savingOrderId === sale.order_id;

        if (salesTransitions[sale.status].length === 0) {
          return null;
        }

        return (
          <button
            className="solid-button table-action"
            disabled={!canUpdate || isSaving}
            onClick={() => void updateStatus(sale)}
            type="button"
          >
            {isSaving ? "Saving..." : "Update"}
          </button>
        );
      }
    }
  ];

  return (
    <section className="admin-section active">
      <div className="panel-header">
        <div>
          <p className="eyebrow">Sales pipeline</p>
          <h3>Manage sales status, channel and discounts</h3>
        </div>
        <span className="status-pill">{sales.length} sales</span>
      </div>

      {summary ? (
        <div className="metric-grid">
          <article className="metric-card">
            <p>Total revenue</p>
            <strong>{currencyFromCents(summary.total_revenue_cents)}</strong>
            <span>{summary.order_count} sales tracked</span>
          </article>
          {summary.by_status.map((row) => (
            <article className="metric-card" key={row.status}>
              <p>{row.status}</p>
              <strong>{currencyFromCents(row.total_cents)}</strong>
              <span>{row.count} sales</span>
            </article>
          ))}
        </div>
      ) : null}

      <article className="dashboard-panel">
        <div className="panel-header">
          <div>
            <p className="eyebrow">Sales ledger</p>
            <h3>Channels, sales reps and status updates</h3>
          </div>
          <div className="admin-actions">
            {dirtyCount > 0 ? (
              <span className="status-pill warning">{dirtyCount} unsaved</span>
            ) : null}
            <span className="status-pill">{sales.length} rows</span>
          </div>
        </div>

        <ManagementTable
          columns={salesColumns}
          emptyMessage={
            sales.length === 0
              ? "No sales have been recorded yet."
              : "No sales match the current filter."
          }
          filterSlot={
            <div className="admin-filter-pills" role="group" aria-label="Filter sales by status">
              {salesStatusFilters.map((option) => {
                const count =
                  option.value === "all"
                    ? sales.length
                    : sales.filter((sale) => sale.status === option.value).length;
                const isActive = statusFilter === option.value;
                return (
                  <button
                    aria-pressed={isActive}
                    className={`admin-filter-pill${isActive ? " is-active" : ""}`}
                    key={option.value}
                    onClick={() => setStatusFilter(option.value)}
                    type="button"
                  >
                    {option.label} ({count})
                  </button>
                );
              })}
            </div>
          }
          getRowKey={(sale) => sale.order_id}
          getSearchText={(sale) =>
            [
              sale.order_id,
              `#${sale.order_id}`,
              sale.customer_name,
              sale.customer_email,
              sale.status,
              sale.payment_status,
              sale.channel,
              sale.sales_rep
            ]
              .filter(Boolean)
              .join(" ")
          }
          hasMore={hasMore}
          initialSortDirection="desc"
          initialSortKey="updated"
          isLoadingMore={isLoadingMore}
          onLoadMore={onLoadMore}
          onSearchChange={onSearchQueryChange}
          rows={filteredSales}
          searchPlaceholder="Search order #, customer, channel, rep, or payment..."
          searchValue={searchQuery}
          serverFiltered={Boolean(onSearchQueryChange)}
          tableLabel="Sales management table"
        />
      </article>
    </section>
  );
}
