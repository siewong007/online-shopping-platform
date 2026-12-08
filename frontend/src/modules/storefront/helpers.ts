import type { Lang, TranslationKey } from "@/i18n/translations";
import type { CheckoutQuote } from "../orders/types";
import type { CartItem, FulfillmentMethod, Product, ShippingAddressInput } from "@/types";

export const CART_STORAGE_KEY = "depot-cart";
export const DELIVERY_CHECKOUT_ENABLED = import.meta.env.VITE_ENABLE_DELIVERY === "true";
export const PURCHASE_ENABLED = import.meta.env.VITE_ENABLE_PURCHASE === "true";
export const PUBLIC_PRICES_ENABLED = import.meta.env.VITE_SHOW_PUBLIC_PRICES === "true";
export const PRODUCT_IMAGES_ENABLED = import.meta.env.VITE_SHOW_PRODUCT_IMAGES === "true";
export const PREVIEW_NOTICE_ENABLED = import.meta.env.VITE_HIDE_PREVIEW_NOTICE !== "true";
export const CARD_PAY_ENABLED = import.meta.env.VITE_ENABLE_CARD_PAY === "true";
export const WA_COUNTER = "https://wa.me/60174056993";

export function isSafePaymentRedirectUrl(rawUrl: string): boolean {
  try {
    const parsed = new URL(rawUrl.trim());
    if (parsed.protocol === "https:") {
      return true;
    }
    return (
      Boolean(import.meta.env?.DEV) &&
      parsed.protocol === "http:" &&
      (parsed.hostname === "localhost" || parsed.hostname === "127.0.0.1")
    );
  } catch {
    return false;
  }
}

export function askPriceHref(productName: string): string {
  return `${WA_COUNTER}?text=${encodeURIComponent(
    `Hi Ekoway, I want to confirm today's price and stock for ${productName}.`
  )}`;
}

export function pickupWhatsAppHref(
  cart: CartItem[],
  customerName: string,
  customerPhone: string,
  customerEmail: string,
  options?: {
    quote?: CheckoutQuote | null;
    fulfillmentMethod?: FulfillmentMethod;
    shippingAddress?: ShippingAddressInput;
  }
): string {
  const lines = cart.map(
    (item) =>
      `- ${item.quantity} x ${item.product.name} (${formatWorklistPrice(item.product.price_cents)} each)`
  );
  const rawSubtotal = cart.reduce((sum, item) => sum + item.product.price_cents * item.quantity, 0);
  const quote = options?.quote ?? null;
  const isDelivery = options?.fulfillmentMethod === "delivery";
  const address = options?.shippingAddress;
  const formattedAddress =
    isDelivery && address
      ? [
          address.recipient_name,
          address.phone,
          address.address_line1,
          address.address_line2,
          [address.postal_code, address.city, address.state].filter(Boolean).join(" ")
        ]
          .filter((part) => part && part.trim().length > 0)
          .join(", ")
      : "";
  const total = quote ? quote.total_cents : rawSubtotal;
  const message = [
    isDelivery ? "Hi Ekoway, delivery order:" : "Hi Ekoway, pickup order (Salim):",
    ...lines,
    quote && quote.discount_cents > 0
      ? `Discount: -${formatWorklistPrice(quote.discount_cents)}`
      : "",
    quote && quote.shipping_cents > 0
      ? `Shipping: ${formatWorklistPrice(quote.shipping_cents)}`
      : "",
    `Total ${formatWorklistPrice(total)}`,
    `Name: ${customerName}`,
    `Phone: ${customerPhone}`,
    customerEmail ? `Email: ${customerEmail}` : "",
    isDelivery
      ? formattedAddress
        ? `Delivery address: ${formattedAddress}`
        : "Please arrange delivery."
      : "I will collect at Lorong Salim 17."
  ]
    .filter(Boolean)
    .join("\n");
  return `${WA_COUNTER}?text=${encodeURIComponent(message)}`;
}

export function reconcileCartStock(cart: CartItem[], products: Product[]): CartItem[] {
  const productsById = new Map(products.map((product) => [product.id, product]));
  let changed = false;

  const nextCart = cart.flatMap((item) => {
    const currentProduct = productsById.get(item.product.id);
    if (!currentProduct) return [item];

    const stockLimit = Math.max(0, Math.floor(currentProduct.stock_quantity));
    if (stockLimit === 0) {
      changed = true;
      return [];
    }

    const nextQuantity = Math.min(item.quantity, stockLimit);
    const productChanged =
      item.product.name !== currentProduct.name ||
      item.product.price_cents !== currentProduct.price_cents ||
      item.product.badge !== currentProduct.badge ||
      item.product.image_url !== currentProduct.image_url ||
      item.product.stock_quantity !== currentProduct.stock_quantity ||
      item.product.low_stock_threshold !== currentProduct.low_stock_threshold;

    if (!productChanged && nextQuantity === item.quantity) return [item];

    changed = true;
    return [
      {
        ...item,
        product: {
          ...item.product,
          name: currentProduct.name,
          price_cents: currentProduct.price_cents,
          badge: currentProduct.badge,
          image_url: currentProduct.image_url,
          stock_quantity: currentProduct.stock_quantity,
          low_stock_threshold: currentProduct.low_stock_threshold
        },
        quantity: nextQuantity
      }
    ];
  });

  return changed ? nextCart : cart;
}

export function priceInputToCents(value: string): number | null {
  if (value === "") {
    return null;
  }

  const parsed = Number(value);
  return Number.isFinite(parsed) && parsed >= 0 ? Math.round(parsed * 100) : null;
}

const WORKLIST_PRICE_FORMATTER = new Intl.NumberFormat("en-MY", {
  style: "currency",
  currency: "MYR",
  minimumFractionDigits: 2,
  maximumFractionDigits: 2
});

export function formatWorklistPrice(priceCents: number): string {
  return WORKLIST_PRICE_FORMATTER.format(priceCents / 100).replace(/\u00a0/g, " ");
}

export const seasonalTags = [
  "Hardware Supplies",
  "Fast Counter Service",
  "This Month's Picks",
  "Power Tools",
  "Nippon Paint",
  "Building Materials",
  "Bathroom Fittings",
  "Home Appliances"
];

export const quickServiceCalls: { key: TranslationKey; detail: TranslationKey }[] = [
  { key: "shop.svc.1.k", detail: "shop.svc.1.v" },
  { key: "shop.svc.2.k", detail: "shop.svc.2.v" },
  { key: "shop.svc.3.k", detail: "shop.svc.3.v" }
];

export const PRICE_PRESETS: { minCents: number; maxCents: number | null }[] = [
  { minCents: 0, maxCents: 5000 },
  { minCents: 5000, maxCents: 15000 },
  { minCents: 15000, maxCents: 50000 },
  { minCents: 50000, maxCents: null }
];

export function productStockState(product: Product): "in" | "low" | "out" {
  if (product.stock_quantity <= 0) return "out";
  if (product.stock_quantity <= product.low_stock_threshold) return "low";
  return "in";
}

export const GENERIC_PLACEHOLDER_IMAGE_HOSTS = [
  "dummyimage.com",
  "lorempixel.com",
  "loremflickr.com",
  "picsum.photos",
  "placehold.co",
  "placehold.it",
  "placeholder.com",
  "via.placeholder.com"
];

export function isGenericPlaceholderImage(imageUrl: string): boolean {
  const trimmedUrl = imageUrl.trim();
  if (!trimmedUrl) return true;

  try {
    const hostname = new URL(trimmedUrl, window.location.origin).hostname.toLowerCase();
    return GENERIC_PLACEHOLDER_IMAGE_HOSTS.some(
      (placeholderHost) => hostname === placeholderHost || hostname.endsWith(`.${placeholderHost}`)
    );
  } catch {
    return false;
  }
}

const CATEGORY_LABEL_BY_SLUG: Record<string, Record<Lang, string>> = {
  all: { en: "All departments", bm: "Semua bahagian", zh: "全部分类" },
  "power-tools": { en: "Power Tools", bm: "Alatan Kuasa", zh: "电动工具" },
  tools: { en: "Power Tools", bm: "Alatan Kuasa", zh: "电动工具" },
  paint: { en: "Paint", bm: "Cat", zh: "油漆" },
  paints: { en: "Paint", bm: "Cat", zh: "油漆" },
  "building-materials": { en: "Building Materials", bm: "Bahan Binaan", zh: "建筑材料" },
  lumber: { en: "Building Materials", bm: "Bahan Binaan", zh: "建筑材料" },
  bathroom: { en: "Bathroom Accessories", bm: "Barangan Bilik Air", zh: "浴室配件" },
  "bathroom-accessories": { en: "Bathroom Accessories", bm: "Barangan Bilik Air", zh: "浴室配件" },
  plumbing: { en: "Plumbing & Pumps", bm: "Paip & Pam", zh: "卫浴与水泵" },
  "plumbing-pumps": { en: "Plumbing & Pumps", bm: "Paip & Pam", zh: "卫浴与水泵" },
  "roofing-rain": { en: "Roofing & Rain", bm: "Bumbung & Saliran", zh: "屋顶与防水" },
  kitchen: { en: "Kitchen Accessories", bm: "Barangan Dapur", zh: "厨房用品" },
  "kitchen-accessories": { en: "Kitchen Accessories", bm: "Barangan Dapur", zh: "厨房用品" },
  electrical: { en: "Electrical Appliances", bm: "Barangan Elektrik", zh: "电器" },
  appliances: { en: "Electrical Appliances", bm: "Barangan Elektrik", zh: "电器" },
  "electrical-appliances": { en: "Electrical Appliances", bm: "Barangan Elektrik", zh: "电器" }
};

export function localizeCategoryName(category: { slug: string; name: string }, lang: Lang): string {
  if (lang === "en") return category.name;
  const normalized = category.slug.trim().toLowerCase();
  return CATEGORY_LABEL_BY_SLUG[normalized]?.[lang] ?? category.name;
}
