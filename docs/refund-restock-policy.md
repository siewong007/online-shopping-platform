# Refund and Inventory Policy

Order and payment routes are listed in [platform.md](platform.md). This file is the restock rule.

## Production Policy

A payment refund updates the financial ledger only and **must not** automatically increase physical stock. A successful refund does not prove Ekoway has received the item back in sellable condition; restocking remains an audited admin decision until item-level return receipt and inspection are recorded.

| Payment / fulfilment state | Automatic restock | Required handling |
|---|---:|---|
| Full refund, `received`, picking never started | No | Admin may cancel and restock after confirming the item never left stock. |
| Full refund, `picking`, `packed`, or `ready_for_pickup` | No | Locate and inspect every item, then perform a controlled inventory adjustment. |
| Full refund, `completed` or `delivered` | Never | Create a return, receive and inspect the goods, then restock only accepted quantities. |
| Partial refund at any fulfilment stage | Never | Record item/quantity/reason; do not restock the whole order. |
| Failed or abandoned unpaid payment | Reservation release only | `spawn_abandoned_stock_sweep` (`backend/src/main.rs`) runs every 5 minutes and releases held stock once past `inventory.unpaid_release_minutes` (default 60 minutes). |
| Valid late capture after reservation release | No silent discard | Reacquire stock atomically; if unavailable, preserve payment and log a `payment_stock_exceptions` record for staff review. |

## Future Automation Prerequisite

Automatic restocking is safe only after adding an item-level return record tracking requested, received, inspected, accepted, and rejected quantities plus an idempotent inventory movement.
