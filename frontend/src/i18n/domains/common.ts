import type { TranslationEntry } from "../types";

export const commonTranslations = {
  /* ---- navigation & shared controls ---- */
  "nav.language": { en: "Language", bm: "Bahasa", zh: "语言" },
  "shop.filter.any": { en: "Any", bm: "Sebarang", zh: "不限" },
  "shop.cart.added": {
    en: "Added {n} × {product} to cart",
    bm: "Ditambah {n} × {product} ke troli",
    zh: "已将 {n} × {product} 加入购物车"
  },
  "shop.cart.addedTitle": {
    en: "Added to cart",
    bm: "Ditambah ke troli",
    zh: "已加入购物车"
  },
  "shop.cart.maxStockTitle": {
    en: "Stock limit reached",
    bm: "Had stok dicapai",
    zh: "已达库存上限"
  },
  "shop.cart.maxStock": {
    en: "Maximum available stock reached for {product}",
    bm: "Had stok maksimum dicapai untuk {product}",
    zh: "{product} 已达可用库存上限"
  },
  "shop.cart.inCart": {
    en: "{n} in cart",
    bm: "{n} dalam troli",
    zh: "购物车中已有 {n} 件"
  },
  "shop.cart.dec": {
    en: "Decrease quantity",
    bm: "Kurangkan kuantiti",
    zh: "减少数量"
  },
  "shop.cart.inc": {
    en: "Increase quantity",
    bm: "Tambah kuantiti",
    zh: "增加数量"
  },
  "shop.cartd.openAction": {
    en: "Open cart",
    bm: "Buka troli",
    zh: "打开购物车"
  },
  "shop.offers.stripLabel": {
    en: "Storefront deals",
    bm: "Tawaran kedai",
    zh: "门店优惠"
  },
  "shop.offers.heading": {
    en: "Available offers",
    bm: "Tawaran tersedia",
    zh: "当前优惠"
  },
  "shop.offers.note": {
    en: "Apply deals straight to your cart",
    bm: "Gunakan tawaran terus ke troli anda",
    zh: "点击即可直接应用到购物车"
  },
  "shop.offers.grabPromo": {
    en: "Apply offer",
    bm: "Guna tawaran",
    zh: "使用优惠"
  },
  "shop.offers.applyVoucher": {
    en: "Use code",
    bm: "Guna kod",
    zh: "使用优惠码"
  },
  "shop.offers.applied": {
    en: "Applied",
    bm: "Digunakan",
    zh: "已应用"
  },
  "shop.offers.apply": {
    en: "Apply",
    bm: "Guna",
    zh: "使用"
  },
  "shop.reviews.signInToReview": {
    en: "Sign in to review",
    bm: "Log masuk untuk ulas",
    zh: "登录后评价"
  },
  "shop.paymentReturn.title": {
    en: "Payment verification in progress",
    bm: "Pengesahan pembayaran sedang berjalan",
    zh: "正在核实付款状态"
  },
  "shop.paymentReturn.messageOrder": {
    en: "Order #{id} has returned from the payment page. We are confirming it with the payment provider; the browser return itself does not mark it paid.",
    bm: "Pesanan #{id} telah kembali daripada halaman pembayaran. Kami sedang mengesahkannya dengan penyedia pembayaran; pulangan pelayar sahaja belum menandakannya dibayar.",
    zh: "订单 #{id} 已从支付页面返回。我们正在向支付服务商确认；仅返回页面尚不代表付款已完成。"
  },
  "shop.paymentReturn.messageGeneric": {
    en: "We are securely confirming your payment. The browser return itself does not mark an order paid.",
    bm: "Kami sedang mengesahkan pembayaran anda secara selamat. Pulangan pelayar sahaja belum menandakan pesanan dibayar.",
    zh: "我们正在安全确认您的付款。仅返回页面尚不代表订单已付款。"
  },
  "shop.paymentReturn.viewOrders": {
    en: "View orders",
    bm: "Lihat pesanan",
    zh: "查看订单"
  },
  "turnstile.error": {
    en: "Security verification could not load. Please retry before submitting.",
    bm: "Pengesahan keselamatan gagal dimuatkan. Sila cuba semula sebelum menghantar.",
    zh: "安全验证未能加载，请重试后再提交。"
  },
  "turnstile.retry": {
    en: "Retry verification",
    bm: "Cuba semula pengesahan",
    zh: "重试验证"
  }
} as const satisfies Record<string, TranslationEntry>;
