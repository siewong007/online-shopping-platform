-- Consolidated idempotent seed script for Ekoway Hardware (永光五金).
-- Safe to run repeatedly on an initialized database:
--   - Uses ON CONFLICT DO NOTHING where unique keys exist (preserving admin edits).
--   - Uses NOT EXISTS guards where tables use surrogate primary keys.
--   - Keeps legacy US demo promotions/services/pro_stats omitted and shipping disabled.

BEGIN;

-- ============================================================================
-- 1. RBAC Roles, Admin Pages & Default Role-Page Permissions
-- ============================================================================

INSERT INTO roles (name, description, is_super_admin) VALUES
    ('Super Admin', 'Ultimate access across every page and action.', TRUE),
    ('Store Manager', 'Daily operations lead with broad store-console access.', FALSE),
    ('Catalog Specialist', 'Maintains departments, products and promotional content.', FALSE),
    ('Fulfillment Lead', 'Owns order flow, pickup readiness and inventory movement.', FALSE)
ON CONFLICT (name) DO NOTHING;

INSERT INTO permission_pages (slug, name, description, sort_order) VALUES
    ('admin-overview', 'Overview', 'Store operations dashboard.', 1),
    ('admin-inventory', 'Inventory', 'Inventory health and replenishment.', 2),
    ('admin-fulfillment', 'Fulfillment', 'Order flow by fulfillment stage.', 3),
    ('admin-campaigns', 'Campaigns', 'Promotional planning controls.', 4),
    ('admin-catalog', 'Catalog', 'Category and product management.', 5),
    ('admin-orders', 'Orders', 'Checkout order book.', 6),
    ('admin-permissions', 'Permissions', 'Role and page permission management.', 12),
    ('storefront', 'Storefront', 'Customer-facing shopping experience.', 13),
    ('admin-customers', 'Customers', 'Customer portal membership, points and purchase controls.', 8),
    ('admin-payments', 'Payments', 'Payment ledger, tender status and transaction controls.', 7),
    ('admin-settings', 'Settings', 'System-wide configuration for tax, invoicing, shipping, and branding.', 9),
    ('admin-sales', 'Sales', 'Sales pipeline status, channel and payment tracking.', 10),
    ('admin-invoices', 'Invoices', 'Invoice generation, billing details and payment records.', 11),
    ('admin-support', 'Support', 'Guest support conversation inbox and replies.', 14)
ON CONFLICT (slug) DO NOTHING;

-- Super Admin: full CRUD on all pages
INSERT INTO role_page_permissions (role_id, page_id, can_create, can_read, can_update, can_delete)
SELECT r.id, p.id, TRUE, TRUE, TRUE, TRUE
FROM roles r
CROSS JOIN permission_pages p
WHERE r.name = 'Super Admin'
ON CONFLICT (role_id, page_id) DO NOTHING;

-- Store Manager
INSERT INTO role_page_permissions (role_id, page_id, can_create, can_read, can_update, can_delete)
SELECT r.id, p.id, v.can_create, v.can_read, v.can_update, v.can_delete
FROM roles r
JOIN (
    VALUES
        ('admin-overview', FALSE, TRUE, TRUE, FALSE),
        ('admin-inventory', FALSE, TRUE, TRUE, FALSE),
        ('admin-fulfillment', FALSE, TRUE, TRUE, FALSE),
        ('admin-campaigns', TRUE, TRUE, TRUE, FALSE),
        ('admin-catalog', TRUE, TRUE, TRUE, TRUE),
        ('admin-orders', FALSE, TRUE, TRUE, FALSE),
        ('admin-payments', TRUE, TRUE, TRUE, TRUE),
        ('admin-customers', TRUE, TRUE, TRUE, TRUE),
        ('admin-settings', FALSE, TRUE, FALSE, FALSE),
        ('admin-sales', TRUE, TRUE, TRUE, FALSE),
        ('admin-invoices', TRUE, TRUE, TRUE, FALSE),
        ('admin-permissions', FALSE, TRUE, FALSE, FALSE),
        ('storefront', FALSE, TRUE, FALSE, FALSE),
        ('admin-support', TRUE, TRUE, TRUE, FALSE)
) AS v(slug, can_create, can_read, can_update, can_delete) ON TRUE
JOIN permission_pages p ON p.slug = v.slug
WHERE r.name = 'Store Manager'
ON CONFLICT (role_id, page_id) DO NOTHING;

-- Catalog Specialist
INSERT INTO role_page_permissions (role_id, page_id, can_create, can_read, can_update, can_delete)
SELECT r.id, p.id, v.can_create, v.can_read, v.can_update, v.can_delete
FROM roles r
JOIN (
    VALUES
        ('admin-overview', FALSE, TRUE, FALSE, FALSE),
        ('admin-inventory', FALSE, FALSE, FALSE, FALSE),
        ('admin-fulfillment', FALSE, FALSE, FALSE, FALSE),
        ('admin-campaigns', FALSE, TRUE, TRUE, FALSE),
        ('admin-catalog', TRUE, TRUE, TRUE, TRUE),
        ('admin-orders', FALSE, TRUE, FALSE, FALSE),
        ('admin-payments', FALSE, TRUE, FALSE, FALSE),
        ('admin-customers', FALSE, TRUE, FALSE, FALSE),
        ('admin-permissions', FALSE, FALSE, FALSE, FALSE),
        ('storefront', FALSE, TRUE, FALSE, FALSE)
) AS v(slug, can_create, can_read, can_update, can_delete) ON TRUE
JOIN permission_pages p ON p.slug = v.slug
WHERE r.name = 'Catalog Specialist'
ON CONFLICT (role_id, page_id) DO NOTHING;

-- Fulfillment Lead
INSERT INTO role_page_permissions (role_id, page_id, can_create, can_read, can_update, can_delete)
SELECT r.id, p.id, v.can_create, v.can_read, v.can_update, v.can_delete
FROM roles r
JOIN (
    VALUES
        ('admin-overview', FALSE, TRUE, FALSE, FALSE),
        ('admin-inventory', FALSE, TRUE, TRUE, FALSE),
        ('admin-fulfillment', TRUE, TRUE, TRUE, FALSE),
        ('admin-campaigns', FALSE, FALSE, FALSE, FALSE),
        ('admin-catalog', FALSE, FALSE, FALSE, FALSE),
        ('admin-orders', FALSE, TRUE, TRUE, FALSE),
        ('admin-payments', FALSE, TRUE, TRUE, FALSE),
        ('admin-customers', FALSE, TRUE, FALSE, FALSE),
        ('admin-permissions', FALSE, FALSE, FALSE, FALSE),
        ('storefront', FALSE, FALSE, FALSE, FALSE)
) AS v(slug, can_create, can_read, can_update, can_delete) ON TRUE
JOIN permission_pages p ON p.slug = v.slug
WHERE r.name = 'Fulfillment Lead'
ON CONFLICT (role_id, page_id) DO NOTHING;

-- ============================================================================
-- 2. Shipping Services & System Settings (Malaysian Defaults, Delivery Off)
-- ============================================================================

INSERT INTO shipping_services
    (code, name, carrier, min_delivery_days, max_delivery_days, is_active, sort_order)
VALUES
    ('standard', 'Standard delivery', 'Online Shopping Delivery', 3, 5, FALSE, 1),
    ('express', 'Express delivery', 'Online Shopping Delivery', 1, 2, FALSE, 2)
ON CONFLICT (code) DO NOTHING;

INSERT INTO shipping_service_rates (service_id, shipping_class, base_cents, per_item_cents)
SELECT shipping_services.id, rates.shipping_class, rates.base_cents, rates.per_item_cents
FROM shipping_services
JOIN (
    VALUES
        ('standard', 'parcel', 699, 99),
        ('standard', 'bulky', 2499, 499),
        ('standard', 'freight', 7999, 1499),
        ('express', 'parcel', 1299, 149),
        ('express', 'bulky', 3999, 799)
) AS rates(service_code, shipping_class, base_cents, per_item_cents)
    ON rates.service_code = shipping_services.code
ON CONFLICT (service_id, shipping_class) DO NOTHING;

INSERT INTO system_settings (key, value, value_type, category, description) VALUES
    ('general.company_name', 'EKOWAY HARDWARE SDN. BHD.', 'string', 'general', 'Registered company name shown on invoices and storefront branding.'),
    ('general.company_registration_number', '1353510-A', 'string', 'general', 'SSM registration number.'),
    ('general.company_address', 'No. 43-44, Ground Floor, Lorong Salim 17, Jalan Salim, 96000 Sibu, Sarawak', 'string', 'general', 'Registered business and mailing address.'),
    ('general.company_phone', '084-253 883', 'string', 'general', 'Store telephone number.'),
    ('general.company_whatsapp', '+60 17-405 6993', 'string', 'general', 'Store WhatsApp number.'),
    ('general.privacy_contact_name', 'James Wong', 'string', 'general', 'Contact person for privacy and personal-data requests.'),
    ('general.privacy_contact_email', 'ekowayhardware@gmail.com', 'string', 'general', 'Email for privacy and personal-data requests.'),
    ('general.currency_code', 'MYR', 'string', 'general', 'ISO currency code used across sales and invoicing.'),
    ('sales.default_tax_rate_bps', '0', 'int', 'sales', 'Default tax rate in basis points. Keep at 0 until SST treatment is confirmed.'),
    ('invoicing.number_prefix', 'INV-', 'string', 'invoicing', 'Prefix applied to generated invoice numbers.'),
    ('invoicing.next_sequence', '1001', 'int', 'invoicing', 'Next invoice sequence number to allocate.'),
    ('invoicing.payment_terms_days', '30', 'int', 'invoicing', 'Default number of days until an invoice is due.'),
    ('inventory.unpaid_release_minutes', '60', 'int', 'inventory', 'Minutes an unpaid order holds stock before release. A verified late payment safely re-acquires stock or creates a visible stock exception without making inventory negative.'),
    ('inventory.import_low_stock_threshold', '3', 'int', 'inventory', 'Low-stock threshold applied to products created by the AutoCount catalogue import.'),
    ('shipping.standard.enabled', 'false', 'bool', 'shipping', 'Enable standard delivery only after Ekoway approves its real rates and coverage.'),
    ('shipping.express.enabled', 'false', 'bool', 'shipping', 'Enable express delivery only after Ekoway approves its real rates and coverage.'),
    ('shipping.standard.parcel.base_cents', '699', 'int', 'shipping', 'Standard delivery base charge for parcel items, in cents.'),
    ('shipping.standard.parcel.per_item_cents', '99', 'int', 'shipping', 'Standard delivery charge per parcel item, in cents.'),
    ('shipping.standard.bulky.base_cents', '2499', 'int', 'shipping', 'Standard delivery base charge for bulky items, in cents.'),
    ('shipping.standard.bulky.per_item_cents', '499', 'int', 'shipping', 'Standard delivery charge per bulky item, in cents.'),
    ('shipping.standard.freight.base_cents', '7999', 'int', 'shipping', 'Standard delivery base charge for freight items, in cents.'),
    ('shipping.standard.freight.per_item_cents', '1499', 'int', 'shipping', 'Standard delivery charge per freight item, in cents.'),
    ('shipping.express.parcel.base_cents', '1299', 'int', 'shipping', 'Express delivery base charge for parcel items, in cents.'),
    ('shipping.express.parcel.per_item_cents', '149', 'int', 'shipping', 'Express delivery charge per parcel item, in cents.'),
    ('shipping.express.bulky.base_cents', '3999', 'int', 'shipping', 'Express delivery base charge for bulky items, in cents.'),
    ('shipping.express.bulky.per_item_cents', '799', 'int', 'shipping', 'Express delivery charge per bulky item, in cents.')
ON CONFLICT (key) DO NOTHING;

-- ============================================================================
-- 3. Membership Tiers & Benefits
-- ============================================================================

INSERT INTO membership_tiers (name, rank, min_lifetime_purchase_cents, points_multiplier) VALUES
    ('Bronze', 1, 0, 1.00),
    ('Silver', 2, 50000, 1.25),
    ('Gold', 3, 150000, 1.50),
    ('Pro Xtra', 4, 300000, 2.00)
ON CONFLICT (name) DO NOTHING;

INSERT INTO membership_benefits (tier_id, title, description, sort_order)
SELECT t.id, v.title, v.description, v.sort_order
FROM (
    VALUES
        (1, 'Bronze', '1x points', 'Earn 1 point per dollar on every purchase.', 2),
        (2, 'Bronze', 'Order history', 'Track every past order and reorder in one click.', 1),
        (3, 'Bronze', 'Member pricing', 'Access to members-only prices on select items.', 0),
        (4, 'Silver', 'Extended returns', '90-day returns on most items.', 2),
        (5, 'Silver', '1.25x points', 'Earn 25% more points on every purchase.', 1),
        (6, 'Silver', 'Free delivery over $45', 'Free standard delivery on eligible orders above $45.', 0),
        (7, 'Gold', 'Priority support', 'Faster response times from our support team.', 3),
        (8, 'Gold', 'Early access to sales', 'Shop seasonal and holiday sales before everyone else.', 2),
        (9, 'Gold', '1.5x points', 'Earn 50% more points on every purchase.', 1),
        (10, 'Gold', 'Free delivery over $25', 'Free standard delivery on eligible orders above $25.', 0),
        (11, 'Pro Xtra', 'Dedicated Pro desk', 'A dedicated account team and dedicated support line.', 3),
        (12, 'Pro Xtra', 'Volume pricing', 'Bulk and Pro pricing on qualifying quantities.', 2),
        (13, 'Pro Xtra', '2x points', 'Earn double points on every purchase.', 1),
        (14, 'Pro Xtra', 'Free delivery', 'Free standard delivery on all eligible orders.', 0)
) AS v(seq, tier_name, title, description, sort_order)
JOIN membership_tiers t ON t.name = v.tier_name
WHERE NOT EXISTS (
    SELECT 1
    FROM membership_benefits b
    WHERE b.tier_id = t.id AND b.title = v.title
)
ORDER BY v.seq;

-- ============================================================================
-- 4. Catalog Categories, Baseline Fixture Products & Supplier
-- ============================================================================

INSERT INTO categories (slug, name, teaser, sort_order) VALUES
    ('all', 'Shop All Departments', 'Browse products available from Ekoway Hardware.', 1),
    ('tools', 'Tools', 'Cordless systems, combo kits and garage-ready essentials.', 2),
    ('lumber', 'Lumber', 'Deck boards, framing packs and project quantities.', 3),
    ('paint', 'Paint', 'Interior refreshes, primers and color-matched finishes.', 4),
    ('appliances', 'Appliances', 'Kitchen upgrades with delivery and haul-away support.', 5),
    ('garden', 'Garden Center', 'Outdoor power, mulch, planters and spring prep.', 6),
    ('bath', 'Bath', 'Vanities, toilets and fixtures for quick bathroom resets.', 7),
    ('building-materials', 'Building Materials', 'Pavers, patio packs and bulky project essentials.', 8),
    ('storage', 'Storage', 'Totes, shelving and organization for garages and sheds.', 9)
ON CONFLICT (slug) DO NOTHING;

-- Fixture products stay unpublished (`featured = FALSE`) until explicitly published or imported.
INSERT INTO products (
    name, category_slug, price_cents, badge, description, tone,
    featured, sort_order, stock_quantity, low_stock_threshold
)
SELECT v.name, v.category_slug, v.price_cents, v.badge, v.description, v.tone,
       FALSE, v.sort_order, v.stock_quantity, v.low_stock_threshold
FROM (
    VALUES
        ('Milwaukee M18 9-Tool Combo Kit', 'tools', 64900, 'Special Buy', 'Two batteries, charger and contractor bag for garages, remodels and everyday doer jobs.', 'Milwaukee', 1, 25, 5),
        ('Pressure-Treated Decking Starter Pack', 'lumber', 54900, 'Weekend Project', 'Deck boards, posts and hardware grouped for a cleaner project kickoff.', 'Deck Build', 2, 12, 5),
        ('BEHR Ultra Scuff Defense Interior Paint', 'paint', 4298, 'Top Rated', 'Low-sheen interior coverage with durable washability for high-traffic spaces.', 'BEHR', 3, 48, 10),
        ('Frigidaire Front Control Dishwasher', 'appliances', 29900, 'Fast Delivery', 'Stainless finish, quiet operation and install-friendly scheduling for kitchen updates.', 'Frigidaire', 4, 8, 5),
        ('RYOBI 18V Walk-Behind Lawn Mower Kit', 'garden', 26900, 'Spring Black Friday', 'Battery mower bundle for smaller yards, weekend touchups and low-maintenance storage.', 'RYOBI', 5, 16, 5),
        ('Glacier Bay Shaila Vanity Combo', 'bath', 39800, 'Bath Refresh', 'Sink, cabinet and mirror styling arranged for a quick bathroom overhaul.', 'Glacier Bay', 6, 3, 5),
        ('Pavestone Patio Project Pallet', 'building-materials', 64900, 'Bulk Savings', 'A patio-ready paver assortment for outdoor living upgrades and curb appeal.', 'Pavestone', 7, 20, 5),
        ('Husky Heavy-Duty Storage Tote 2-Pack', 'storage', 2798, 'Everyday Value', 'Garage, attic and jobsite storage with durable lids and stackable footprints.', 'Husky', 8, 52, 10)
) AS v(name, category_slug, price_cents, badge, description, tone, sort_order, stock_quantity, low_stock_threshold)
WHERE NOT EXISTS (
    SELECT 1 FROM products p WHERE p.name = v.name
)
ORDER BY v.sort_order;

INSERT INTO supplier_info (name, email, phone)
SELECT 'Hardware Supply Co', 'orders@hardwaresupply.com', '555-0100'
WHERE NOT EXISTS (
    SELECT 1 FROM supplier_info WHERE name = 'Hardware Supply Co'
);

-- ============================================================================
-- 5. Dashboard Demo Panels & Customer Portal Seed Profiles
-- ============================================================================

INSERT INTO admin_metrics (label, value, detail, sort_order)
SELECT v.label, v.value, v.detail, v.sort_order
FROM (
    VALUES
        ('Online revenue today', '$482,400', '+18.2% vs last Tuesday', 1),
        ('Orders ready for pickup', '1,284', '72 are tagged for priority lanes', 2),
        ('Low-stock spring SKUs', '94', '12 require urgent replenishment', 3),
        ('Install consultations', '231', 'Bath and appliance demand are leading', 4)
) AS v(label, value, detail, sort_order)
WHERE NOT EXISTS (SELECT 1 FROM admin_metrics m WHERE m.label = v.label)
ORDER BY v.sort_order;

INSERT INTO inventory_items (department, on_hand, lead_region, status, note, sort_order)
SELECT v.department, v.on_hand, v.lead_region, v.status, v.note, v.sort_order
FROM (
    VALUES
        ('Cordless Tools', '412 units', 'South', 'Healthy', 'Promo inventory stable', 1),
        ('Deck Boards', '88 bundles', 'Northeast', 'Low', 'Rush transfer queued', 2),
        ('Interior Paint', '235 cans', 'Midwest', 'Healthy', 'Tinting lane clear', 3),
        ('Dishwashers', '46 units', 'West', 'Watch', 'Vendor ETA under review', 4),
        ('Outdoor Power', '124 units', 'South', 'Healthy', 'Spring event in stock', 5),
        ('Vanities', '29 units', 'West', 'Low', 'Install demand spike', 6)
) AS v(department, on_hand, lead_region, status, note, sort_order)
WHERE NOT EXISTS (SELECT 1 FROM inventory_items i WHERE i.department = v.department)
ORDER BY v.sort_order;

INSERT INTO fulfillment_items (stage, title, detail, sort_order)
SELECT v.stage, v.title, v.detail, v.sort_order
FROM (
    VALUES
        ('Picking', 'Milwaukee combo pallet', 'Store 118 · 14 items', 1),
        ('Picking', 'Deck board transfer', 'Cross-dock by 10:40', 2),
        ('Staging', 'Patio pickup bundle', 'Curbside lane 2', 3),
        ('Staging', 'Paint contractor order', 'Color match complete', 4),
        ('Delivery', 'Appliance install route', 'Truck 9 · ETA 12:25', 5),
        ('Delivery', 'Paver drop shipment', 'Jobsite gate code verified', 6)
) AS v(stage, title, detail, sort_order)
WHERE NOT EXISTS (SELECT 1 FROM fulfillment_items f WHERE f.title = v.title)
ORDER BY v.sort_order;

INSERT INTO campaign_options (name, description, sort_order)
SELECT v.name, v.description, v.sort_order
FROM (
    VALUES
        ('Spring Black Friday', 'Daily merchandising updates for outdoor power, patio and spring demand peaks.', 1),
        ('Patio and Garden', 'Seasonal placement strategy for outdoor refresh projects and add-on bulk items.', 2),
        ('Kitchen Refresh', 'Appliance-forward pricing and install messaging for fast-converting remodel traffic.', 3)
) AS v(name, description, sort_order)
WHERE NOT EXISTS (SELECT 1 FROM campaign_options c WHERE c.name = v.name)
ORDER BY v.sort_order;

INSERT INTO activity_items (happened_at, detail, sort_order)
SELECT v.happened_at, v.detail, v.sort_order
FROM (
    VALUES
        ('08:10', 'Milwaukee battery promo moved to the hero slot for western stores.', 1),
        ('08:42', 'Pro desk quote approved for Falcon Builders deck materials order.', 2),
        ('09:05', 'Dishwasher install route synced with updated delivery windows.', 3)
) AS v(happened_at, detail, sort_order)
WHERE NOT EXISTS (SELECT 1 FROM activity_items a WHERE a.detail = v.detail)
ORDER BY v.sort_order;

INSERT INTO customer_portal_profiles (
    customer_name, customer_email, membership_tier, points_balance,
    lifetime_purchase_cents, total_orders, last_purchase_at
) VALUES
    ('Falcon Builders', 'ap@falconbuilders.com', 'Pro Xtra', 1840, 184000, 3, TIMESTAMPTZ '2026-06-29T08:42:00Z'),
    ('Dana Whitfield', 'dana.w@example.com', 'Silver', 649, 64900, 1, TIMESTAMPTZ '2026-06-29T07:15:00Z')
ON CONFLICT (customer_email) DO NOTHING;

COMMIT;
