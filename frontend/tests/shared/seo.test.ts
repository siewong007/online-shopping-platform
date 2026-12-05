import { describe, expect, test } from "bun:test";

import { buildProductJsonLd, serializeJsonLd } from "../../src/shared/seo";
import type { Product } from "../../src/types";

function makeProduct(overrides: Partial<Product> = {}): Product {
  return {
    id: 42,
    name: "Heavy Duty Hammer",
    category_slug: "hand-tools",
    price_cents: 4590,
    badge: "Bestseller",
    description: "Drop-forged claw hammer",
    tone: "slate",
    featured: true,
    stock_quantity: 12,
    low_stock_threshold: 2,
    image_url: "https://cdn.ekowayhardware.com/hammer.jpg",
    avg_rating: 4.8,
    review_count: 5,
    ...overrides
  };
}

describe("JSON-LD helpers", () => {
  test("serializeJsonLd escapes script-breaking characters and unicode line separators", () => {
    const serialized = serializeJsonLd({
      name: '</script><script>alert("xss")</script>',
      note: "A & B \u2028 line \u2029 para"
    });
    expect(serialized).not.toContain("</script>");
    expect(serialized).not.toContain("<");
    expect(serialized).not.toContain(">");
    expect(serialized).not.toContain("&");
    expect(serialized).toContain("\\u003c/script\\u003e");
    expect(serialized).toContain("\\u0026");
    expect(serialized).toContain("\\u2028");
    expect(serialized).toContain("\\u2029");
  });

  test("buildProductJsonLd omits public price and image by default (fail-closed)", () => {
    const result = buildProductJsonLd({
      product: makeProduct({ image_url: "/images/hammer.webp" }),
      categoryName: "Hand Tools"
    });
    const graph = result["@graph"] as Record<string, unknown>[];
    const productEntity = graph[1];
    const offers = productEntity.offers as Record<string, unknown>;
    expect(productEntity.image).toBeUndefined();
    expect(offers.price).toBeUndefined();
    expect(offers.priceCurrency).toBeUndefined();
  });

  test("buildProductJsonLd rejects unsafe image_url schemes safely without throwing", () => {
    const invalidUrlResult = buildProductJsonLd({
      product: makeProduct({ image_url: "javascript:alert(1)" }),
      categoryName: "Hand Tools",
      includeImages: true,
      includePrice: true
    });
    const malformedResult = buildProductJsonLd({
      product: makeProduct({ image_url: "http://[::1" }),
      categoryName: "Hand Tools",
      includeImages: true,
      includePrice: true
    });
    const graphInvalid = invalidUrlResult["@graph"] as Record<string, unknown>[];
    const graphMalformed = malformedResult["@graph"] as Record<string, unknown>[];
    expect(graphInvalid[1].image).toBeUndefined();
    expect(graphMalformed[1].image).toBeUndefined();
  });

  test("buildProductJsonLd retains valid https product image URLs when opted in", () => {
    const result = buildProductJsonLd({
      product: makeProduct({ image_url: "/images/hammer.webp" }),
      categoryName: "Hand Tools",
      includeImages: true,
      includePrice: true
    });
    const graph = result["@graph"] as Record<string, unknown>[];
    const offers = graph[1].offers as Record<string, unknown>;
    expect(graph[1].image).toEqual(["https://ekowayhardware.com/images/hammer.webp"]);
    expect(offers.price).toBe("45.90");
    expect(offers.priceCurrency).toBe("MYR");
  });
});
