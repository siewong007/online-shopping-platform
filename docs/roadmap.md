# Roadmap & Launch Readiness

This document tracks **only** unimplemented work and pre-launch business/infrastructure blockers. Shipped behavior is recorded in [platform.md](platform.md) and [CHANGELOG.md](../CHANGELOG.md).

---

## 1. Current Production Posture

The site currently operates in **showcase-first mode**:
- `VITE_ENABLE_SHOP=false` and `VITE_ENABLE_ADMIN=false` hide all online shopping and admin dashboard entry points from the landing page, public pages, and `<noscript>` fallback, and return `404` on `/shop`, `/shop/products/*`, and `/admin`.
- `frontend/public/robots.txt` disallows `/shop`, `/admin`, and `/forbidden`.
- `deploy/ekowayhardware.Caddyfile` blocks `POST /api/checkout` with `503`.
- Backend `ALLOW_LEGACY_UNPAID_CHECKOUT` defaults to `false`, failing legacy `/api/checkout` closed with `410 Gone` unless explicitly enabled.
- Backend `PUBLIC_STOREFRONT_ENABLED` defaults to `false`, returning `404` on `/api/storefront`, `/api/storefront/products/{id}`, `/api/offers`, and `/api/checkout/quote`, and omitting `/shop` and `/shop/products/*` from `/api/storefront/sitemap.xml`.
- Backend `PAYMENT_ACTIVATION_MODE` defaults to `disabled`.

---

## 2. Launch Blockers (Before Enabling Online Shopping & Admin)

### Business & Payment Go-Live
- **Owner sign-off to launch online shopping & admin**:
  - Flip `VITE_ENABLE_SHOP=true` and `VITE_ENABLE_ADMIN=true` in `.github/workflows/deploy-staging.yml` (for UAT) and `.github/workflows/deploy.yml` (for production).
  - Set `PUBLIC_STOREFRONT_ENABLED=true` for staging/production backend Compose or `secrets.env` once ready to expose catalogue endpoints.
  - Remove `Disallow: /shop` from `frontend/public/robots.txt`.
- **HitPay production verification**:
  - Complete HitPay Malaysia business verification and add production-only credentials (`PAYMENT_PRIMARY_PROVIDER=hitpay`, `HITPAY_MODE=production`, `HITPAY_PRODUCTION_API_KEY`, `HITPAY_PRODUCTION_WEBHOOK_SALT`) to the server's root-owned `secrets.env` (never reuse sandbox credentials).
  - Run one controlled live payment and refund using `PAYMENT_ACTIVATION_MODE=controlled` and an admin activation grant before switching to `PAYMENT_ACTIVATION_MODE=public`.
- **Caddy checkout guard**:
  - Remove the temporary `@legacy_unpaid_checkout` `503` guard on `POST /api/checkout` in `deploy/ekowayhardware.Caddyfile` (and staging Caddyfile) in the same controlled release that opens live checkout.

### Catalogue & Policy Sign-Off
- **Catalogue review & publish**:
  - Review sub-20%-gross-margin items against payment gateway fees and operating costs; approve a minimum-margin rule before publishing.
  - Clean up customer-facing product names (currently close to AutoCount descriptions) and triage items categorized under `other`, while preserving `source_item_code` internally.
- **Owner-confirmed store & legal policies**:
  - Confirm SST applicability, official opening hours, cancellation cutoff, return eligibility/exclusions, return window, refund-processing SLA, and return-delivery fee responsibility in `frontend/src/modules/legal/content.ts` and `frontend/src/i18n/translations.ts`.
- **Delivery rates**:
  - Keep launch pickup-only (`VITE_ENABLE_DELIVERY=false`) until shipping classes, Sarawak/Malaysia rates, and courier rules are approved.
- **Production operator secrets**:
  - Configure `SMTP_HOST`, `SMTP_PORT`, `SMTP_USERNAME`, `SMTP_PASSWORD`, and `SMTP_FROM_ADDRESS` for transactional order/payment/refund emails, plus `MFA_ENCRYPTION_KEY` for admin TOTP MFA.

---

## 3. Infrastructure & Operations Open Items

- **PostgreSQL cluster upgrade (`19beta1` → PG 18 GA / target release)**:
  - `postgres:19beta1` remains intentionally pinned in runtime/backup tooling for parity while PG 18 GA upgrade readiness is verified; same-major beta bumps change `CATALOG_VERSION_NO`, so execute the dump/re-init/restore procedure via `.github/workflows/pg-upgrade.yml` and [operations-runbook.md](operations-runbook.md).
- **External monitoring & backup alerting**:
  - Point an external uptime watcher at `https://ekowayhardware.com/api/health`.
  - Configure `BACKUP_NOTIFY_HOOK` in `/opt/online-shopping/backup.env` so backup failures send an external alert in addition to the local failure marker and `CRITICAL` journal entry.

---

## 4. Product & Engineering Backlog

- **AutoCount integration (Phase 0 discovery, Phase 2 automation, Phase 3 reconciliation)**:
  - Phase 1 generic invoice CSV export (`POST /api/admin/invoices/autocount-export`) and catalogue CSV import (`POST /api/admin/catalogue/import`) are shipped. Remaining discovery, template alignment, and automation branches are tracked in [autocount.md](autocount.md).
- **Self-service customer account deletion (`DELETE /api/account/me`)**:
  - Deferred pending owner sign-off on balancing Malaysia PDPA erasure rights against 7-year statutory retention of tax/order/e-Invoice records (soft-delete vs. anonymization). Currently `/privacy` routes requests to the Privacy Officer.
- **Product imagery & uploads**:
  - Complete product-image coverage for published SKUs; evaluate multipart image upload (`POST /api/admin/products/{id}/image` with magic-byte sniffing, EXIF stripping, and size cap) if pasting image URLs/manifests becomes insufficient.
- **Job-lens merchandising**:
  - `frontend/src/modules/storefront/jobLenses.ts` defines Rain & Roofline, Water Supply, Wet Works, and Cutting & Fixing with `approvedForProduction: false` and empty `departmentSlugs`. Map real departments and flip the flag only after catalogue review.
- **Post-launch payment expansion**:
  - Add extra e-wallet or BNPL methods only after core production payment and reconciliation flows are stable.
