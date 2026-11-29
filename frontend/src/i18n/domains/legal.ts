import type { TranslationEntry } from "../types";

export const legalTranslations = {
  /* ---- legal & status pages ---- */
  "legal.lastUpdated": {
    en: "Last updated {date}",
    bm: "Dikemas kini {date}",
    zh: "最后更新：{date}"
  },
  "legal.backToStore": { en: "Back to the store", bm: "Kembali ke kedai", zh: "返回商店" },
  "legal.goHome": { en: "Go to home", bm: "Ke halaman utama", zh: "返回首页" },
  "legal.navLabel": { en: "Store policies", bm: "Polisi kedai", zh: "门店条款与政策" },
  "status.403.eyebrow": { en: "Access restricted", bm: "Akses dihadkan", zh: "访问受限" },
  "status.403.title": {
    en: "You don't have permission to view this page.",
    bm: "Anda tidak mempunyai kebenaran untuk melihat halaman ini.",
    zh: "您没有权限查看此页面。"
  },
  "status.403.message": {
    en: "Your account does not have the access needed for this area. If you think this is a mistake, contact an administrator.",
    bm: "Akaun anda tidak mempunyai akses yang diperlukan untuk bahagian ini. Jika anda rasa ini kesilapan, hubungi pentadbir.",
    zh: "您的账户没有访问此区域的权限。如有疑问，请联系管理员。"
  },
  "status.404.eyebrow": { en: "Page not found", bm: "Halaman tidak ditemui", zh: "找不到页面" },
  "status.404.title": {
    en: "We couldn't find that page.",
    bm: "Kami tidak dapat menemui halaman tersebut.",
    zh: "找不到您要访问的页面。"
  },
  "status.404.message": {
    en: "The address may be incorrect, or the page may have moved.",
    bm: "Alamat mungkin salah, atau halaman ini telah dipindahkan.",
    zh: "网址可能不正确，或该页面已移动。"
  },
  "status.goHome": { en: "Go to home", bm: "Ke halaman utama", zh: "返回首页" },
  "status.browseStore": { en: "Browse the store", bm: "Layari kedai", zh: "浏览商店" }
} as const satisfies Record<string, TranslationEntry>;
