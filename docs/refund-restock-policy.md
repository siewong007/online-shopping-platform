# Refund and Inventory Policy

Order and payment routes are listed in [platform.md](platform.md). This file is the restock rule.

## Production Policy

A payment refund updates the financial ledger only and **must not** automatically increase physical stock. A successful refund does not prove Ekoway has received the item back in sellable condition; restocking remains an audited admin decision until item-level return receipt and inspection are recorded.

| Payment / fulfilment state | Automatic restock | Required handling |
|---|---:|---|
| Full refund, `received`, picking never started | Yes on cancel (`received` only) | Admin may cancel from `received` to release held stock and offers cleanly. |
| Full refund, `picking`, `packed`, or `ready_for_pickup` | Never | Cancelling releases offers only and keeps stock un-restocked until an item-level return is logged and inspected via `order_returns`. |
| Full refund, `completed` or `delivered` | Never | Create a return (`POST /api/admin/orders/{id}/returns`), receive and inspect the goods (`POST /api/admin/returns/{return_id}/inspect`), then restock only accepted quantities. |
| Partial refund at any fulfilment stage | Never | Record item/quantity/reason via `order_returns`; restock only inspected accepted quantities. |
| Failed or abandoned unpaid payment | Reservation release only | `spawn_abandoned_stock_sweep` (`backend/src/main.rs`) runs every 5 minutes and releases held stock once past `inventory.unpaid_release_minutes` (default 60 minutes). |
| Valid late capture after reservation release | No silent discard | Reacquire stock atomically; if unavailable, preserve payment and log a `payment_stock_exceptions` record for staff review via `/api/admin/payments/stock-exceptions`. |

## Item-Level Return Inspection Ledger (`0002_returns_and_stock_exceptions.sql`)

The return-inspection workflow is enforced across backend transactions (`order_returns`, `order_return_items`) and the admin Operations / Orders / Payments panels:
- Post-picking cancellations (`picking`, `packed`, `ready_for_pickup`, `out_for_delivery`) do **not** auto-restock `products.stock_quantity`.
- Creating a return enforces per-item remaining returnable caps; inspecting a return atomically and idempotently restocks **only** `accepted_quantity` in canonical `products.id ASC` lock order.
- Late-payment stock exceptions (`payment_stock_exceptions`) can be listed and resolved either by atomic stock re-acquisition (`reacquire_stock`) or audited acknowledgement (`acknowledge`).
