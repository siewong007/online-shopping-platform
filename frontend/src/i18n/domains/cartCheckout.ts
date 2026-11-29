import type { TranslationEntry } from "../types";

export const cartCheckoutTranslations = {
  /* ---- shop: cart and checkout ---- */
  "shop.checkout.promotion": { en: "Promotion", bm: "Promosi", zh: "促销" },
  "shop.checkout.voucherCode": { en: "Voucher code", bm: "Kod baucar", zh: "优惠码" },
  "shop.checkout.fullName": { en: "Full name", bm: "Nama penuh", zh: "姓名" },
  "shop.checkout.email": { en: "Email", bm: "E-mel", zh: "电子邮件" },
  "shop.checkout.fulfillment": { en: "Fulfillment", bm: "Cara terima", zh: "取货方式" },
  "shop.checkout.pickup": { en: "Pickup", bm: "Ambil sendiri", zh: "到店自取" },
  "shop.checkout.delivery": { en: "Delivery", bm: "Penghantaran", zh: "送货" },
  "shop.checkout.deliveryNote": {
    en: "Delivery is available across Sarawak.",
    bm: "Penghantaran tersedia di seluruh Sarawak.",
    zh: "砂拉越全境提供送货服务。"
  },
  "shop.checkout.recipientName": { en: "Recipient name", bm: "Nama penerima", zh: "收件人姓名" },
  "shop.checkout.phone": { en: "Phone", bm: "Telefon", zh: "联系电话" },
  "shop.checkout.address1": { en: "Address line 1", bm: "Alamat baris 1", zh: "地址第一行" },
  "shop.checkout.address2": {
    en: "Address line 2 (optional)",
    bm: "Alamat baris 2 (pilihan)",
    zh: "地址第二行（选填）"
  },
  "shop.checkout.city": { en: "City", bm: "Bandar", zh: "城市" },
  "shop.checkout.state": { en: "State", bm: "Negeri", zh: "州属" },
  "shop.checkout.postalCode": { en: "Postal code", bm: "Poskod", zh: "邮编" },
  "shop.checkout.deliveryService": {
    en: "Delivery service",
    bm: "Perkhidmatan penghantaran",
    zh: "配送方式"
  },

  /* ---- cart drawer & checkout ---- */
  "shop.cartd.dialogLabel": { en: "Shopping cart", bm: "Troli beli-belah", zh: "购物车" },
  "shop.cartd.closeAria": { en: "Close cart", bm: "Tutup troli", zh: "关闭购物车" },
  "shop.cartd.checkoutTitle": { en: "Checkout", bm: "Daftar keluar", zh: "结账" },
  "shop.cartd.securePayment": { en: "Secure payment", bm: "Pembayaran selamat", zh: "安全支付" },
  "shop.cartd.redirectingTitle": {
    en: "Opening payment page…",
    bm: "Membuka halaman pembayaran…",
    zh: "正在打开付款页面…"
  },
  "shop.cartd.redirectingBody": {
    en: "Please complete your payment on the provider page. Do not close this tab until redirection finishes.",
    bm: "Sila lengkapkan pembayaran anda di halaman penyedia. Jangan tutup tab ini sehingga ubah hala selesai.",
    zh: "请在支付页面完成付款，跳转完成前请勿关闭此标签页。"
  },
  "shop.cartd.browseProducts": { en: "Browse products", bm: "Layari produk", zh: "浏览商品" },
  "shop.cartd.each": { en: "{price} each", bm: "{price} setiap satu", zh: "每件 {price}" },
  "shop.cartd.stockLimit": {
    en: "Max {n} in stock",
    bm: "Maksimum {n} dalam stok",
    zh: "库存上限 {n} 件"
  },
  "shop.cartd.dealsVouchers": {
    en: "Deals & vouchers",
    bm: "Tawaran & baucar",
    zh: "优惠与优惠券"
  },
  "shop.cartd.noPromotion": {
    en: "No promotion selected",
    bm: "Tiada promosi dipilih",
    zh: "未选择促销"
  },
  "shop.cartd.removePromotion": { en: "Clear", bm: "Kosongkan", zh: "清除" },
  "shop.cartd.voucherPlaceholder": {
    en: "Enter voucher code",
    bm: "Masukkan kod baucar",
    zh: "输入优惠码"
  },
  "shop.cartd.applyVoucher": { en: "Apply", bm: "Guna", zh: "应用" },
  "shop.cartd.removeVoucher": { en: "Remove", bm: "Buang", zh: "移除" },
  "shop.cartd.publicVouchers": {
    en: "Available vouchers",
    bm: "Baucar tersedia",
    zh: "可用优惠券"
  },
  "shop.cartd.updatingTotal": {
    en: "Updating checkout total…",
    bm: "Mengemas kini jumlah…",
    zh: "正在更新总额…"
  },
  "shop.cartd.proceedCheckout": {
    en: "Proceed to Checkout",
    bm: "Teruskan ke Pembayaran",
    zh: "去结账"
  },
  "shop.cartd.pickupStoreNote": {
    en: "Free collection at Lorong Salim 17, Sibu.",
    bm: "Ambilan percuma di Lorong Salim 17, Sibu.",
    zh: "免费到诗巫 Lorong Salim 17 门市自取。"
  },
  "shop.cartd.addressHint": {
    en: "Complete recipient and Sarawak delivery address to calculate shipping options.",
    bm: "Lengkapkan maklumat penerima dan alamat di Sarawak untuk mengira pilihan penghantaran.",
    zh: "请填写完整收件人及砂拉越收货地址以计算运费选项。"
  },
  "shop.cartd.retryQuote": { en: "Retry quote", bm: "Cuba kira semula", zh: "重新报价" },
  "shop.cartd.daysEstimate": {
    en: "{min}-{max} days",
    bm: "{min}-{max} hari",
    zh: "{min}-{max} 天"
  },
  "shop.cartd.backToCart": { en: "Back to cart", bm: "Kembali ke troli", zh: "返回购物车" },
  "shop.cartd.placingOrder": {
    en: "Placing order…",
    bm: "Memproses pesanan…",
    zh: "正在提交订单…"
  },
  "shop.cartd.placeOrder": { en: "Place Order", bm: "Buat Pesanan", zh: "提交订单" },
  "shop.cartd.discount": { en: "Discount", bm: "Diskaun", zh: "折扣" },
  "shop.cartd.tax": { en: "Tax", bm: "Cukai", zh: "税费" },
  "shop.cartd.shipping": { en: "Shipping", bm: "Penghantaran", zh: "运费" },
  "shop.cartd.total": { en: "Total", bm: "Jumlah", zh: "总计" },
  "shop.cartd.orderItems": {
    en: "Order items ({n})",
    bm: "Item pesanan ({n})",
    zh: "订单商品 ({n})"
  }
} as const satisfies Record<string, TranslationEntry>;
