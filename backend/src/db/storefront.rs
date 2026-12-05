use crate::models::*;
use anyhow::Result;
use sqlx::PgPool;

const DEFAULT_PAGE_SIZE: i64 = 60;
const MAX_PAGE_SIZE: i64 = 120;

/// Filters shared by the product page query, its matching COUNT, and the per-department
/// counts, so the three can never drift apart and report totals that disagree.
///
/// `include_category` is false when building the department facet: the counts have to show
/// how many products each *other* department holds under the current search and price
/// filters, which they could not do if the selected department were also applied.
fn push_product_filters<'a>(
    builder: &mut sqlx::QueryBuilder<'a, sqlx::Postgres>,
    query: &'a StorefrontQuery,
    include_category: bool,
) {
    if query.in_stock_only.unwrap_or(true) {
        builder.push(" AND stock_quantity > 0");
    }

    if query.on_sale_only.unwrap_or(false) {
        builder.push(" AND badge ILIKE '%sale%'");
    }

    if let Some(text) = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        let bounded: String = text.chars().take(200).collect();
        let escaped = bounded
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let pattern = format!("%{escaped}%");
        builder.push(" AND (name ILIKE ");
        builder.push_bind(pattern.clone());
        builder.push(" ESCAPE '\\' OR description ILIKE ");
        builder.push_bind(pattern.clone());
        builder.push(" ESCAPE '\\' OR badge ILIKE ");
        builder.push_bind(pattern);
        builder.push(" ESCAPE '\\')");
    }

    if include_category {
        let categories_list: Vec<String> = query
            .categories
            .as_deref()
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|slug| !slug.is_empty() && *slug != "all")
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();

        if !categories_list.is_empty() {
            builder.push(" AND category_slug = ANY(");
            builder.push_bind(categories_list);
            builder.push(")");
        } else if let Some(category) = query
            .category
            .as_deref()
            .map(str::trim)
            .filter(|category| !category.is_empty() && *category != "all")
        {
            builder.push(" AND category_slug = ");
            builder.push_bind(category.to_string());
        }
    }

    if let Some(min_price_cents) = query.min_price_cents {
        builder.push(" AND price_cents >= ");
        builder.push_bind(min_price_cents);
    }

    if let Some(max_price_cents) = query.max_price_cents {
        builder.push(" AND price_cents <= ");
        builder.push_bind(max_price_cents);
    }
}

fn has_category_filter(query: &StorefrontQuery) -> bool {
    let has_categories = query.categories.as_deref().is_some_and(|raw| {
        raw.split(',')
            .map(str::trim)
            .any(|slug| !slug.is_empty() && slug != "all")
    });
    if has_categories {
        return true;
    }

    query
        .category
        .as_deref()
        .map(str::trim)
        .is_some_and(|category| !category.is_empty() && category != "all")
}

pub async fn fetch_storefront(pool: &PgPool, query: &StorefrontQuery) -> Result<StorefrontPayload> {
    let in_stock_only = query.in_stock_only.unwrap_or(true);
    let categories_fut = async {
        sqlx::query_as::<_, Category>(
            r#"
            SELECT slug, name, teaser
            FROM categories
            WHERE slug = 'all'
               OR EXISTS (
                   SELECT 1
                   FROM products
                   WHERE products.category_slug = categories.slug
                     AND products.featured = TRUE
                     AND ($1 = FALSE OR products.stock_quantity > 0)
               )
            ORDER BY sort_order, name, slug
            "#,
        )
        .bind(in_stock_only)
        .fetch_all(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    // The catalogue is large enough that returning every match would ship megabytes of JSON
    // on each keystroke-debounced refetch, and render thousands of cards. Page it, and report
    // the full match count so the storefront can say "60 of 7,771".
    let limit = query
        .limit
        .unwrap_or(DEFAULT_PAGE_SIZE)
        .clamp(1, MAX_PAGE_SIZE);
    let offset = query.offset.unwrap_or(0).clamp(0, 10_000);
    let category_filtered = has_category_filter(query);

    let total_products_fut = async {
        if !category_filtered {
            return Ok::<Option<i64>, anyhow::Error>(None);
        }
        let mut count_builder =
            sqlx::QueryBuilder::new("SELECT COUNT(*) FROM products WHERE featured = true");
        push_product_filters(&mut count_builder, query, true);
        let count: i64 = count_builder.build_query_scalar().fetch_one(pool).await?;
        Ok(Some(count))
    };

    // Department facet: how many products each department holds under every filter except
    // the department itself, so a shopper can see where else their search has results.
    let category_counts_fut = async {
        let mut facet_builder = sqlx::QueryBuilder::new(
            "SELECT category_slug, COUNT(*)::bigint FROM products WHERE featured = true",
        );
        push_product_filters(&mut facet_builder, query, false);
        facet_builder.push(" GROUP BY category_slug");
        facet_builder
            .build_query_as::<CategoryCount>()
            .fetch_all(pool)
            .await
            .map_err(anyhow::Error::from)
    };

    let products_fut = async {
        // Paginate matching products first so review statistics are only aggregated for the <=120
        // rows on the requested page rather than the entire `product_reviews` table.
        let mut builder = sqlx::QueryBuilder::new(
            "WITH paged AS ( \
                SELECT id, name, category_slug, price_cents, badge, description, tone, \
                       featured, stock_quantity, low_stock_threshold, image_url, sort_order \
                FROM products \
                WHERE featured = true",
        );

        push_product_filters(&mut builder, query, true);

        // Every branch ends with products.id. Imported products all share sort_order = 0, and
        // prices and names repeat freely, so without a unique tiebreaker LIMIT/OFFSET ordering
        // is undefined: page 2 can repeat rows from page 1 and other rows never appear at all.
        let (inner_order, outer_order) = match query.sort.as_deref() {
            Some("price_asc") => (
                " ORDER BY price_cents ASC, id ASC",
                " ORDER BY paged.price_cents ASC, paged.id ASC",
            ),
            Some("price_desc") => (
                " ORDER BY price_cents DESC, id ASC",
                " ORDER BY paged.price_cents DESC, paged.id ASC",
            ),
            Some("name") => (
                " ORDER BY name ASC, id ASC",
                " ORDER BY paged.name ASC, paged.id ASC",
            ),
            _ => (
                " ORDER BY (image_url = '') ASC, sort_order, id ASC",
                " ORDER BY (paged.image_url = '') ASC, paged.sort_order, paged.id ASC",
            ),
        };
        builder.push(inner_order);

        builder.push(" LIMIT ");
        builder.push_bind(limit);
        builder.push(" OFFSET ");
        builder.push_bind(offset);
        builder.push(
            ") \
             SELECT paged.id, paged.name, paged.category_slug, paged.price_cents, paged.badge, \
                    paged.description, paged.tone, paged.featured, paged.stock_quantity, \
                    paged.low_stock_threshold, paged.image_url, \
                    review_stats.avg_rating, COALESCE(review_stats.review_count, 0) AS review_count \
             FROM paged \
             LEFT JOIN LATERAL ( \
                 SELECT AVG(rating)::float8 AS avg_rating, COUNT(*)::bigint AS review_count \
                 FROM product_reviews \
                 WHERE product_id = paged.id \
             ) review_stats ON TRUE",
        );
        builder.push(outer_order);

        builder
            .build_query_as::<Product>()
            .fetch_all(pool)
            .await
            .map_err(anyhow::Error::from)
    };

    let promotions_fut = async {
        sqlx::query_as::<_, Promotion>(
            r#"
            SELECT label, title, description
            FROM promotions
            WHERE is_active = TRUE
              AND (starts_at IS NULL OR starts_at <= now())
              AND (ends_at IS NULL OR ends_at >= now())
              AND (max_redemptions IS NULL OR redemption_count < max_redemptions)
            ORDER BY sort_order
            "#,
        )
        .fetch_all(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    let services_fut = async {
        sqlx::query_as::<_, ServiceItem>(
            r#"
            SELECT name, description
            FROM services
            ORDER BY sort_order
            "#,
        )
        .fetch_all(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    let pro_stats_fut = async {
        sqlx::query_as::<_, ProStat>(
            r#"
            SELECT label, value
            FROM pro_stats
            ORDER BY sort_order
            "#,
        )
        .fetch_all(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    let (
        categories,
        total_products_opt,
        category_counts,
        products,
        promotions,
        services,
        pro_stats,
    ) = tokio::try_join!(
        categories_fut,
        total_products_fut,
        category_counts_fut,
        products_fut,
        promotions_fut,
        services_fut,
        pro_stats_fut,
    )?;

    let total_products =
        total_products_opt.unwrap_or_else(|| category_counts.iter().map(|entry| entry.count).sum());

    Ok(StorefrontPayload {
        categories,
        products,
        total_products,
        category_counts,
        promotions,
        services,
        pro_stats,
    })
}

/// Ids of every product the storefront currently publishes — the same visibility rule the
/// catalogue grid applies (featured and in stock), so crawlers only see live product pages.
pub async fn fetch_published_product_ids(pool: &PgPool) -> Result<Vec<i32>> {
    let ids = sqlx::query_scalar::<_, i32>(
        r#"
        SELECT id
        FROM products
        WHERE featured = TRUE AND stock_quantity > 0
        ORDER BY id
        "#,
    )
    .fetch_all(pool)
    .await?;

    Ok(ids)
}
