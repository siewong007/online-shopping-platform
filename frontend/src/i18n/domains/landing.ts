import type { TranslationEntry } from "../types";

export const landingTranslations = {
  /* ---- landing nav ---- */
  "nav.catalog": { en: "Catalog", bm: "Katalog", zh: "产品" },
  "nav.month": { en: "This month", bm: "Bulan ini", zh: "本月精选" },
  "nav.why": { en: "Why us", bm: "Kenapa Ekoway", zh: "我们的优势" },
  "nav.story": { en: "Our story", bm: "Tentang Kami", zh: "关于我们" },
  "nav.contact": { en: "Contact", bm: "Hubungi", zh: "联系我们" },
  "nav.shop": { en: "Shop online", bm: "Beli online", zh: "线上商店" },

  /* ---- landing hero ---- */
  "hero.sub": {
    en: "Tools, building supplies and everyday hardware from our store in Salim, Sibu.",
    bm: "Alatan, bahan binaan dan perkakasan harian dari kedai kami di Salim, Sibu.",
    zh: "工具、建筑用品与日常五金，来自诗巫 Salim 门市。"
  },
  "hero.cta": { en: "WhatsApp us", bm: "WhatsApp kami", zh: "WhatsApp 我们" },
  "hero.browse": { en: "Browse categories", bm: "Lihat kategori", zh: "浏览分类" },

  /* ---- landing ticker ---- */
  "tick.1": {
    en: "Tools · materials · everyday hardware",
    bm: "Alatan · bahan · perkakasan harian",
    zh: "工具 · 材料 · 日常五金"
  },
  "tick.2": { en: "New arrivals in store", bm: "Stok baharu di kedai", zh: "新货到店" },
  "tick.3": {
    en: "WhatsApp 017-405 6993",
    bm: "WhatsApp 017-405 6993",
    zh: "WhatsApp 017-405 6993"
  },
  "tick.4": {
    en: "Call or WhatsApp to confirm today's hours",
    bm: "Telefon atau WhatsApp untuk sahkan waktu hari ini",
    zh: "请致电或 WhatsApp 确认当天营业时间"
  },

  /* ---- landing about ---- */
  "about.label": {
    en: "Your Sibu hardware store",
    bm: "Kedai perkakasan anda di Sibu",
    zh: "您的诗巫五金店"
  },
  "about.head.1": {
    en: "We are Ekoway Hardware, ",
    bm: "Kami Ekoway Hardware, ",
    zh: "我们是 Ekoway Hardware，"
  },
  "about.head.serif": {
    en: "永光五金 — hardware supplies in Sibu.",
    bm: "永光五金 — bekalan perkakasan di Sibu.",
    zh: "永光五金 — 诗巫五金用品。"
  },
  "about.head.2": {
    en: " Power tools to building materials, for DIY and contractors alike.",
    bm: " Alatan kuasa hingga bahan binaan, untuk DIY dan kontraktor.",
    zh: " 从电动工具到建筑材料，为 DIY 爱好者与承包商而备。"
  },
  "about.body": {
    en: "Ekoway Hardware — 永光五金 — operates from Lorong Salim 17 in Sibu. Browse tools, fittings and building supplies for home projects and trade work, or message us on WhatsApp if you need help finding the right item.",
    bm: "Ekoway Hardware — 永光五金 — beroperasi di Lorong Salim 17, Sibu. Lihat alatan, kelengkapan dan bahan binaan untuk projek rumah serta kerja perdagangan, atau WhatsApp kami jika anda perlukan bantuan.",
    zh: "Ekoway Hardware — 永光五金 — 位于诗巫 Lorong Salim 17。这里提供家居工程与专业工作所需的工具、配件和建筑用品；如需选购协助，欢迎 WhatsApp 联系我们。"
  },

  /* ---- landing categories ---- */
  "sec.cat.title": { en: "What we stock", bm: "Apa yang kami simpan", zh: "我们的商品" },
  "sec.cat.more": {
    en: "Visit or WhatsApp ↗",
    bm: "Kunjungi atau WhatsApp ↗",
    zh: "到店或 WhatsApp ↗"
  },
  "cat.01.name": { en: "Power Tools", bm: "Alatan Kuasa", zh: "电动工具" },
  "cat.01.sub": {
    en: "drills · grinders · saws",
    bm: "gerudi · pengisar · gergaji",
    zh: "钻机 · 砂轮机 · 锯"
  },
  "cat.02.name": { en: "Paint", bm: "Cat", zh: "油漆" },
  "cat.02.sub": {
    en: "interior · exterior · primers",
    bm: "dalaman · luaran · primer",
    zh: "内墙 · 外墙 · 底漆"
  },
  "cat.03.name": { en: "Building Materials", bm: "Bahan Binaan", zh: "建筑材料" },
  "cat.03.sub": {
    en: "cement · sand · fixings",
    bm: "simen · pasir · pengikat",
    zh: "水泥 · 沙 · 紧固件"
  },
  "cat.04.name": { en: "Bathroom Accessories", bm: "Barangan Bilik Air", zh: "浴室配件" },
  "cat.04.sub": { en: "fittings · fixtures", bm: "kelengkapan · pemasangan", zh: "配件 · 装置" },
  "cat.05.name": { en: "Kitchen Accessories", bm: "Barangan Dapur", zh: "厨房用品" },
  "cat.05.sub": { en: "cookware · utensils", bm: "periuk belanga · perkakas", zh: "炊具 · 器皿" },
  "cat.06.name": { en: "Electrical Appliances", bm: "Barangan Elektrik", zh: "电器" },
  "cat.06.sub": {
    en: "wiring · fans · lighting",
    bm: "pendawaian · kipas · lampu",
    zh: "布线 · 风扇 · 照明"
  },

  /* ---- landing this month ---- */
  "sec.month.title": { en: "This month at Ekoway", bm: "Bulan ini di Ekoway", zh: "本月精选" },
  "sec.month.more": { en: "Ask on WhatsApp ↗", bm: "Tanya di WhatsApp ↗", zh: "WhatsApp 询问 ↗" },
  "month.1.title": { en: "Power Tools", bm: "Alatan Kuasa", zh: "电动工具" },
  "month.1.body": {
    en: "Cordless drills, grinders and saws built for the job.",
    bm: "Gerudi tanpa wayar, pengisar dan gergaji untuk kerja anda.",
    zh: "为工作而生的无线钻机、砂轮机与锯。"
  },
  "month.2.title": { en: "Paints", bm: "Cat", zh: "油漆" },
  "month.2.body": {
    en: "Interior, exterior and primers — tinted in store.",
    bm: "Dalaman, luaran dan primer — ditona di kedai.",
    zh: "内墙、外墙与底漆 — 店内调色。"
  },
  "month.3.title": { en: "Home Appliances", bm: "Barangan Elektrik Rumah", zh: "家用电器" },
  "month.3.body": {
    en: "Fans, kitchen appliances and water heaters for the home.",
    bm: "Kipas, perkakas dapur dan pemanas air untuk rumah.",
    zh: "风扇、厨房电器与家用热水器。"
  },
  "month.4.title": { en: "Bathroom & Plumbing", bm: "Bilik Air & Paip", zh: "浴室与水管" },
  "month.4.body": {
    en: "Fittings, fixtures, pipes and valves.",
    bm: "Kelengkapan, pemasangan, paip dan injap.",
    zh: "配件、装置、水管与阀门。"
  },
  "month.wa": {
    en: "WhatsApp for promotions",
    bm: "WhatsApp untuk promosi",
    zh: "WhatsApp 询问促销"
  },

  /* ---- landing stats ---- */
  "stat.1": { en: "Years in Sibu", bm: "Tahun di Sibu", zh: "在诗巫的年数" },
  "stat.2": { en: "Trusted brands", bm: "Jenama terpercaya", zh: "信赖品牌" },
  "stat.3": { en: "Product types", bm: "Jenis produk", zh: "产品种类" },
  "stat.4": { en: "Facebook followers", bm: "Pengikut Facebook", zh: "Facebook 粉丝" },

  /* ---- landing why ---- */
  "sec.why.title": { en: "Why Ekoway", bm: "Kenapa Ekoway", zh: "为什么选择 Ekoway" },
  "why.head1": {
    en: "Store-grade stock for serious work.",
    bm: "Stok gred kedai untuk kerja serius.",
    zh: "应对认真工作的门市级库存。"
  },
  "why.head2": {
    en: "Clear information. Practical help. Local pickup.",
    bm: "Maklumat jelas. Bantuan praktikal. Ambil di kedai.",
    zh: "资料清楚。实用协助。门市自取。"
  },
  "why.cap": {
    en: "Your projects, supplied.",
    bm: "Projek anda, dibekalkan.",
    zh: "供应您的每个项目。"
  },
  "why.1.title": {
    en: "Useful product details.",
    bm: "Butiran produk berguna.",
    zh: "实用产品资料。"
  },
  "why.1.a": {
    en: "Product details taken from our stock records",
    bm: "Butiran produk daripada rekod stok kami",
    zh: "产品资料来自我们的库存记录"
  },
  "why.1.b": {
    en: "Ask our team about the item before buying",
    bm: "Tanya pasukan kami tentang barangan sebelum membeli",
    zh: "购买前可向我们的团队查询产品"
  },
  "why.1.c": {
    en: "Practical ranges for home and trade work",
    bm: "Pilihan praktikal untuk kerja rumah dan perdagangan",
    zh: "适合家居与专业工作的实用选择"
  },
  "why.1.d": {
    en: "Bosch · DONGCHENG · Nippon Paint · Panasonic",
    bm: "Bosch · DONGCHENG · Nippon Paint · Panasonic",
    zh: "Bosch · DONGCHENG · 立邦漆 · Panasonic"
  },
  "why.1.learn": { en: "See the brands", bm: "Lihat jenama", zh: "查看品牌" },
  "why.2.title": { en: "Fair, honest pricing.", bm: "Harga yang jujur.", zh: "公道诚实的价格。" },
  "why.2.a": {
    en: "Prices shown clearly in Malaysian Ringgit",
    bm: "Harga dipaparkan dengan jelas dalam Ringgit Malaysia",
    zh: "价格以马来西亚令吉清楚显示"
  },
  "why.2.b": {
    en: "The checkout total is shown before payment",
    bm: "Jumlah bayaran dipaparkan sebelum pembayaran",
    zh: "付款前会显示结账总额"
  },
  "why.2.c": {
    en: "Tell us your budget — we’ll help",
    bm: "Beritahu bajet anda — kami bantu",
    zh: "告诉我们您的预算 — 我们帮您"
  },
  "why.2.learn": { en: "Ask us", bm: "Tanya kami", zh: "咨询我们" },
  "why.3.title": { en: "Advice that’s useful.", bm: "Nasihat yang berguna.", zh: "实用的建议。" },
  "why.3.a": {
    en: "Bring the broken part — we’ll help match it",
    bm: "Bawa bahagian rosak — kami bantu padankan",
    zh: "带上损坏的零件 — 我们帮您配对"
  },
  "why.3.b": {
    en: "DIY or contractor — ask our counter staff",
    bm: "DIY atau kontraktor — tanya kakitangan kami",
    zh: "DIY 或承包商 — 请咨询门市人员"
  },
  "why.3.c": {
    en: "Ask about delivery options",
    bm: "Tanya tentang pilihan penghantaran",
    zh: "欢迎询问送货选项"
  },
  "why.3.learn": { en: "Visit us", bm: "Kunjungi kami", zh: "到店参观" },

  /* ---- landing brands ---- */
  "sec.brands": {
    en: "04 · Trusted brands on our shelves",
    bm: "04 · Jenama terpercaya di rak kami",
    zh: "04 · 货架上的信赖品牌"
  },

  /* ---- landing proof ---- */
  "sec.proof.title": { en: "Word around Sibu", bm: "Kata orang Sibu", zh: "诗巫口碑" },
  "proof.quote": {
    en: "Browse online, ask on WhatsApp, or visit our Sibu store.",
    bm: "Lihat dalam talian, tanya di WhatsApp, atau kunjungi kedai kami di Sibu.",
    zh: "可在线浏览、WhatsApp 咨询，或到访诗巫门市。"
  },
  "proof.attr": { en: "— Ekoway Hardware", bm: "— Ekoway Hardware", zh: "— Ekoway Hardware" },
  "proof.fb.k": { en: "On Facebook", bm: "Di Facebook", zh: "Facebook 上" },
  "proof.fb.v": {
    en: "Follow @ekowayhardware",
    bm: "Ikuti @ekowayhardware",
    zh: "关注 @ekowayhardware"
  },
  "proof.g.k": { en: "On the map", bm: "Di peta", zh: "地图上" },
  "proof.g.v": {
    en: "Find us on Google Maps",
    bm: "Cari kami di Google Maps",
    zh: "在 Google 地图找到我们"
  },

  /* ---- landing store gallery ---- */
  "store.label": { en: "Inside the store", bm: "Dalam kedai", zh: "走进门市" },
  "store.head.1": { en: "Every aisle,", bm: "Setiap lorong,", zh: "每条走道," },
  "store.head.serif": {
    en: "floor to ceiling.",
    bm: "dari lantai ke siling.",
    zh: "从地板到天花。"
  },
  "store.lede": {
    en: "Genuine-brand power tools, paints, lighting, hardware and abrasives — all under one roof in Salim. Walk in and we'll point you straight to it.",
    bm: "Alatan kuasa jenama tulen, cat, lampu, perkakasan dan pelelas — semua di bawah satu bumbung di Salim. Masuk sahaja, kami tunjukkan terus.",
    zh: "正品电动工具、油漆、灯具、五金与砂磨用品 — 全在 Salim 一处。走进来,我们直接帮你找到。"
  },
  "store.tag": {
    en: "Lorong Salim 17 · near Farley, Sibu",
    bm: "Lorong Salim 17 · berhampiran Farley, Sibu",
    zh: "Lorong Salim 17 · 近 Farley, 诗巫"
  },
  "store.hint": {
    en: "Scroll to walk the aisles · tap any photo to enlarge",
    bm: "Tatal untuk menyusuri lorong · ketik gambar untuk besarkan",
    zh: "滚动浏览走道 · 点按任意照片放大"
  },
  "store.cap.1": {
    en: "Power tools — Bosch & Dong Cheng",
    bm: "Alatan kuasa — Bosch & Dong Cheng",
    zh: "电动工具 — Bosch & Dong Cheng"
  },
  "store.cap.2": {
    en: "Pressure washers & generators",
    bm: "Pencuci tekanan & penjana",
    zh: "高压清洗机与发电机"
  },
  "store.cap.3": {
    en: "Cutting discs & abrasives",
    bm: "Cakera pemotong & pelelas",
    zh: "切割片与砂磨用品"
  },
  "store.cap.4": {
    en: "Hand tools & fasteners",
    bm: "Alatan tangan & pengikat",
    zh: "手动工具与五金扣件"
  },
  "store.cap.5": {
    en: "Adhesives, epoxy & sealants",
    bm: "Pelekat, epoksi & pengedap",
    zh: "胶黏剂、环氧与密封胶"
  },
  "store.cap.6": {
    en: "Paints, rollers & brushes",
    bm: "Cat, roler & berus",
    zh: "油漆、滚筒与刷子"
  },
  "store.cap.7": { en: "The Nippon Paint range", bm: "Rangkaian Nippon Paint", zh: "立邦漆系列" },
  "store.cap.8": {
    en: "Emulsion paint by the stack",
    bm: "Cat emulsi bertimbun",
    zh: "乳胶漆整叠现货"
  },
  "store.cap.9": { en: "Lighting & electrical", bm: "Lampu & elektrik", zh: "灯具与电器" },
  "store.cap.10": { en: "Walk the aisles", bm: "Susuri lorong", zh: "走进货架之间" },

  /* ---- landing cta ---- */
  "cta.head.1": { en: "Need it?", bm: "Perlukan?", zh: "需要吗？" },
  "cta.head.outline": { en: "We stock it.", bm: "Kami ada.", zh: "我们有货。" },
  "cta.wa": { en: "WhatsApp the counter", bm: "WhatsApp kaunter", zh: "WhatsApp 门市" },
  "cta.visit": { en: "Visit the store", bm: "Lawati kedai", zh: "到店参观" },
  "cta.join.k": {
    en: "Get updates the easy way",
    bm: "Dapatkan kemas kini dengan mudah",
    zh: "轻松获取最新消息"
  },
  "cta.join.v": {
    en: "Join our WhatsApp updates",
    bm: "Sertai kemas kini WhatsApp",
    zh: "加入我们的 WhatsApp 更新"
  },

  /* ---- landing contact ---- */
  "sec.contact.title": { en: "Visit Us", bm: "Lawati Kami", zh: "到店参观" },
  "contact.addr.k": { en: "Address", bm: "Alamat", zh: "地址" },
  "contact.hours.k": { en: "Hours", bm: "Waktu", zh: "营业时间" },
  "contact.hours.wk": { en: "Current hours", bm: "Waktu semasa", zh: "当前营业时间" },
  "contact.hours.wkt": {
    en: "Please call to confirm",
    bm: "Sila telefon untuk sahkan",
    zh: "请致电确认"
  },
  "contact.hours.sun": { en: "Before travelling", bm: "Sebelum datang", zh: "到访之前" },
  "contact.hours.sunt": {
    en: "Call or WhatsApp us",
    bm: "Telefon atau WhatsApp kami",
    zh: "请致电或 WhatsApp"
  },
  "contact.wa": { en: "WhatsApp us", bm: "WhatsApp kami", zh: "WhatsApp 我们" },
  "contact.call": { en: "Call 084-253883", bm: "Telefon 084-253883", zh: "致电 084-253883" },
  "contact.email": { en: "Email us", bm: "E-mel kami", zh: "电邮我们" },
  "contact.fb": { en: "Facebook", bm: "Facebook", zh: "Facebook" },

  /* ---- landing footer ---- */
  "foot.tag.1": {
    en: "Ekoway Hardware · 永光五金 · Sibu",
    bm: "Ekoway Hardware · 永光五金 · Sibu",
    zh: "Ekoway Hardware · 永光五金 · 诗巫"
  },
  "foot.tag.2": {
    en: "Sibu’s hardware counter.",
    bm: "Kedai perkakasan Sibu.",
    zh: "诗巫的五金店。"
  },
  "foot.shop": { en: "Shop", bm: "Produk", zh: "商品" },
  "foot.co": { en: "Company", bm: "Syarikat", zh: "公司" },
  "foot.follow": { en: "Follow", bm: "Ikuti", zh: "关注" },
  "foot.s1": { en: "Power Tools", bm: "Alatan Kuasa", zh: "电动工具" },
  "foot.s2": { en: "Paint", bm: "Cat", zh: "油漆" },
  "foot.s3": { en: "Building Materials", bm: "Bahan Binaan", zh: "建筑材料" },
  "foot.s4": { en: "Electrical Appliances", bm: "Barangan Elektrik", zh: "电器" },
  "foot.c1": { en: "Our story", bm: "Tentang Kami", zh: "关于我们" },
  "foot.c2": { en: "Brands", bm: "Jenama", zh: "品牌" },
  "foot.c3": { en: "Contact", bm: "Hubungi", zh: "联系我们" },

  /* ---- landing extras ---- */
  "landing.skipToContent": { en: "Skip to content", bm: "Langkau ke kandungan", zh: "跳至正文" },
  "landing.skipGallery": { en: "Skip gallery ↓", bm: "Langkau galeri ↓", zh: "跳过门店图库 ↓" },
  "landing.shopOnlineCta": { en: "Shop online", bm: "Beli online", zh: "线上选购" },
  "landing.browseInShop": { en: "Browse in shop", bm: "Lihat di kedai", zh: "进入商店浏览" },
  "landing.menuOpen": { en: "Open navigation menu", bm: "Buka menu navigasi", zh: "打开导航菜单" },
  "landing.menuClose": {
    en: "Close navigation menu",
    bm: "Tutup menu navigasi",
    zh: "关闭导航菜单"
  },
  "landing.lightboxClose": {
    en: "Close photo viewer",
    bm: "Tutup paparan foto",
    zh: "关闭图片查看"
  },
  "landing.lightboxPrev": { en: "Previous photo", bm: "Foto sebelumnya", zh: "上一张照片" },
  "landing.lightboxNext": { en: "Next photo", bm: "Foto seterusnya", zh: "下一张照片" },
  "landing.enlargePhoto": { en: "Enlarge photo", bm: "Besarkan foto", zh: "放大查看" },
  "landing.mapTitle": {
    en: "Ekoway Hardware Map — Sibu",
    bm: "Peta Ekoway Hardware — Sibu",
    zh: "Ekoway 永光五金地图 — 诗巫"
  }
} as const satisfies Record<string, TranslationEntry>;
