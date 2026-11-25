// Policy copy for the storefront's legal pages.
//
// These are drafts prepared from the business details already in the site (company name,
// address and contact). Owner-controlled policy values are intentionally not invented.
//
// Kept out of i18n/translations.ts deliberately: long-form prose would bloat that file and
// these documents change on a different cadence to UI strings.

import type { Lang } from "../../i18n/translations";

export type LegalSlug = "privacy" | "terms" | "returns" | "delivery" | "contact";

export type LegalSection = {
  heading: string;
  body: string[];
};

export type LegalDocument = {
  title: string;
  updated: string;
  intro: string;
  sections: LegalSection[];
};

const COMPANY = "EKOWAY HARDWARE SDN. BHD.";
const REGISTRATION_NUMBER = "1353510-A";
const ADDRESS = "No. 43-44, Ground Floor, Lorong Salim 17, Jalan Salim, 96000 Sibu, Sarawak";
const PHONE = "084-253 883";
const WHATSAPP = "+60 17-405 6993";
const PRIVACY_CONTACT = "James Wong";
const PRIVACY_EMAIL = "ekowayhardware@gmail.com";
const UPDATED = "14 August 2026";

export const LEGAL_DOCUMENTS: Record<LegalSlug, LegalDocument> = {
  privacy: {
    title: "Privacy Notice",
    updated: UPDATED,
    intro: `${COMPANY} ("we", "us") respects your privacy. This notice explains what personal data we collect when you use this website, why we collect it, and the choices you have. It is issued under the Personal Data Protection Act 2010 (PDPA).`,
    sections: [
      {
        heading: "Who we are",
        body: [
          `${COMPANY} (Registration No. ${REGISTRATION_NUMBER}), ${ADDRESS}. You can reach us on ${PHONE}, WhatsApp ${WHATSAPP}, or email ${PRIVACY_EMAIL}.`
        ]
      },
      {
        heading: "What we collect",
        body: [
          "When you place an order we collect your name, email address, phone number, and — for deliveries — your delivery address and recipient details.",
          "We also keep a record of what you ordered, when, and how it was paid for and fulfilled.",
          "If you create an account we store your login credentials in a secured, hashed form. We never store your card or online banking details; those are handled entirely by our payment provider."
        ]
      },
      {
        heading: "Why we collect it",
        body: [
          "To take, process and fulfil your order, including arranging pickup or delivery.",
          "To contact you about your order — for example to tell you it is ready for collection, or to resolve a problem with an item.",
          "To keep the accounting and tax records Malaysian law requires us to keep.",
          "Providing this data is necessary to complete a purchase. If you choose not to provide it, we will not be able to process your order."
        ]
      },
      {
        heading: "Who we share it with",
        body: [
          "Delivery partners and couriers, so they can deliver your order.",
          "Our payment provider, so your payment can be processed.",
          "Our accounting system and professional advisers, for bookkeeping and statutory reporting.",
          "Government authorities where we are required by law to disclose.",
          "We do not sell your personal data, and we do not share it for third-party marketing."
        ]
      },
      {
        heading: "How we protect it",
        body: [
          "The website is served over HTTPS and access to order data is restricted to authorised staff accounts.",
          "We keep your data only as long as we need it for the purposes above, or as long as the law requires us to retain records."
        ]
      },
      {
        heading: "Your rights",
        body: [
          "You may request access to the personal data we hold about you, ask us to correct it if it is inaccurate, or limit how we process it.",
          "You may withdraw consent to our processing, though this may mean we cannot complete an order in progress.",
          `To make any of these requests, contact ${PRIVACY_CONTACT} at ${PRIVACY_EMAIL}, call ${PHONE}, use WhatsApp ${WHATSAPP}, or visit ${ADDRESS}. We will respond within the period required by the PDPA.`
        ]
      },
      {
        heading: "Notis Privasi (Bahasa Malaysia)",
        body: [
          `${COMPANY} menghormati privasi anda. Notis ini dikeluarkan di bawah Akta Perlindungan Data Peribadi 2010 (PDPA).`,
          "Data yang kami kumpul: nama, alamat e-mel, nombor telefon, dan bagi penghantaran, alamat penghantaran anda serta butiran penerima. Kami juga menyimpan rekod pesanan anda.",
          "Tujuan: untuk memproses dan memenuhi pesanan anda, menghubungi anda berkenaan pesanan tersebut, dan menyimpan rekod perakaunan seperti yang dikehendaki undang-undang. Data ini diperlukan untuk melengkapkan pembelian.",
          "Pendedahan: kepada rakan penghantaran dan kurier, penyedia pembayaran kami, sistem perakaunan dan penasihat profesional kami, serta pihak berkuasa apabila dikehendaki undang-undang. Kami tidak menjual data peribadi anda.",
          `Hak anda: anda boleh memohon akses kepada data peribadi anda, meminta pembetulan, mengehadkan pemprosesan, atau menarik balik kebenaran. Hubungi ${PRIVACY_CONTACT} di ${PRIVACY_EMAIL}, telefon ${PHONE}, atau WhatsApp ${WHATSAPP}.`
        ]
      }
    ]
  },

  terms: {
    title: "Terms & Conditions",
    updated: UPDATED,
    intro: `These terms govern your use of this website and any order you place through it. By placing an order you agree to them. Your contract is with ${COMPANY}.`,
    sections: [
      {
        heading: "Orders",
        body: [
          "Placing an order is an offer to buy. Your order is accepted once we confirm it and payment has been received in full.",
          "We may decline or cancel an order — for example if an item turns out to be unavailable, or if a price or description was published in error. If we cancel an order you have already paid for, we refund it in full."
        ]
      },
      {
        heading: "Prices and payment",
        body: [
          "All prices are shown in Malaysian Ringgit (MYR).",
          "Prices may change at any time, but a change will not affect an order we have already accepted.",
          "Payment is taken online at checkout. We do not hold or see your card or banking credentials."
        ]
      },
      {
        heading: "Stock availability",
        body: [
          "Stock levels shown on the website are our best current figure, but the same stock is sold over the counter in store. Occasionally an item shows as available and is not.",
          "If that happens we will contact you to arrange a replacement, a partial fulfilment, or a refund."
        ]
      },
      {
        heading: "Collection and delivery",
        body: [
          "You may collect from our store or, where available, have your order delivered. Delivery coverage, timing and charges are set out in our Delivery Policy.",
          "Risk in the goods passes to you on collection or delivery."
        ]
      },
      {
        heading: "Returns",
        body: ["Returns and refunds are covered by our Returns & Refunds Policy."]
      },
      {
        heading: "Liability",
        body: [
          "Goods are supplied for normal use. You are responsible for selecting products suitable for your intended purpose, and for using them safely and in line with the manufacturer's instructions.",
          "Nothing in these terms limits liability where the law does not allow it to be limited.",
          "Manufacturer warranties, where they apply, are provided by the manufacturer and administered according to their terms."
        ]
      },
      {
        heading: "Governing law",
        body: [
          "These terms are governed by the laws of Malaysia, and the courts of Sarawak have jurisdiction over any dispute."
        ]
      }
    ]
  },

  returns: {
    title: "Returns & Refunds",
    updated: UPDATED,
    intro:
      "If something is not right with your order, contact us and we will put it right. This policy explains when an item can be returned and how a refund is handled.",
    sections: [
      {
        heading: "Return window",
        body: [
          "Contact us as soon as possible if you want to return an item. Keep it unused, in its original condition and packaging, and retain your proof of purchase while we assess the request.",
          "This policy does not limit any rights or remedies you have under applicable Malaysian consumer law."
        ]
      },
      {
        heading: "Items we cannot accept back",
        body: [
          "Paint mixed or tinted to your specification.",
          "Products cut, mixed or made to your measurements.",
          "Items sold as clearance, ex-display or marked non-returnable at the time of sale.",
          "Items that have been used, installed, or damaged after delivery."
        ]
      },
      {
        heading: "Faulty or incorrect items",
        body: [
          "If an item arrives damaged, faulty, or is not what you ordered, tell us as soon as you notice and we will arrange a replacement, repair or refund at no cost to you.",
          "Where a manufacturer warranty applies, we will help you make the claim."
        ]
      },
      {
        heading: "How to start a return",
        body: [
          `Message us on WhatsApp ${WHATSAPP} or call ${PHONE} with your order number and a photo of the item. We will confirm whether to bring it in store or arrange collection.`
        ]
      },
      {
        heading: "Refunds",
        body: [
          "Approved refunds are returned to the original payment method.",
          "We will submit an approved refund promptly. How quickly it appears after submission depends on your bank and payment provider.",
          "Delivery charges are refunded where the return is due to our error, and are otherwise non-refundable."
        ]
      }
    ]
  },

  delivery: {
    title: "Delivery & Collection",
    updated: UPDATED,
    intro:
      "Online orders are currently available for collection from our Sibu store. Contact us before ordering if you need delivery, so we can confirm availability and the charge.",
    sections: [
      {
        heading: "Collection",
        body: [
          `Collect free of charge from ${ADDRESS}.`,
          "We will contact you when your order is ready. Please bring your order number.",
          `Contact us on ${PHONE} or WhatsApp ${WHATSAPP} to confirm the current opening hours and collection time before travelling.`
        ]
      },
      {
        heading: "Delivery coverage",
        body: [
          "Delivery is arranged manually and is not currently offered as a standard online-checkout option.",
          `Message us on WhatsApp ${WHATSAPP} before ordering and we will confirm whether delivery is possible for your location and items.`
        ]
      },
      {
        heading: "Charges and timing",
        body: [
          // CONFIRM: replace with your real zone pricing and lead times before launch.
          "Any delivery charge and estimated date will be quoted and agreed with you before the order is dispatched."
        ]
      },
      {
        heading: "Bulky and building materials",
        body: [
          "Heavy or oversized goods — cement, roofing sheets, long lengths, and similar — may need a separate delivery quote or a dedicated lorry.",
          `If your order includes these we will contact you to confirm the charge before dispatch. You can also ask for a quote in advance on WhatsApp ${WHATSAPP}.`
        ]
      },
      {
        heading: "If delivery fails",
        body: [
          "Please make sure someone can receive the order at the address and time given.",
          "If nobody is available and we have to attempt delivery again, a further delivery charge may apply."
        ]
      }
    ]
  },

  contact: {
    title: "Contact Us",
    updated: UPDATED,
    intro: `${COMPANY} — 永光五金. Hardware supplies in Sibu, Sarawak.`,
    sections: [
      {
        heading: "Store",
        body: [`${COMPANY} (Registration No. ${REGISTRATION_NUMBER})`, ADDRESS]
      },
      {
        heading: "Phone and WhatsApp",
        body: [`Phone ${PHONE}`, `WhatsApp ${WHATSAPP}`, `Email ${PRIVACY_EMAIL}`]
      },
      {
        heading: "Opening hours",
        body: [
          `Call ${PHONE} or WhatsApp ${WHATSAPP} to confirm today's opening hours before travelling.`
        ]
      },
      {
        heading: "Order enquiries",
        body: [
          "For anything about an existing order, message us on WhatsApp with your order number — it is the fastest way to reach us."
        ]
      }
    ]
  }
};

const LEGAL_DOCUMENTS_BM: Record<LegalSlug, LegalDocument> = {
  privacy: {
    title: "Notis Privasi",
    updated: "14 Ogos 2026",
    intro: `${COMPANY} ("kami") menghormati privasi anda. Notis ini menerangkan data peribadi yang kami kumpul apabila anda menggunakan laman web ini, sebab kami mengumpulkannya, dan pilihan yang anda ada di bawah Akta Perlindungan Data Peribadi 2010 (PDPA).`,
    sections: [
      {
        heading: "Siapa kami",
        body: [
          `${COMPANY} (No. Pendaftaran ${REGISTRATION_NUMBER}), ${ADDRESS}. Anda boleh menghubungi kami di ${PHONE}, WhatsApp ${WHATSAPP}, atau e-mel ${PRIVACY_EMAIL}.`
        ]
      },
      {
        heading: "Data yang kami kumpul",
        body: [
          "Apabila anda membuat pesanan, kami mengumpul nama, alamat e-mel, nombor telefon, dan — untuk penghantaran — alamat penghantaran serta butiran penerima anda.",
          "Kami juga menyimpan rekod item yang dipesan, tarikh pesanan, serta status pembayaran dan pemenuhan.",
          "Jika anda mendaftar akaun, kelayakan log masuk anda disimpan dalam bentuk cincangan (hashed) yang selamat. Kami tidak menyimpan butiran kad atau perbankan dalam talian anda; urusan tersebut dikendalikan sepenuhnya oleh penyedia pembayaran kami."
        ]
      },
      {
        heading: "Tujuan pengumpulan",
        body: [
          "Untuk menerima, memproses dan memenuhi pesanan anda, termasuk mengatur ambilan di kedai atau penghantaran.",
          "Untuk menghubungi anda mengenai pesanan anda — contohnya apabila pesanan sedia diambil atau jika terdapat isu dengan item.",
          "Untuk menyimpan rekod perakaunan dan cukai seperti yang dikehendaki oleh undang-undang Malaysia.",
          "Pemberian data ini diperlukan untuk melengkapkan pembelian. Tanpa maklumat ini, kami tidak dapat memproses pesanan anda."
        ]
      },
      {
        heading: "Pendedahan kepada pihak lain",
        body: [
          "Rakan penghantaran dan kurier bagi menghantar pesanan anda.",
          "Penyedia pembayaran kami bagi memproses transaksi anda.",
          "Sistem perakaunan dan penasihat profesional kami untuk tujuan simpan kira dan pelaporan berkanun.",
          "Pihak berkuasa kerajaan apabila dikehendaki oleh undang-undang.",
          "Kami tidak menjual data peribadi anda dan tidak berkongsinya untuk pemasaran pihak ketiga."
        ]
      },
      {
        heading: "Perlindungan dan tempoh simpanan",
        body: [
          "Laman web ini disiarkan melalui HTTPS dan akses kepada data pesanan dihadkan kepada akaun kakitangan yang diberi kuasa.",
          "Kami menyimpan data anda hanya selama yang diperlukan untuk tujuan di atas atau sebagaimana yang diwajibkan oleh undang-undang."
        ]
      },
      {
        heading: "Hak anda",
        body: [
          "Anda boleh memohon akses kepada data peribadi anda yang kami pegang, meminta pembetulan jika tidak tepat, atau mengehadkan pemprosesannya.",
          "Anda boleh menarik balik kebenaran pemprosesan, namun ia mungkin menyebabkan kami tidak dapat melengkapkan pesanan yang sedang berjalan.",
          `Untuk membuat sebarang permohonan, hubungi ${PRIVACY_CONTACT} di ${PRIVACY_EMAIL}, telefon ${PHONE}, WhatsApp ${WHATSAPP}, atau kunjungi ${ADDRESS}. Kami akan memberi maklum balas dalam tempoh yang ditetapkan oleh PDPA.`
        ]
      }
    ]
  },
  terms: {
    title: "Terma & Syarat",
    updated: "14 Ogos 2026",
    intro: `Terma ini mengawal penggunaan laman web ini dan sebarang pesanan yang dibuat melaluinya. Dengan membuat pesanan, anda bersetuju dengan terma ini. Kontrak anda adalah dengan ${COMPANY}.`,
    sections: [
      {
        heading: "Pesanan",
        body: [
          "Membuat pesanan merupakan tawaran untuk membeli. Pesanan anda diterima setelah kami mengesahkannya dan bayaran penuh diterima.",
          "Kami berhak menolak atau membatalkan pesanan — contohnya jika item kehabisan stok atau terdapat kesilapan harga atau penerangan. Jika kami membatalkan pesanan yang telah dibayar, bayaran balik penuh akan dibuat."
        ]
      },
      {
        heading: "Harga dan pembayaran",
        body: [
          "Semua harga dipaparkan dalam Ringgit Malaysia (MYR).",
          "Harga boleh berubah pada bila-bila masa, tetapi perubahan tidak menjejaskan pesanan yang telah kami terima.",
          "Pembayaran dibuat secara dalam talian semasa daftar keluar. Kami tidak memegang atau melihat butiran kad atau perbankan anda."
        ]
      },
      {
        heading: "Ketersediaan stok",
        body: [
          "Paras stok di laman web ialah angka terkini kami, namun stok yang sama turut dijual di kaunter kedai. Ada kalanya item dipaparkan ada tetapi telah habis.",
          "Jika itu berlaku, kami akan menghubungi anda untuk mengatur penggantian, pemenuhan separa, atau bayaran balik."
        ]
      },
      {
        heading: "Ambilan dan penghantaran",
        body: [
          "Anda boleh mengambil pesanan di kedai kami atau, jika tersedia, memilih penghantaran. Liputan, masa dan caj penghantaran dinyatakan dalam Polisi Penghantaran kami.",
          "Risiko ke atas barangan berpindah kepada anda semasa ambilan atau penghantaran."
        ]
      },
      {
        heading: "Pemulangan",
        body: [
          "Pemulangan dan bayaran balik tertakluk kepada Polisi Pemulangan & Bayaran Balik kami."
        ]
      },
      {
        heading: "Liabiliti",
        body: [
          "Barangan dibekalkan untuk kegunaan biasa. Anda bertanggungjawab memilih produk yang sesuai dan menggunakannya dengan selamat mengikut arahan pengeluar.",
          "Tiada apa-apa dalam terma ini mengehadkan liabiliti di mana undang-undang tidak membenarkannya.",
          "Waranti pengeluar, jika berkenaan, disediakan oleh pengeluar mengikut terma mereka."
        ]
      },
      {
        heading: "Undang-undang yang terpakai",
        body: [
          "Terma ini ditadbir oleh undang-undang Malaysia, dan mahkamah di Sarawak mempunyai bidang kuasa ke atas sebarang pertikaian."
        ]
      }
    ]
  },
  returns: {
    title: "Pemulangan & Bayaran Balik",
    updated: "14 Ogos 2026",
    intro:
      "Jika ada sesuatu yang tidak kena dengan pesanan anda, hubungi kami dan kami akan menyelesaikannya. Polisi ini menerangkan bila item boleh dipulangkan dan cara bayaran balik diuruskan.",
    sections: [
      {
        heading: "Syarat pemulangan",
        body: [
          "Hubungi kami secepat mungkin jika anda ingin memulangkan item. Pastikan ia belum digunakan, dalam keadaan serta pembungkusan asal, dan simpan bukti pembelian sementara kami menilai permohonan.",
          "Polisi ini tidak mengehadkan hak anda di bawah undang-undang pengguna Malaysia yang terpakai."
        ]
      },
      {
        heading: "Item yang tidak boleh dipulangkan",
        body: [
          "Cat yang dibancuh atau ditona mengikut spesifikasi anda.",
          "Produk yang dipotong, dibancuh atau dibuat mengikut ukuran anda.",
          "Item jualan penghabisan stok, paparan kedai atau yang ditandakan tidak boleh dipulangkan semasa jualan.",
          "Item yang telah digunakan, dipasang atau rosak selepas penghantaran."
        ]
      },
      {
        heading: "Item rosak atau salah",
        body: [
          "Jika item tiba dalam keadaan rosak, bermasalah atau berbeza daripada pesanan anda, maklumkan segera dan kami akan mengatur penggantian, pembaikan atau bayaran balik tanpa kos tambahan.",
          "Jika waranti pengeluar terpakai, kami akan membantu anda membuat tuntutan."
        ]
      },
      {
        heading: "Cara memulakan pemulangan",
        body: [
          `Hantar mesej WhatsApp ke ${WHATSAPP} atau hubungi ${PHONE} bersama nombor pesanan dan foto item tersebut. Kami akan mengesahkan sama ada perlu dibawa ke kedai atau diambil.`
        ]
      },
      {
        heading: "Bayaran balik",
        body: [
          "Bayaran balik yang diluluskan akan dipulangkan ke kaedah pembayaran asal.",
          "Kami akan memproses bayaran balik yang diluluskan dengan segera; tempoh masuk ke akaun bergantung pada bank dan penyedia pembayaran anda.",
          "Caj penghantaran hanya dibayar balik jika pemulangan berpunca daripada kesilapan kami."
        ]
      }
    ]
  },
  delivery: {
    title: "Penghantaran & Ambilan",
    updated: "14 Ogos 2026",
    intro:
      "Pesanan dalam talian kini tersedia untuk ambilan di kedai kami di Sibu. Hubungi kami sebelum membuat pesanan jika anda memerlukan penghantaran untuk pengesahan ketersediaan dan caj.",
    sections: [
      {
        heading: "Ambilan di kedai",
        body: [
          `Ambil secara percuma di ${ADDRESS}.`,
          "Kami akan menghubungi anda apabila pesanan anda sedia. Sila bawa nombor pesanan anda.",
          `Hubungi kami di ${PHONE} atau WhatsApp ${WHATSAPP} untuk mengesahkan waktu operasi dan masa ambilan sebelum datang.`
        ]
      },
      {
        heading: "Liputan penghantaran",
        body: [
          "Penghantaran diatur secara manual dan belum ditawarkan sebagai pilihan standard semasa daftar keluar dalam talian.",
          `WhatsApp kami di ${WHATSAPP} sebelum membuat pesanan dan kami akan mengesahkan sama ada penghantaran boleh dibuat ke lokasi anda.`
        ]
      },
      {
        heading: "Caj dan tempoh",
        body: [
          "Sebarang caj penghantaran dan anggaran tarikh akan disebut harga dan dipersetujui bersama anda sebelum pesanan dihantar."
        ]
      },
      {
        heading: "Bahan binaan dan barangan berat",
        body: [
          "Barangan berat atau bersaiz besar — simen, kepingan bumbung, bahan panjang dan seumpamanya — mungkin memerlukan sebut harga penghantaran berasingan atau lori khas.",
          `Jika pesanan anda melibatkan barangan ini, kami akan menghubungi anda untuk mengesahkan caj sebelum penghantaran. Anda juga boleh bertanya lebih awal di WhatsApp ${WHATSAPP}.`
        ]
      },
      {
        heading: "Jika penghantaran gagal",
        body: [
          "Pastikan ada penerima di alamat dan waktu yang ditetapkan.",
          "Jika tiada sesiapa menerima dan penghantaran semula diperlukan, caj penghantaran tambahan mungkin dikenakan."
        ]
      }
    ]
  },
  contact: {
    title: "Hubungi Kami",
    updated: "14 Ogos 2026",
    intro: `${COMPANY} — 永光五金. Bekalan perkakasan dan bahan binaan di Sibu, Sarawak.`,
    sections: [
      {
        heading: "Kedai",
        body: [`${COMPANY} (No. Pendaftaran ${REGISTRATION_NUMBER})`, ADDRESS]
      },
      {
        heading: "Telefon dan WhatsApp",
        body: [`Telefon ${PHONE}`, `WhatsApp ${WHATSAPP}`, `E-mel ${PRIVACY_EMAIL}`]
      },
      {
        heading: "Waktu operasi",
        body: [
          `Hubungi ${PHONE} atau WhatsApp ${WHATSAPP} untuk mengesahkan waktu operasi hari ini sebelum berkunjung.`
        ]
      },
      {
        heading: "Pertanyaan pesanan",
        body: [
          "Untuk sebarang pertanyaan mengenai pesanan sedia ada, WhatsApp kami bersama nombor pesanan anda — itu cara terpantas untuk menghubungi kami."
        ]
      }
    ]
  }
};

const LEGAL_DOCUMENTS_ZH: Record<LegalSlug, LegalDocument> = {
  privacy: {
    title: "隐私声明",
    updated: "2026年8月14日",
    intro: `${COMPANY}（“我们”）尊重您的隐私。本声明根据《2010 年个人资料保护法》（PDPA）说明您在浏览或使用本网站时，我们收集哪些个人资料、收集原因及您享有的权利。`,
    sections: [
      {
        heading: "我们的资料",
        body: [
          `${COMPANY}（公司注册号 ${REGISTRATION_NUMBER}），地址：${ADDRESS}。您可通过电话 ${PHONE}、WhatsApp ${WHATSAPP} 或电邮 ${PRIVACY_EMAIL} 联系我们。`
        ]
      },
      {
        heading: "我们收集哪些资料",
        body: [
          "当您下单时，我们会收集您的姓名、电子邮箱及联系电话；如需配送，还会收集收货地址与收件人信息。",
          "我们也会保存您的订单明细、下单时间以及付款和履约记录。",
          "如果您注册账户，您的登录密码将以加密散列形式安全保存。我们绝不保存您的银行卡或网银凭据，付款均由合作支付服务商全程处理。"
        ]
      },
      {
        heading: "收集用途",
        body: [
          "用于接收、处理并履行您的订单，包括安排门市自取或配送。",
          "用于就订单事宜联系您——例如通知您到店取货或协助解决商品问题。",
          "用于留存马来西亚法律要求的会计与税务记录。",
          "提供上述资料是完成交易的必要条件；如不提供，我们将无法处理您的订单。"
        ]
      },
      {
        heading: "资料共享对象",
        body: [
          "配送合作伙伴与物流公司，以便将商品送达。",
          "我们的支付服务商，用于完成付款处理。",
          "我们的会计系统与专业顾问，用于记账及法定申报。",
          "在法律要求披露时提供给相关政府主管机关。",
          "我们绝不出售您的个人资料，也不会用于第三方营销。"
        ]
      },
      {
        heading: "保护与保存期限",
        body: [
          "本网站全程采用 HTTPS 加密传输，订单数据仅限获授权的员工账户访问。",
          "我们仅在实现上述目的或法律规定的必要期限内保留您的资料。"
        ]
      },
      {
        heading: "您的权利",
        body: [
          "您有权请求查阅我们持有的您的个人资料、要求更正不准确信息或限制处理。",
          "您可撤回处理同意，但可能导致我们无法完成进行中的订单。",
          `如需提出上述请求，请致信 ${PRIVACY_EMAIL} 联系 ${PRIVACY_CONTACT}，或致电 ${PHONE}、WhatsApp ${WHATSAPP}、亲临 ${ADDRESS}。我们将在 PDPA 规定期限内回复。`
        ]
      }
    ]
  },
  terms: {
    title: "条款与条件",
    updated: "2026年8月14日",
    intro: `本条款适用于您对本网站的使用及通过本网站提交的所有订单。下单即表示您同意本条款，您的交易合同对方为 ${COMPANY}。`,
    sections: [
      {
        heading: "订单",
        body: [
          "提交订单属于购买要约；在您付清款项且我们确认后，订单方视为正式成立。",
          "如遇商品缺货或价格、描述发布有误等情况，我们有权拒绝或取消订单。若我们取消您已付款的订单，将全额退款。"
        ]
      },
      {
        heading: "价格与付款",
        body: [
          "所有价格均以马来西亚林吉特（MYR）标示。",
          "价格可能随时调整，但不会影响我们已确认接受的订单。",
          "结账时在线完成付款。我们不会保存或查看您的银行卡或网银信息。"
        ]
      },
      {
        heading: "库存情况",
        body: [
          "网站库存为我们当前的最新数据，但门市柜台同时销售同一库存，偶有页面显示有货而实际售罄的情况。",
          "如遇此情况，我们将主动联系您安排更换商品、部分履约或退款。"
        ]
      },
      {
        heading: "门市自取与配送",
        body: [
          "您可到门市自取，或在适用情况下安排配送。配送范围、时效与费用详见《配送与自取政策》。",
          "商品风险在门市自取或送达签收时转移给您。"
        ]
      },
      {
        heading: "退换货",
        body: ["退货与退款事宜详见我们的《退货与退款政策》。"]
      },
      {
        heading: "责任范围",
        body: [
          "所售商品仅适用于常规用途。您有责任选购符合用途的商品，并按厂商说明安全使用。",
          "在法律不允许免除或限制责任的范围内，本条款不限制任何法定责任。",
          "如商品享有原厂保修，将依据原厂条款由制造商提供。"
        ]
      },
      {
        heading: "适用法律",
        body: ["本条款受马来西亚法律管辖，任何争议由砂拉越法院享有管辖权。"]
      }
    ]
  },
  returns: {
    title: "退货与退款",
    updated: "2026年8月14日",
    intro: "如果您的订单有任何问题，请联系我们，我们将尽力妥善处理。本政策说明退货条件及退款流程。",
    sections: [
      {
        heading: "退货申请",
        body: [
          "如需退货，请尽早联系我们。在评估申请期间，请保持商品未使用、保留原状与原包装，并保存购买凭证。",
          "本政策不限制您在马来西亚消费者保护法律下享有的任何权利。"
        ]
      },
      {
        heading: "不予退换的商品",
        body: [
          "按您的指定配方调色或混合的油漆。",
          "按您的尺寸裁切、混合或定制加工的材料与产品。",
          "清仓品、样品或出售时已标明不可退换的商品。",
          "签收后已使用、已安装或人为损坏的商品。"
        ]
      },
      {
        heading: "瑕疵或错发商品",
        body: [
          "若商品在送达时受损、存在质量问题或与订单不符，请尽快通知我们，我们将免费为您安排换货、维修或退款。",
          "如适用原厂保修，我们将协助您申请处理。"
        ]
      },
      {
        heading: "如何申请退货",
        body: [
          `请通过 WhatsApp ${WHATSAPP} 或致电 ${PHONE} 联系我们，并附上订单号及商品照片。我们将确认带回门市处理或另行安排取件。`
        ]
      },
      {
        heading: "退款方式",
        body: [
          "审核通过的退款将原路退回您下单时使用的付款方式。",
          "我们会在批准后及时提交退款，具体到账时间取决于您的发卡行与支付机构。",
          "若因我方失误导致退货，运费将一并退还；其余情况运费不予退还。"
        ]
      }
    ]
  },
  delivery: {
    title: "配送与自取",
    updated: "2026年8月14日",
    intro: "目前线上订单支持在诗巫门市自取。如需安排配送，请在下单前联系我们确认配送可行性与运费。",
    sections: [
      {
        heading: "门市自取",
        body: [
          `免费前往 ${ADDRESS} 自取。`,
          "订单备妥后我们会通知您，取货时请出示您的订单号。",
          `出发前请致电 ${PHONE} 或 WhatsApp ${WHATSAPP} 确认当天营业时间及取货时间。`
        ]
      },
      {
        heading: "配送范围",
        body: [
          "配送目前由门店人工协调安排，暂未作为线上结账默认选项提供。",
          `请在下单前 WhatsApp ${WHATSAPP}，我们将确认您的地址与商品是否支持配送。`
        ]
      },
      {
        heading: "运费与时间",
        body: ["任何运费与预计送达时间均会在发货前向您报价并经您确认。"]
      },
      {
        heading: "大件与重型建材",
        body: [
          "重型或超长建材——如水泥、屋顶铁片、长料等——可能需要单独运费报价或专车运送。",
          `如您的订单包含此类商品，我们会在安排发货前联系您确认费用。您也可提前通过 WhatsApp ${WHATSAPP} 询价。`
        ]
      },
      {
        heading: "配送无人签收",
        body: [
          "请确保在约定时间与地点有人签收货物。",
          "如因无人签收而需二次配送，可能会产生额外配送费用。"
        ]
      }
    ]
  },
  contact: {
    title: "联系我们",
    updated: "2026年8月14日",
    intro: `${COMPANY} — 永光五金。砂拉越诗巫五金与建材门市。`,
    sections: [
      {
        heading: "门市地址",
        body: [`${COMPANY}（注册号 ${REGISTRATION_NUMBER}）`, ADDRESS]
      },
      {
        heading: "电话与 WhatsApp",
        body: [`电话 ${PHONE}`, `WhatsApp ${WHATSAPP}`, `电邮 ${PRIVACY_EMAIL}`]
      },
      {
        heading: "营业时间",
        body: [`到店前请致电 ${PHONE} 或 WhatsApp ${WHATSAPP} 确认当天营业时间。`]
      },
      {
        heading: "订单咨询",
        body: ["如对现有订单有任何疑问，请直接 WhatsApp 我们并附上订单号，这是最快速的联系方式。"]
      }
    ]
  }
};

export const LEGAL_DOCUMENTS_BY_LANG: Record<Lang, Record<LegalSlug, LegalDocument>> = {
  en: LEGAL_DOCUMENTS,
  bm: LEGAL_DOCUMENTS_BM,
  zh: LEGAL_DOCUMENTS_ZH
};

export function getLegalDocument(slug: LegalSlug, lang: Lang): LegalDocument {
  return LEGAL_DOCUMENTS_BY_LANG[lang]?.[slug] ?? LEGAL_DOCUMENTS[slug];
}
