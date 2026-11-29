import type { TranslationEntry } from "../types";

export const accountTranslations = {
  /* ---- account drawer ---- */
  "account.dialogLabel": { en: "My account", bm: "Akaun saya", zh: "我的账户" },
  "account.title": { en: "My Account", bm: "Akaun Saya", zh: "我的账户" },
  "account.close": { en: "Close account drawer", bm: "Tutup panel akaun", zh: "关闭账户面板" },
  "account.restoring": {
    en: "Checking your session…",
    bm: "Menyemak sesi anda…",
    zh: "正在验证您的登录状态…"
  },
  "account.signIn": { en: "Sign in", bm: "Log masuk", zh: "登录" },
  "account.register": { en: "Create account", bm: "Daftar akaun", zh: "注册账户" },
  "account.invalidCredentials": {
    en: "Invalid email or password.",
    bm: "E-mel atau kata laluan tidak sah.",
    zh: "邮箱或密码不正确。"
  },
  "account.sessionExpired": {
    en: "Your session expired. Sign in again to continue.",
    bm: "Sesi anda telah tamat. Log masuk semula untuk meneruskan.",
    zh: "您的登录状态已失效，请重新登录。"
  },
  "account.noMembershipTiers": {
    en: "Membership tiers are not configured right now.",
    bm: "Peringkat keahlian belum disediakan buat masa ini.",
    zh: "会员等级暂未配置。"
  },
  "account.email": { en: "Email", bm: "E-mel", zh: "电子邮箱" },
  "account.password": { en: "Password", bm: "Kata laluan", zh: "密码" },
  "account.passwordHint": {
    en: "Minimum 8 characters.",
    bm: "Sekurang-kurangnya 8 aksara.",
    zh: "至少 8 个字符。"
  },
  "account.displayName": { en: "Display name", bm: "Nama paparan", zh: "显示名称" },
  "account.displayNamePlaceholder": { en: "e.g. Wei Ming", bm: "cth. Ahmad", zh: "例如：伟明" },
  "account.showPassword": { en: "Show", bm: "Tunjuk", zh: "显示" },
  "account.hidePassword": { en: "Hide", bm: "Sembunyi", zh: "隐藏" },
  "account.signingIn": { en: "Signing in…", bm: "Sedang log masuk…", zh: "正在登录…" },
  "account.creatingAccount": {
    en: "Creating account…",
    bm: "Mencipta akaun…",
    zh: "正在创建账户…"
  },
  "account.createAccount": { en: "Create account", bm: "Daftar akaun", zh: "创建账户" },
  "account.signOut": { en: "Log out", bm: "Log keluar", zh: "退出登录" },
  "account.memberLabel": { en: "{tier} member", bm: "Ahli {tier}", zh: "{tier} 会员" },
  "account.pointsLabel": { en: "{n} pts", bm: "{n} mata", zh: "{n} 积分" },
  "account.nextTierLeft": {
    en: "{amount} more to reach {tier}",
    bm: "Tambah {amount} lagi untuk capai {tier}",
    zh: "再消费 {amount} 即可升级至 {tier}"
  },
  "account.topTierReached": {
    en: "Highest membership tier reached",
    bm: "Tahap keahlian tertinggi dicapai",
    zh: "已达到最高会员等级"
  },
  "account.stat.points": { en: "Points", bm: "Mata ganjaran", zh: "积分" },
  "account.stat.lifetime": { en: "Lifetime spend", bm: "Jumlah belanja", zh: "累计消费" },
  "account.stat.orders": { en: "Orders", bm: "Pesanan", zh: "订单数" },
  "account.stat.lastOrder": { en: "Last purchase", bm: "Pembelian terakhir", zh: "最近下单" },
  "account.tab.transactions": { en: "Orders", bm: "Pesanan", zh: "订单" },
  "account.tab.membership": { en: "Membership", bm: "Keahlian", zh: "会员" },
  "account.tab.benefits": { en: "Benefits", bm: "Manfaat", zh: "礼遇" },
  "account.tab.sessions": { en: "Sessions", bm: "Sesi", zh: "登录设备" },
  "account.loadingTransactions": {
    en: "Loading your orders…",
    bm: "Memuatkan pesanan anda…",
    zh: "正在加载订单…"
  },
  "account.errorTransactions": {
    en: "Unable to load your orders right now.",
    bm: "Tidak dapat memuatkan pesanan anda buat masa ini.",
    zh: "暂时无法加载您的订单。"
  },
  "account.noTransactions": {
    en: "No orders linked to this account yet.",
    bm: "Tiada pesanan dipautkan pada akaun ini lagi.",
    zh: "此账户暂无订单记录。"
  },
  "account.retry": { en: "Retry", bm: "Cuba semula", zh: "重试" },
  "account.orderNumber": { en: "Order #{id}", bm: "Pesanan #{id}", zh: "订单 #{id}" },
  "account.deliveryProgress": { en: "Fulfillment progress", bm: "Status pesanan", zh: "履约进度" },
  "account.paymentMethod": { en: "Payment", bm: "Pembayaran", zh: "付款方式" },
  "account.offerLabel": { en: "Offer", bm: "Tawaran", zh: "优惠" },
  "account.prevPage": { en: "Previous", bm: "Sebelumnya", zh: "上一页" },
  "account.nextPage": { en: "Next", bm: "Seterusnya", zh: "下一页" },
  "account.loadingMembership": {
    en: "Loading membership…",
    bm: "Memuatkan keahlian…",
    zh: "正在加载会员信息…"
  },
  "account.errorMembership": {
    en: "Unable to load membership details right now.",
    bm: "Tidak dapat memuatkan butiran keahlian buat masa ini.",
    zh: "暂时无法加载会员详情。"
  },
  "account.membershipTier": { en: "Current tier", bm: "Tahap semasa", zh: "当前等级" },
  "account.discountRate": { en: "Member discount", bm: "Diskaun ahli", zh: "会员折扣" },
  "account.tierSince": { en: "Tier updated", bm: "Dikemas kini", zh: "等级更新时间" },
  "account.tierProgress": { en: "Tier progress", bm: "Kemajuan tahap", zh: "升级进度" },
  "account.maxTierBadge": { en: "Top tier", bm: "Tahap tertinggi", zh: "最高等级" },
  "account.loadingBenefits": {
    en: "Loading benefits…",
    bm: "Memuatkan manfaat…",
    zh: "正在加载礼遇…"
  },
  "account.errorBenefits": {
    en: "Unable to load benefits right now.",
    bm: "Tidak dapat memuatkan manfaat buat masa ini.",
    zh: "暂时无法加载礼遇信息。"
  },
  "account.availableOffers": {
    en: "Available vouchers & promos",
    bm: "Baucar & promosi tersedia",
    zh: "可用优惠券与促销"
  },
  "account.noActiveOffers": {
    en: "No public vouchers are active right now.",
    bm: "Tiada baucar awam yang aktif buat masa ini.",
    zh: "目前没有可用的公开优惠券。"
  },
  "account.copyCode": { en: "Copy", bm: "Salin", zh: "复制" },
  "account.copiedCode": { en: "Copied", bm: "Disalin", zh: "已复制" },
  "account.copyFailed": {
    en: "Unable to copy automatically — copy code: {code}",
    bm: "Tidak dapat salin automatik — salin kod: {code}",
    zh: "无法自动复制，请手动复制优惠码：{code}"
  },
  "account.applyInCart": { en: "Use in cart", bm: "Guna di troli", zh: "用于购物车" },
  "account.lookupTab": { en: "Track order", bm: "Semak pesanan", zh: "查询订单" },
  "account.lookupOrderId": { en: "Order number", bm: "Nombor pesanan", zh: "订单号" },
  "account.lookupOrderPlaceholder": { en: "e.g. 1042", bm: "cth. 1042", zh: "例如 1042" },
  "account.lookupHint": {
    en: "Enter the email and order number from your checkout confirmation.",
    bm: "Masukkan e-mel dan nombor pesanan daripada pengesahan anda.",
    zh: "输入下单时使用的邮箱和订单号即可查询进度。"
  },
  "account.lookupSubmit": { en: "Find order", bm: "Cari pesanan", zh: "查找订单" },
  "account.lookupSearching": { en: "Searching…", bm: "Sedang mencari…", zh: "正在查询…" },
  "account.lookupEmpty": {
    en: "No matching orders were found for that email and order number.",
    bm: "Tiada pesanan sepadan ditemui untuk e-mel dan nombor pesanan tersebut.",
    zh: "未找到与该邮箱和订单号匹配的订单。"
  },
  "account.lookupCreateAccount": {
    en: "Save orders to an account",
    bm: "Simpan pesanan ke akaun",
    zh: "创建账户以保存订单"
  },
  "account.lookupInvalidOrderId": {
    en: "Enter a valid numeric order number.",
    bm: "Masukkan nombor pesanan berangka yang sah.",
    zh: "请输入有效的数字订单号。"
  },
  "account.forgotLink": {
    en: "Forgot password?",
    bm: "Lupa kata laluan?",
    zh: "忘记密码？"
  },
  "account.forgotTitle": {
    en: "Reset your password",
    bm: "Tetapkan semula kata laluan",
    zh: "重置密码"
  },
  "account.forgotBody": {
    en: "Enter your account email. If an account matches, we will send a 1-hour reset link.",
    bm: "Masukkan e-mel akaun anda. Jika sepadan, kami akan hantar pautan tetapan semula 1 jam.",
    zh: "输入您的账户邮箱；若邮箱已注册，我们将发送有效期为 1 小时的重置链接。"
  },
  "account.forgotSubmit": {
    en: "Send reset link",
    bm: "Hantar pautan",
    zh: "发送重置链接"
  },
  "account.forgotSending": { en: "Sending…", bm: "Menghantar…", zh: "发送中…" },
  "account.forgotSent": {
    en: "If an account exists for that email, a password reset link is on its way.",
    bm: "Jika akaun wujud untuk e-mel tersebut, pautan tetapan semula telah dihantar.",
    zh: "如果该邮箱已注册账户，重置密码链接将很快送达。"
  },
  "account.backToSignIn": {
    en: "Back to sign in",
    bm: "Kembali ke log masuk",
    zh: "返回登录"
  },
  "account.resetTitle": {
    en: "Choose a new password",
    bm: "Pilih kata laluan baharu",
    zh: "设置新密码"
  },
  "account.resetNewPassword": {
    en: "New password",
    bm: "Kata laluan baharu",
    zh: "新密码"
  },
  "account.resetConfirmPassword": {
    en: "Confirm new password",
    bm: "Sahkan kata laluan baharu",
    zh: "确认新密码"
  },
  "account.resetMismatch": {
    en: "Passwords do not match.",
    bm: "Kata laluan tidak sepadan.",
    zh: "两次输入的密码不一致。"
  },
  "account.resetSubmit": {
    en: "Update password",
    bm: "Kemas kini kata laluan",
    zh: "更新密码"
  },
  "account.resetSaving": { en: "Updating…", bm: "Mengemas kini…", zh: "正在更新…" },
  "account.resetSuccess": {
    en: "Your password has been updated and you are signed in.",
    bm: "Kata laluan anda telah dikemas kini dan anda telah log masuk.",
    zh: "密码已更新并已为您登录。"
  },
  "account.resetInvalidToken": {
    en: "This reset link is missing or has expired.",
    bm: "Pautan tetapan semula ini tiada atau telah tamat tempoh.",
    zh: "重置链接缺失或已过期。"
  },
  "account.tierLadder": { en: "Membership tiers", bm: "Tahap keahlian", zh: "会员等级阶梯" },
  "account.currentTierBadge": { en: "Current", bm: "Semasa", zh: "当前" },
  "account.minSpend": {
    en: "Min. spend {amount}",
    bm: "Belanja min. {amount}",
    zh: "最低消费 {amount}"
  },
  "account.discountPct": { en: "{pct}% off", bm: "Diskaun {pct}%", zh: "享 {pct}% 折扣" },
  "account.loadingSessions": {
    en: "Loading active sessions…",
    bm: "Memuatkan sesi aktif…",
    zh: "正在加载活跃设备…"
  },
  "account.errorSessions": {
    en: "Unable to load your sessions right now.",
    bm: "Tidak dapat memuatkan sesi anda buat masa ini.",
    zh: "暂时无法加载登录设备。"
  },
  "account.noSessions": {
    en: "No active sessions found.",
    bm: "Tiada sesi aktif ditemui.",
    zh: "未找到活跃会话。"
  },
  "account.sessionsHint": {
    en: "Signed-in browsers and devices for this account.",
    bm: "Pelayar dan peranti yang sedang log masuk untuk akaun ini.",
    zh: "当前登录此账户的浏览器和设备。"
  },
  "account.revokeOthers": {
    en: "Sign out other devices",
    bm: "Log keluar peranti lain",
    zh: "退出其他设备"
  },
  "account.revoking": { en: "Signing out…", bm: "Melog keluar…", zh: "正在退出…" },
  "account.confirmRevokeTitle": {
    en: "Sign out all other active sessions?",
    bm: "Log keluar semua sesi aktif yang lain?",
    zh: "确定退出所有其他活跃设备吗？"
  },
  "account.confirmRevokeAction": {
    en: "Confirm sign out",
    bm: "Sahkan log keluar",
    zh: "确认退出"
  },
  "account.cancel": { en: "Cancel", bm: "Batal", zh: "取消" },
  "account.currentDevice": { en: "This device", bm: "Peranti ini", zh: "当前设备" },
  "account.lastSeen": { en: "Active {time}", bm: "Aktif {time}", zh: "活跃于 {time}" },
  "account.revokeSession": { en: "Sign out", bm: "Log keluar", zh: "移除" },
  "account.unknownDevice": { en: "Unknown device", bm: "Peranti tidak dikenali", zh: "未知设备" }
} as const satisfies Record<string, TranslationEntry>;
