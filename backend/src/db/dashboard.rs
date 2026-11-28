use crate::models::*;
use anyhow::Result;
use sqlx::PgPool;

pub async fn fetch_admin_dashboard(pool: &PgPool) -> Result<AdminDashboardPayload> {
    let metrics_fut = async {
        sqlx::query_as::<_, AdminMetric>(
            r#"
            SELECT label, value, detail
            FROM admin_metrics
            ORDER BY sort_order
            "#,
        )
        .fetch_all(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    let inventory_fut = async {
        sqlx::query_as::<_, InventoryItem>(
            r#"
            SELECT department, on_hand, lead_region, status, note
            FROM inventory_items
            ORDER BY sort_order
            "#,
        )
        .fetch_all(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    let fulfillment_fut = async {
        sqlx::query_as::<_, FulfillmentItem>(
            r#"
            SELECT stage, title, detail
            FROM fulfillment_items
            ORDER BY sort_order
            "#,
        )
        .fetch_all(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    let campaigns_fut = async {
        sqlx::query_as::<_, CampaignOption>(
            r#"
            SELECT name, description
            FROM campaign_options
            ORDER BY sort_order
            "#,
        )
        .fetch_all(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    let activity_fut = async {
        sqlx::query_as::<_, ActivityItem>(
            r#"
            SELECT happened_at, detail
            FROM activity_items
            ORDER BY sort_order
            "#,
        )
        .fetch_all(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    let (metrics, inventory, fulfillment, campaigns, activity, live_metrics) = tokio::try_join!(
        metrics_fut,
        inventory_fut,
        fulfillment_fut,
        campaigns_fut,
        activity_fut,
        fetch_live_dashboard_metrics(pool),
    )?;

    Ok(AdminDashboardPayload {
        metrics,
        live_metrics,
        inventory,
        fulfillment,
        campaigns,
        activity,
    })
}

/// Computes the live KPI figures for the Overview tab in a single round trip.
/// Uses half-open timestamptz bounds for Asia/Kuala_Lumpur day boundaries so Postgres can use
/// indexes on `orders(created_at)`, and pre-aggregates `invoice_payments` in one pass.
pub async fn fetch_live_dashboard_metrics(pool: &PgPool) -> Result<LiveDashboardMetrics> {
    let metrics = sqlx::query_as::<_, LiveDashboardMetrics>(
        r#"
        WITH bounds AS (
            SELECT
                (date_trunc('day', now() AT TIME ZONE 'Asia/Kuala_Lumpur') - INTERVAL '1 day')
                    AT TIME ZONE 'Asia/Kuala_Lumpur' AS yesterday_start,
                date_trunc('day', now() AT TIME ZONE 'Asia/Kuala_Lumpur')
                    AT TIME ZONE 'Asia/Kuala_Lumpur' AS today_start,
                (date_trunc('day', now() AT TIME ZONE 'Asia/Kuala_Lumpur') + INTERVAL '1 day')
                    AT TIME ZONE 'Asia/Kuala_Lumpur' AS tomorrow_start
        ),
        revenue_summary AS (
            SELECT
                COALESCE(SUM(GREATEST(
                    COALESCE(meta.total_cents, orders.subtotal_cents) - COALESCE(refunds.refunded_cents, 0),
                    0
                )) FILTER (WHERE orders.created_at >= bounds.today_start AND orders.created_at < bounds.tomorrow_start), 0)::bigint AS revenue_today_cents,
                COALESCE(SUM(GREATEST(
                    COALESCE(meta.total_cents, orders.subtotal_cents) - COALESCE(refunds.refunded_cents, 0),
                    0
                )) FILTER (WHERE orders.created_at >= bounds.yesterday_start AND orders.created_at < bounds.today_start), 0)::bigint AS revenue_yesterday_cents
            FROM orders
            CROSS JOIN bounds
            LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
            LEFT JOIN LATERAL (
                SELECT COALESCE(SUM(p.amount_refunded_cents), 0) AS refunded_cents
                FROM payments p
                WHERE p.order_id = orders.id AND p.status IN ('Captured', 'Refunded')
            ) refunds ON TRUE
            WHERE orders.created_at >= bounds.yesterday_start
              AND orders.created_at < bounds.tomorrow_start
              AND COALESCE(meta.status, 'confirmed') <> 'cancelled'
              AND COALESCE(meta.payment_status, 'unpaid') <> 'refunded'
              AND NOT (orders.stock_released_at IS NOT NULL AND COALESCE(meta.payment_status, 'unpaid') = 'unpaid')
        ),
        invoice_paid AS (
            SELECT invoice_id, SUM(amount_cents)::bigint AS paid_cents
            FROM invoice_payments
            GROUP BY invoice_id
        ),
        unpaid_invoices AS (
            SELECT
                COUNT(*)::bigint AS unpaid_invoice_count,
                COALESCE(SUM(i.total_cents - COALESCE(ip.paid_cents, 0)), 0)::bigint AS unpaid_invoice_amount_cents
            FROM invoices i
            LEFT JOIN invoice_paid ip ON ip.invoice_id = i.id
            WHERE i.voided_at IS NULL
              AND i.total_cents > COALESCE(ip.paid_cents, 0)
        )
        SELECT
            revenue_summary.revenue_today_cents,
            revenue_summary.revenue_yesterday_cents,
            (
                SELECT COUNT(*)
                FROM orders
                LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
                WHERE orders.fulfillment_status NOT IN ('completed', 'delivered', 'canceled', 'cancelled')
                  AND COALESCE(meta.status, 'confirmed') <> 'cancelled'
                  AND COALESCE(meta.payment_status, 'unpaid') <> 'refunded'
                  AND NOT (orders.stock_released_at IS NOT NULL AND COALESCE(meta.payment_status, 'unpaid') = 'unpaid')
            )::bigint AS orders_awaiting_fulfillment,
            (
                SELECT COUNT(*)
                FROM products
                WHERE stock_quantity <= low_stock_threshold
            )::bigint AS low_stock_sku_count,
            unpaid_invoices.unpaid_invoice_count,
            unpaid_invoices.unpaid_invoice_amount_cents
        FROM revenue_summary
        CROSS JOIN unpaid_invoices
        "#,
    )
    .fetch_one(pool)
    .await?;

    Ok(metrics)
}
