use anyhow::{Result, anyhow, bail};
use sqlx::PgPool;
use std::collections::{BTreeMap, HashMap};

use crate::db::settings::fetch_setting_int;
use crate::models::{CatalogueImportReport, CatalogueImportRow};

/// Columns the AutoCount catalogue export is expected to carry.
const REQUIRED_HEADERS: &[&str] = &[
    "item_code",
    "display_name",
    "category",
    "uom",
    "stock_qty",
    "price_myr",
];

/// Minimal RFC4180 reader: the export contains quoted fields with commas and doubled
/// quotes inside product names, so splitting on ',' is not sufficient.
pub(crate) fn parse_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut at_field_start = true;
    let mut chars = line.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '"' if in_quotes && chars.peek() == Some(&'"') => {
                current.push('"');
                chars.next();
                at_field_start = false;
            }
            '"' if at_field_start && !in_quotes => {
                in_quotes = true;
                at_field_start = false;
            }
            '"' if in_quotes => {
                in_quotes = false;
            }
            ',' if !in_quotes => {
                fields.push(std::mem::take(&mut current));
                at_field_start = true;
            }
            _ => {
                current.push(ch);
                at_field_start = false;
            }
        }
    }
    fields.push(current);
    fields
}

/// Splits CSV text into logical records while honoring quoted newlines and tracking
/// the 1-based physical line number where each non-empty record started.
pub(crate) fn split_csv_records(body: &str) -> Result<Vec<(usize, String)>> {
    let body = body.trim_start_matches('\u{feff}');
    let mut records = Vec::new();
    let mut current = String::new();
    let mut record_start_line = 1usize;
    let mut physical_line = 1usize;
    let mut in_quotes = false;
    let mut at_field_start = true;
    let mut chars = body.chars().peekable();

    while let Some(ch) = chars.next() {
        if current.is_empty() && ch != '\n' && ch != '\r' {
            record_start_line = physical_line;
        }
        match ch {
            '"' if in_quotes && chars.peek() == Some(&'"') => {
                current.push('"');
                current.push(chars.next().unwrap_or('"'));
                at_field_start = false;
            }
            '"' if at_field_start && !in_quotes => {
                in_quotes = true;
                at_field_start = false;
                current.push('"');
            }
            '"' if in_quotes => {
                in_quotes = false;
                current.push('"');
            }
            ',' if !in_quotes => {
                current.push(',');
                at_field_start = true;
            }
            '\r' if !in_quotes => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                if !current.trim().is_empty() {
                    records.push((record_start_line, std::mem::take(&mut current)));
                } else {
                    current.clear();
                }
                at_field_start = true;
                physical_line += 1;
            }
            '\n' if !in_quotes => {
                if !current.trim().is_empty() {
                    records.push((record_start_line, std::mem::take(&mut current)));
                } else {
                    current.clear();
                }
                at_field_start = true;
                physical_line += 1;
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                current.push('\n');
                at_field_start = false;
                physical_line += 1;
            }
            '\n' => {
                current.push('\n');
                at_field_start = false;
                physical_line += 1;
            }
            _ => {
                current.push(ch);
                at_field_start = false;
            }
        }
    }

    if in_quotes {
        bail!("Unclosed quoted field in CSV starting near line {record_start_line}.");
    }

    if !current.trim().is_empty() {
        records.push((record_start_line, current));
    }

    Ok(records)
}

fn slugify(value: &str) -> String {
    let mut slug = String::with_capacity(value.len());
    let mut last_dash = true;
    for ch in value.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            last_dash = false;
        } else if !last_dash {
            slug.push('-');
            last_dash = true;
        }
    }
    slug.trim_matches('-').to_string()
}

fn resolve_category_slug_and_name(raw_category: &str) -> (String, String) {
    let trimmed = raw_category.trim();
    let mut slug = slugify(trimmed);
    if slug.len() > 64 {
        slug = slug
            .chars()
            .take(64)
            .collect::<String>()
            .trim_matches('-')
            .to_string();
    }
    if slug == "all" {
        return ("uncategorized".to_string(), "Uncategorized".to_string());
    }
    (slug, trimmed.to_string())
}

fn strip_numeric_grouping(raw: &str) -> String {
    raw.trim().replace(',', "")
}

fn price_to_cents(raw: &str) -> Result<i32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("price is empty");
    }
    let without_currency = trimmed
        .strip_prefix("MYR")
        .or_else(|| trimmed.strip_prefix("myr"))
        .or_else(|| trimmed.strip_prefix("RM"))
        .or_else(|| trimmed.strip_prefix("rm"))
        .unwrap_or(trimmed)
        .trim();
    let normalized = strip_numeric_grouping(without_currency);
    if normalized.is_empty() {
        bail!("price '{raw}' is empty");
    }
    if normalized.starts_with('-') {
        bail!("price '{raw}' is negative");
    }
    let unsigned = normalized.strip_prefix('+').unwrap_or(&normalized);
    let mut parts = unsigned.split('.');
    let whole_str = parts.next().unwrap_or("");
    let frac_str = parts.next();
    if parts.next().is_some()
        || (whole_str.is_empty() && frac_str.is_none_or(str::is_empty))
        || !whole_str.bytes().all(|b| b.is_ascii_digit())
    {
        bail!("price '{raw}' is not a valid amount");
    }
    let whole: i64 = if whole_str.is_empty() {
        0
    } else {
        whole_str
            .parse()
            .map_err(|_| anyhow!("price '{raw}' is too large"))?
    };
    let frac_cents: i64 = match frac_str {
        None | Some("") => 0,
        Some(frac) => {
            if !frac.bytes().all(|b| b.is_ascii_digit()) {
                bail!("price '{raw}' is not a valid amount");
            }
            let d1 = frac
                .as_bytes()
                .first()
                .map(|b| i64::from(b - b'0'))
                .unwrap_or(0);
            let d2 = frac
                .as_bytes()
                .get(1)
                .map(|b| i64::from(b - b'0'))
                .unwrap_or(0);
            let round_up = frac.as_bytes().get(2).is_some_and(|b| *b >= b'5');
            d1 * 10 + d2 + i64::from(round_up)
        }
    };
    let total_cents = whole
        .checked_mul(100)
        .and_then(|value| value.checked_add(frac_cents))
        .ok_or_else(|| anyhow!("price '{raw}' exceeds maximum supported amount"))?;
    i32::try_from(total_cents)
        .map_err(|_| anyhow!("price '{raw}' exceeds maximum supported amount"))
}

fn parse_stock_quantity(raw: &str) -> Result<i32> {
    let normalized = strip_numeric_grouping(raw);
    if normalized.is_empty() {
        return Ok(0);
    }
    let value: f64 = normalized
        .parse()
        .map_err(|_| anyhow!("stock_qty '{raw}' is not a number"))?;
    if !value.is_finite() || value < 0.0 || value > f64::from(i32::MAX) {
        bail!("stock_qty '{raw}' is out of range");
    }
    Ok(value.round() as i32)
}

/// Parses the uploaded CSV, rejecting the whole file if the header is wrong. Bad individual
/// rows are collected rather than aborting: a single malformed line in 7,000 should not
/// cost the operator the entire import.
pub fn parse_catalogue_csv(body: &str) -> Result<(Vec<CatalogueImportRow>, Vec<String>)> {
    let mut records = split_csv_records(body)?.into_iter();
    let (_, header_line) = records
        .next()
        .ok_or_else(|| anyhow!("The file is empty."))?;
    let headers: Vec<String> = parse_csv_line(header_line.trim_start_matches('\u{feff}'))
        .into_iter()
        .map(|h| h.trim().to_lowercase())
        .collect();

    let index_of = |name: &str| headers.iter().position(|h| h == name);
    let missing: Vec<&str> = REQUIRED_HEADERS
        .iter()
        .copied()
        .filter(|h| index_of(h).is_none())
        .collect();
    if !missing.is_empty() {
        bail!("The file is missing these columns: {}.", missing.join(", "));
    }

    let (i_code, i_name, i_cat, i_uom, i_qty, i_price) = (
        index_of("item_code").ok_or_else(|| anyhow::anyhow!("Missing item_code column"))?,
        index_of("display_name").ok_or_else(|| anyhow::anyhow!("Missing display_name column"))?,
        index_of("category").ok_or_else(|| anyhow::anyhow!("Missing category column"))?,
        index_of("uom").ok_or_else(|| anyhow::anyhow!("Missing uom column"))?,
        index_of("stock_qty").ok_or_else(|| anyhow::anyhow!("Missing stock_qty column"))?,
        index_of("price_myr").ok_or_else(|| anyhow::anyhow!("Missing price_myr column"))?,
    );

    let mut rows = Vec::new();
    let mut problems = Vec::new();

    for (line_no, line) in records {
        let fields = parse_csv_line(&line);
        let get = |i: usize| fields.get(i).map(|s| s.trim()).unwrap_or_default();

        let item_code = get(i_code).to_string();
        let name = get(i_name).to_string();
        let category = get(i_cat).to_string();

        if item_code.is_empty() || name.is_empty() || category.is_empty() {
            problems.push(format!(
                "line {line_no}: item code, name and category are required"
            ));
            continue;
        }

        let price_cents = match price_to_cents(get(i_price)) {
            Ok(cents) => cents,
            Err(error) => {
                problems.push(format!("line {line_no}: {error}"));
                continue;
            }
        };

        let stock_quantity = match parse_stock_quantity(get(i_qty)) {
            Ok(qty) => qty,
            Err(error) => {
                problems.push(format!("line {line_no}: {error}"));
                continue;
            }
        };

        let uom = {
            let raw_uom = get(i_uom);
            if raw_uom.is_empty() {
                "UNIT".to_string()
            } else {
                raw_uom.to_string()
            }
        };

        rows.push(CatalogueImportRow {
            item_code,
            name,
            category,
            uom,
            stock_quantity,
            price_cents,
        });
    }

    Ok((rows, problems))
}

/// Upserts every row against (source_item_code, source_uom) so re-running the import
/// refreshes prices and stock instead of duplicating the catalogue.
pub async fn import_catalogue(
    pool: &PgPool,
    body: impl Into<String>,
) -> Result<CatalogueImportReport> {
    const MAX_IMPORT_ROWS: usize = 25_000;
    let owned_body = body.into();
    let (rows, mut problems) =
        tokio::task::spawn_blocking(move || parse_catalogue_csv(&owned_body))
            .await
            .map_err(|error| anyhow!("Catalogue CSV parsing task failed: {error}"))??;
    if rows.is_empty() {
        bail!("No usable rows found in the file.");
    }
    let rows_read = rows.len();
    if rows_read > MAX_IMPORT_ROWS {
        bail!("Catalogue import exceeds the {MAX_IMPORT_ROWS}-row limit per upload.");
    }

    let mut usable_rows: Vec<(usize, CatalogueImportRow, String)> = Vec::new();
    let mut categories: BTreeMap<String, String> = BTreeMap::new();
    for (seq, row) in rows.into_iter().enumerate() {
        let (slug, category_name) = resolve_category_slug_and_name(&row.category);
        if slug.is_empty() {
            problems.push(format!("{}: category could not be resolved", row.item_code));
            continue;
        }
        categories.entry(slug.clone()).or_insert(category_name);
        usable_rows.push((seq, row, slug));
    }

    let low_stock_threshold =
        fetch_setting_int(pool, "inventory.import_low_stock_threshold", 3).await?;

    let mut tx = pool.begin().await?;

    let existing_max: i32 =
        sqlx::query_scalar::<_, Option<i32>>("SELECT MAX(sort_order) FROM categories")
            .fetch_one(&mut *tx)
            .await?
            .unwrap_or(0);

    let mut categories_created = 0usize;
    for (offset, (slug, name)) in categories.iter().enumerate() {
        let inserted = sqlx::query_scalar::<_, bool>(
            r#"
            INSERT INTO categories (slug, name, teaser, sort_order)
            VALUES ($1, $2, $3, $4)
            ON CONFLICT (slug) DO UPDATE SET name = EXCLUDED.name
            RETURNING (xmax = 0) AS inserted
            "#,
        )
        .bind(slug)
        .bind(name)
        .bind(format!("Shop {name} at Ekoway Hardware."))
        .bind(existing_max + 1 + offset as i32)
        .fetch_one(&mut *tx)
        .await?;
        if inserted {
            categories_created += 1;
        }
    }

    let mut item_codes: Vec<&str> = Vec::with_capacity(usable_rows.len());
    let mut uoms: Vec<&str> = Vec::with_capacity(usable_rows.len());
    for (_, row, _) in &usable_rows {
        item_codes.push(row.item_code.as_str());
        uoms.push(row.uom.as_str());
    }

    let matched_products = sqlx::query_as::<_, (i32, String, String)>(
        r#"
        SELECT DISTINCT p.id, p.source_item_code, p.source_uom
        FROM products p
        JOIN UNNEST($1::text[], $2::text[]) AS k(item_code, uom)
          ON p.source_item_code = k.item_code
         AND p.source_uom = k.uom
        WHERE p.source_item_code <> ''
        ORDER BY p.id ASC
        "#,
    )
    .bind(&item_codes)
    .bind(&uoms)
    .fetch_all(&mut *tx)
    .await?;

    let mut id_by_key: HashMap<(String, String), i32> =
        HashMap::with_capacity(matched_products.len());
    let mut existing_ids: Vec<i32> = Vec::with_capacity(matched_products.len());
    for (id, code, uom) in matched_products {
        id_by_key.insert((code, uom), id);
        existing_ids.push(id);
    }

    let mut deductions_by_product: HashMap<i32, i32> = HashMap::new();
    if !existing_ids.is_empty() {
        // Acquire product row locks strictly in canonical `id ASC` order so concurrent
        // checkouts, order edits, and return restocks can never AB-BA deadlock with imports.
        sqlx::query("SELECT id FROM products WHERE id = ANY($1) ORDER BY id ASC FOR UPDATE")
            .bind(&existing_ids)
            .fetch_all(&mut *tx)
            .await?;

        let deductions = sqlx::query_as::<_, (i32, i32)>(
            r#"
            WITH order_deductions AS (
                SELECT oi.product_id, SUM(oi.quantity)::bigint AS ordered_qty
                FROM order_items oi
                JOIN orders o ON o.id = oi.order_id
                WHERE oi.product_id = ANY($1)
                  AND o.stock_released_at IS NULL
                  AND NOT EXISTS (
                      SELECT 1
                      FROM invoices inv
                      WHERE inv.order_id = o.id
                        AND inv.voided_at IS NULL
                        AND inv.exported_to_autocount_at IS NOT NULL
                  )
                GROUP BY oi.product_id
            ),
            return_restocks AS (
                SELECT ori.product_id, SUM(ori.accepted_quantity)::bigint AS restocked_qty
                FROM order_return_items ori
                JOIN order_returns r ON r.id = ori.return_id
                JOIN orders o ON o.id = r.order_id
                WHERE ori.product_id = ANY($1)
                  AND ori.restocked_at IS NOT NULL
                  AND o.stock_released_at IS NULL
                  AND NOT EXISTS (
                      SELECT 1
                      FROM invoices inv
                      WHERE inv.order_id = o.id
                        AND inv.voided_at IS NULL
                        AND inv.exported_to_autocount_at IS NOT NULL
                  )
                GROUP BY ori.product_id
            )
            SELECT od.product_id,
                   GREATEST(od.ordered_qty - COALESCE(rr.restocked_qty, 0), 0)::integer AS net_deduction
            FROM order_deductions od
            LEFT JOIN return_restocks rr ON rr.product_id = od.product_id
            "#,
        )
        .bind(&existing_ids)
        .fetch_all(&mut *tx)
        .await?;

        for (product_id, net_deduction) in deductions {
            deductions_by_product.insert(product_id, net_deduction);
        }
    }

    let mut existing_rows: Vec<(i32, usize, CatalogueImportRow, String)> = Vec::new();
    let mut new_rows: Vec<(usize, CatalogueImportRow, String)> = Vec::new();
    for (seq, row, slug) in usable_rows {
        if let Some(&product_id) = id_by_key.get(&(row.item_code.clone(), row.uom.clone())) {
            existing_rows.push((product_id, seq, row, slug));
        } else {
            new_rows.push((seq, row, slug));
        }
    }

    existing_rows.sort_by_key(|(product_id, seq, _, _)| (*product_id, *seq));
    new_rows.sort_by(|(seq_a, a, _), (seq_b, b, _)| {
        a.item_code
            .cmp(&b.item_code)
            .then_with(|| a.uom.cmp(&b.uom))
            .then_with(|| seq_a.cmp(seq_b))
    });

    let mut created = 0usize;
    let mut updated = 0usize;

    for (product_id, _, row, slug) in existing_rows {
        let net_deduction = deductions_by_product.get(&product_id).copied().unwrap_or(0);
        let adjusted_stock = (row.stock_quantity - net_deduction).max(0);
        sqlx::query(
            r#"
            UPDATE products
            SET name = $2,
                category_slug = $3,
                price_cents = $4,
                stock_quantity = $5,
                imported_at = now()
            WHERE id = $1
            "#,
        )
        .bind(product_id)
        .bind(&row.name)
        .bind(&slug)
        .bind(row.price_cents)
        .bind(adjusted_stock)
        .execute(&mut *tx)
        .await?;
        updated += 1;
    }

    for (_, row, slug) in new_rows {
        let inserted = sqlx::query_scalar::<_, bool>(
            r#"
            INSERT INTO products (
                name, category_slug, price_cents, badge, description, tone,
                featured, sort_order, stock_quantity, low_stock_threshold,
                source_item_code, source_uom, imported_at
            )
            -- featured=TRUE on insert because the storefront query filters on it, so an
            -- imported product would otherwise be invisible. It is deliberately NOT in the
            -- update list: once staff hide a product, a re-import must not republish it.
            VALUES ($1, $2, $3, '', '', 'neutral', TRUE, 0, $4, $5, $6, $7, now())
            ON CONFLICT (source_item_code, source_uom)
                WHERE source_item_code <> ''
            DO UPDATE SET
                name = EXCLUDED.name,
                category_slug = EXCLUDED.category_slug,
                price_cents = EXCLUDED.price_cents,
                stock_quantity = GREATEST(
                    EXCLUDED.stock_quantity - GREATEST(
                        COALESCE((
                            SELECT SUM(oi.quantity)::bigint
                            FROM order_items oi
                            JOIN orders o ON o.id = oi.order_id
                            WHERE oi.product_id = products.id
                              AND o.stock_released_at IS NULL
                              AND NOT EXISTS (
                                  SELECT 1
                                  FROM invoices inv
                                  WHERE inv.order_id = o.id
                                    AND inv.voided_at IS NULL
                                    AND inv.exported_to_autocount_at IS NOT NULL
                              )
                        ), 0) - COALESCE((
                            SELECT SUM(ori.accepted_quantity)::bigint
                            FROM order_return_items ori
                            JOIN order_returns r ON r.id = ori.return_id
                            JOIN orders o ON o.id = r.order_id
                            WHERE ori.product_id = products.id
                              AND ori.restocked_at IS NOT NULL
                              AND o.stock_released_at IS NULL
                              AND NOT EXISTS (
                                  SELECT 1
                                  FROM invoices inv
                                  WHERE inv.order_id = o.id
                                    AND inv.voided_at IS NULL
                                    AND inv.exported_to_autocount_at IS NOT NULL
                              )
                        ), 0),
                        0
                    )::integer,
                    0
                ),
                imported_at = now()
            RETURNING (xmax = 0) AS inserted
            "#,
        )
        .bind(&row.name)
        .bind(&slug)
        .bind(row.price_cents)
        .bind(row.stock_quantity)
        .bind(low_stock_threshold)
        .bind(&row.item_code)
        .bind(&row.uom)
        .fetch_one(&mut *tx)
        .await?;

        if inserted {
            created += 1;
        } else {
            updated += 1;
        }
    }

    tx.commit().await?;

    problems.truncate(50); // enough to diagnose, not enough to flood the console
    Ok(CatalogueImportReport {
        rows_read,
        products_created: created,
        products_updated: updated,
        categories_created,
        problems,
    })
}
