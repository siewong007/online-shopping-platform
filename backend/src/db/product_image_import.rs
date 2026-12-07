use std::collections::BTreeMap;

use anyhow::{Result, anyhow, bail};
use sqlx::PgPool;

use crate::models::{ProductImageImportReport, ProductImageManifestRow};

use super::{
    catalog::validate_first_party_product_image_path,
    catalogue_import::{parse_csv_line, split_csv_records},
};

const REQUIRED_HEADERS: &[&str] = &[
    "item_code",
    "uom",
    "image_url",
    "source_owner",
    "rights_status",
    "match_confidence",
    "review_status",
];

fn accepted_rights_status(value: &str) -> bool {
    matches!(
        value,
        "owned" | "supplier-approved" | "manufacturer-approved"
    )
}

fn validate_first_party_path(value: &str) -> Result<()> {
    validate_first_party_product_image_path(value)
}

pub fn parse_product_image_manifest(
    body: &str,
) -> Result<(Vec<ProductImageManifestRow>, usize, Vec<String>)> {
    let (approved, pending, _rows_read, problems) = parse_product_image_manifest_with_count(body)?;
    Ok((approved, pending, problems))
}

fn parse_product_image_manifest_with_count(
    body: &str,
) -> Result<(Vec<ProductImageManifestRow>, usize, usize, Vec<String>)> {
    let all_records = split_csv_records(body)?;
    let rows_read = all_records.len().saturating_sub(1);
    let mut records = all_records.into_iter();
    let (_, header_line) = records
        .next()
        .ok_or_else(|| anyhow!("The file is empty."))?;
    let headers: Vec<String> = parse_csv_line(header_line.trim_start_matches('\u{feff}'))
        .into_iter()
        .map(|header| header.trim().to_ascii_lowercase())
        .collect();
    let index_of = |name: &str| headers.iter().position(|header| header == name);
    let missing: Vec<&str> = REQUIRED_HEADERS
        .iter()
        .copied()
        .filter(|header| index_of(header).is_none())
        .collect();
    if !missing.is_empty() {
        bail!("The file is missing these columns: {}.", missing.join(", "));
    }

    let source_page_index = index_of("candidate_page_url").or_else(|| index_of("source_page_url"));
    let mut approved = Vec::new();
    let mut pending = 0usize;
    let mut problems = Vec::new();
    let mut approved_by_key: BTreeMap<(String, String), String> = BTreeMap::new();

    for (line_number, line) in records {
        let fields = parse_csv_line(&line);
        let get = |name: &str| {
            index_of(name)
                .and_then(|index| fields.get(index))
                .map(|value| value.trim())
                .unwrap_or_default()
        };
        let review_status = get("review_status").to_ascii_lowercase();
        if review_status != "approved" {
            pending += 1;
            continue;
        }

        let item_code = get("item_code").to_string();
        let uom = get("uom").to_string();
        let image_url = get("image_url").to_string();
        let source_owner = get("source_owner").to_string();
        let rights_status = get("rights_status").to_ascii_lowercase();
        let match_confidence = get("match_confidence").to_ascii_uppercase();
        let source_page_url = source_page_index
            .and_then(|index| fields.get(index))
            .map(|value| value.trim().to_string())
            .unwrap_or_default();

        if item_code.is_empty() || uom.is_empty() {
            problems.push(format!(
                "line {line_number}: item_code and uom are required"
            ));
            continue;
        }
        if source_owner.is_empty() {
            problems.push(format!("line {line_number}: source_owner is required"));
            continue;
        }
        if !accepted_rights_status(&rights_status) {
            problems.push(format!(
                "line {line_number}: rights_status must be owned, supplier-approved, or manufacturer-approved"
            ));
            continue;
        }
        if !matches!(match_confidence.as_str(), "A" | "B") {
            problems.push(format!(
                "line {line_number}: match_confidence must be A or B"
            ));
            continue;
        }
        if let Err(error) = validate_first_party_path(&image_url) {
            problems.push(format!("line {line_number}: {error}"));
            continue;
        }
        if !source_page_url.is_empty() {
            if source_page_url.len() > 2048 {
                problems.push(format!("line {line_number}: source_page_url is too long"));
                continue;
            }
            let valid_source = reqwest::Url::parse(&source_page_url)
                .ok()
                .is_some_and(|url| url.scheme() == "https" && url.host_str().is_some());
            if !valid_source {
                problems.push(format!(
                    "line {line_number}: source_page_url must be a valid https URL"
                ));
                continue;
            }
        }

        let key = (item_code.clone(), uom.clone());
        if let Some(previous_url) = approved_by_key.insert(key, image_url.clone()) {
            problems.push(format!(
                "line {line_number}: duplicate approved key {item_code} / {uom} (previous image {previous_url})"
            ));
            continue;
        }

        approved.push(ProductImageManifestRow {
            item_code,
            uom,
            image_url,
            source_owner,
            source_page_url,
            rights_status,
            match_confidence,
        });
    }

    Ok((approved, pending, rows_read, problems))
}

pub async fn import_product_image_manifest(
    pool: &PgPool,
    body: impl Into<String>,
    dry_run: bool,
    changed_by: &str,
) -> Result<ProductImageImportReport> {
    const MAX_IMPORT_ROWS: usize = 25_000;
    let owned_body = body.into();
    let (mut approved_rows, rows_pending, rows_read, mut problems) =
        tokio::task::spawn_blocking(move || parse_product_image_manifest_with_count(&owned_body))
            .await
            .map_err(|error| anyhow!("Product image manifest parsing task failed: {error}"))??;
    if rows_read > MAX_IMPORT_ROWS {
        bail!("Product image manifest exceeds the {MAX_IMPORT_ROWS}-row limit per upload.");
    }
    approved_rows.sort_by(|a, b| {
        a.item_code
            .cmp(&b.item_code)
            .then_with(|| a.uom.cmp(&b.uom))
    });
    let approved_count = approved_rows.len();
    let mut products_matched = 0usize;
    let mut products_updated = 0usize;
    let mut products_unchanged = 0usize;

    if dry_run {
        for row in approved_rows {
            let product = sqlx::query_as::<_, (i32, String)>(
                r#"
                SELECT id, image_url
                FROM products
                WHERE source_item_code = $1 AND source_uom = $2
                "#,
            )
            .bind(&row.item_code)
            .bind(&row.uom)
            .fetch_optional(pool)
            .await?;

            let Some((_product_id, previous_image_url)) = product else {
                problems.push(format!(
                    "{} / {}: no matching imported product",
                    row.item_code, row.uom
                ));
                continue;
            };
            products_matched += 1;
            if previous_image_url == row.image_url {
                products_unchanged += 1;
            } else {
                products_updated += 1;
            }
        }
        problems.truncate(100);
        return Ok(ProductImageImportReport {
            dry_run,
            rows_read,
            rows_pending,
            approved_rows: approved_count,
            products_matched,
            products_updated,
            products_unchanged,
            problems,
        });
    }

    let mut tx = pool.begin().await?;

    let item_codes: Vec<&str> = approved_rows.iter().map(|r| r.item_code.as_str()).collect();
    let uoms: Vec<&str> = approved_rows.iter().map(|r| r.uom.as_str()).collect();
    let matched_ids = sqlx::query_as::<_, (i32, String, String)>(
        r#"
        SELECT DISTINCT p.id, p.source_item_code, p.source_uom
        FROM products p
        JOIN UNNEST($1::text[], $2::text[]) AS k(item_code, uom)
          ON p.source_item_code = k.item_code
         AND p.source_uom = k.uom
        ORDER BY p.id ASC
        "#,
    )
    .bind(&item_codes)
    .bind(&uoms)
    .fetch_all(&mut *tx)
    .await?;

    let mut id_by_key: std::collections::HashMap<(String, String), i32> =
        std::collections::HashMap::with_capacity(matched_ids.len());
    let mut ordered_ids: Vec<i32> = Vec::with_capacity(matched_ids.len());
    for (id, code, uom) in matched_ids {
        id_by_key.insert((code, uom), id);
        ordered_ids.push(id);
    }

    let mut locked_urls: std::collections::HashMap<i32, String> =
        std::collections::HashMap::with_capacity(ordered_ids.len());
    if !ordered_ids.is_empty() {
        let rows_locked = sqlx::query_as::<_, (i32, String)>(
            "SELECT id, image_url FROM products WHERE id = ANY($1) ORDER BY id ASC FOR UPDATE",
        )
        .bind(&ordered_ids)
        .fetch_all(&mut *tx)
        .await?;
        for (id, image_url) in rows_locked {
            locked_urls.insert(id, image_url);
        }
    }

    let mut ordered_approved: Vec<(i32, ProductImageManifestRow)> = Vec::new();
    for row in approved_rows {
        if let Some(&product_id) = id_by_key.get(&(row.item_code.clone(), row.uom.clone())) {
            ordered_approved.push((product_id, row));
        } else {
            problems.push(format!(
                "{} / {}: no matching imported product",
                row.item_code, row.uom
            ));
        }
    }
    ordered_approved.sort_by_key(|(product_id, _)| *product_id);

    for (product_id, row) in ordered_approved {
        let Some(previous_image_url) = locked_urls.get(&product_id).cloned() else {
            problems.push(format!(
                "{} / {}: no matching imported product",
                row.item_code, row.uom
            ));
            continue;
        };
        products_matched += 1;

        if previous_image_url == row.image_url {
            products_unchanged += 1;
        } else {
            products_updated += 1;
            locked_urls.insert(product_id, row.image_url.clone());
            sqlx::query("UPDATE products SET image_url = $1 WHERE id = $2")
                .bind(&row.image_url)
                .bind(product_id)
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                r#"
                INSERT INTO product_image_history (
                    product_id, previous_image_url, new_image_url, source_owner,
                    source_page_url, rights_status, match_confidence, changed_by
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                "#,
            )
            .bind(product_id)
            .bind(&previous_image_url)
            .bind(&row.image_url)
            .bind(&row.source_owner)
            .bind(&row.source_page_url)
            .bind(&row.rights_status)
            .bind(&row.match_confidence)
            .bind(changed_by)
            .execute(&mut *tx)
            .await?;
        }

        sqlx::query(
            r#"
            INSERT INTO product_image_metadata (
                product_id, source_owner, source_page_url, rights_status,
                match_confidence, review_status, updated_by, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, 'approved', $6, now())
            ON CONFLICT (product_id) DO UPDATE SET
                source_owner = EXCLUDED.source_owner,
                source_page_url = EXCLUDED.source_page_url,
                rights_status = EXCLUDED.rights_status,
                match_confidence = EXCLUDED.match_confidence,
                review_status = 'approved',
                updated_by = EXCLUDED.updated_by,
                updated_at = now()
            "#,
        )
        .bind(product_id)
        .bind(&row.source_owner)
        .bind(&row.source_page_url)
        .bind(&row.rights_status)
        .bind(&row.match_confidence)
        .bind(changed_by)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    problems.truncate(100);

    Ok(ProductImageImportReport {
        dry_run,
        rows_read,
        rows_pending,
        approved_rows: approved_count,
        products_matched,
        products_updated,
        products_unchanged,
        problems,
    })
}

#[cfg(test)]
mod tests {
    use super::parse_product_image_manifest;

    const HEADER: &str = "item_code,uom,image_url,source_owner,rights_status,match_confidence,review_status,candidate_page_url\n";

    #[test]
    fn pending_rows_are_ignored_without_becoming_errors() {
        let csv = format!("{HEADER}ABC,UNIT,,Bosch,pending,,pending,https://example.com/product\n");
        let (approved, pending, problems) = parse_product_image_manifest(&csv).unwrap();
        assert!(approved.is_empty());
        assert_eq!(pending, 1);
        assert!(problems.is_empty());
    }

    #[test]
    fn approved_rows_require_rights_confidence_and_first_party_path() {
        let csv = format!(
            "{HEADER}ABC,UNIT,/product-images/abc.webp,Bosch,manufacturer-approved,A,approved,https://bosch.example/abc\n"
        );
        let (approved, pending, problems) = parse_product_image_manifest(&csv).unwrap();
        assert_eq!(approved.len(), 1);
        assert_eq!(pending, 0);
        assert!(problems.is_empty());

        let external = format!(
            "{HEADER}ABC,UNIT,https://marketplace.example/abc.jpg,Unknown,owned,A,approved,\n"
        );
        let (approved, _, problems) = parse_product_image_manifest(&external).unwrap();
        assert!(approved.is_empty());
        assert_eq!(problems.len(), 1);
    }

    #[test]
    fn duplicate_approved_source_keys_are_rejected() {
        let csv = format!(
            "{HEADER}ABC,UNIT,/product-images/a.webp,Ekoway,owned,A,approved,\nABC,UNIT,/product-images/b.webp,Ekoway,owned,A,approved,\n"
        );
        let (approved, _, problems) = parse_product_image_manifest(&csv).unwrap();
        assert_eq!(approved.len(), 1);
        assert_eq!(problems.len(), 1);
    }
}
