# AutoCount Integration Guide

Goal: sync sales invoices, customers (debtors), and payment status from this platform into **AutoCount** so bookkeeping and Malaysian LHDN **MyInvois** e-Invoicing happen there without double entry.

Shipped invoice and catalogue endpoints are also listed in [platform.md](platform.md). This file owns the integration rules and the unfinished phases.

---

## 1. Current Implementation Status

**Already shipped in the codebase:**
- **Catalogue CSV import**: `POST /api/admin/catalogue/import` (`backend/src/db/catalogue_import.rs`) imports AutoCount stock exports preserving `source_item_code`.
- **E-Invoice schema fields**: consolidated schema (`backend/migrations/0001_schema.sql`) includes buyer TIN, registration/SST fields, and UOM/tax metadata on invoices.
- **Invoice CSV Export MVP (Phase 1)**: `exported_to_autocount_at` on `invoices` and `POST /api/admin/invoices/autocount-export` (`backend/src/db/invoices/export.rs`) generate `autocount-invoices.csv` while marking exported invoices so re-exports do not double-post.

---

## 2. Architectural Rules

1. **Never write directly to AutoCount's SQL Server tables.** GL posting, tax logic, document numbering, and e-invoice state live in AutoCount's business-logic layer; raw SQL writes are unsupported and risk silent corruption across upgrades.
2. **Phase cheapest-first**: refine the Phase 1 file export using the real AutoCount import template before building automated API or `.NET` bridges.
3. **E-Invoice compliance stays inside AutoCount.** We pass buyer TIN, SST codes, and UOM metadata; AutoCount handles MyInvois submission through its AIP intermediary.
4. **Degrade gracefully**: keep file export working even when an automated API bridge is offline.

---

## 3. Phase 0 — Discovery Blockers (Owner Input Needed)

| Question | Why it matters | Answer |
|---|---|---|
| AutoCount edition + version (on-premise Accounting 2.x, Cloud Accounting, or OneSales)? | Chooses the entire Phase 2 integration architecture | TBD |
| Annual turnover band | Confirms applicable LHDN MyInvois mandate phase | TBD |
| Who operates AutoCount (in-house accountant or external firm)? | Determines whether manual CSV/Excel import suffices | TBD |
| Objects to sync: invoices only, or also debtors, stock items, and payments? | Defines mapping & export/API scope | TBD |
| Sync direction: push-only, or read back payment / MyInvois status? | Determines Phase 3 scope | TBD |
| Does Excel/API import auto-trigger MyInvois submission in their setup? | Compliance workflow check (verify with AutoCount reseller) | TBD |

---

## 4. Integration Roadmap

### Phase 1 — Real Template Alignment (Follow-up)
- Export the exact **"Import from Excel / CSV"** template from the business's live AutoCount installation and update `build_autocount_invoice_csv` in `backend/src/db/invoices/export.rs` to match exact column headers, date formats, and UOM/tax codes.
- Verify a real exported file imports cleanly with zero manual column edits and that re-running excludes already-exported invoices.

### Phase 2 — Automation (Pick ONE Branch After Phase 0)
- **Branch A — AutoCount Cloud Accounting (REST Integration API)**:
  - Auth uses `API-Key` and `Key-ID` headers (generated under **Settings → API Keys** in AutoCount Cloud). Store credentials in `backend/.env` / VPS `secrets.env` (never committed). Add an outbound retry queue table for failed pushes.
- **Branch B — On-premise AutoCount Accounting 2.x**:
  - *B1 — Integrator Plugin (File Drop mode)*: write export files to a watched local/FTP folder; no `.NET` code on our side (licensing unverified).
  - *B2 — `.NET` Bridge Sidecar*: small C# service on Windows / `.NET Framework 4.8` using AutoCount's `autocount2.MainEntry` NuGet/DLL plugin API, exposing a private HTTP endpoint our Rust backend calls. Only pursue if File Drop cannot cover the workflow.

### Phase 3 — Read-Back & Reconciliation (Optional)
- Pull payment/knock-off status and LHDN MyInvois validation status back onto platform invoice views.
- Weekly reconciliation report comparing platform invoices vs. AutoCount documents by doc number and total.

### Data Mapping Skeleton

| Platform | AutoCount | Notes |
|---|---|---|
| Invoice number / reference | AR Invoice `DocNo` / `Ref` | AutoCount uses formats like `INV{@yyMM}-<0000>`; decide single numbering authority in Phase 0 |
| Customer | Debtor (`DebtorCode`) + Tax Entity / TIN | TIN & registration number required for MyInvois |
| Line items | `ItemCode`, `Qty`, `UOM`, `UnitPrice` | Preserve `source_item_code`; map UOM to LHDN UOM code list |
| Tax | SST tax code per line (e.g. `S-10`, `SV-8`) | Confirm active rates/codes at build time |
| Payments | AR Payment / Official Receipt | Phase 2+ |

---

## 5. Reference Notes & Unverified Items (Research Baseline: 2026-07-04)

- **Editions & APIs**:
  - *On-premise Accounting 2.x*: desktop `.NET Framework 4.8` app backed by MS SQL Server; exposes an in-process `.NET` plug-in API (`autocount2.MainEntry`), not a plain network REST API ([Integration Methods](https://wiki.autocountsoft.com/wiki/Integration_Methods), [Accounting 2.1 API](https://wiki.autocountsoft.com/wiki/AutoCount_Accounting_2.1_API)).
  - *Cloud Accounting*: official REST Integration API with Swagger docs ([Getting Started](https://accounting-api.autocountcloud.com/documentation/)).
  - *Import Data*: built-in Excel/CSV/TXT/XML import for AR/AP Invoices, Debtors, Stock Items, and Payments ([AutoCount Import Data](https://autocountsystem.com/autocount-import-data/)).
  - *Malaysia MyInvois*: phased LHDN mandate ([LHDN e-Invoice Timeline](https://www.hasil.gov.my/en/e-invoice/implementation-of-e-invoicing-in-malaysia/e-invoice-implementation-timeline/)); AutoCount submits Standard, Consolidated, and Self-Billed e-invoices through its AIP intermediary ([AutoCount e-Invoice Solution](https://www.autocountsoft.com/autocount-einvoice-solution-malaysia.html)).
- **Unverified items to confirm during Phase 0**:
  1. Licensing/SKU cost for the on-premise Accounting 2.x API Optional Module and Integrator Plugin.
  2. Whether AOTG API fronts on-premise AutoCount over HTTP or is Cloud-only.
  3. Whether invoices created via Cloud API or Excel import automatically enter AutoCount's AIP e-invoice submission queue without extra UI steps.
  4. Current LHDN e-Invoice relaxation window / small-taxpayer phase dates applicable to Ekoway's turnover band.
