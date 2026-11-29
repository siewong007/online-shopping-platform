import type { TranslationEntry } from "./types";
import { accountTranslations } from "./domains/account";
import { cartCheckoutTranslations } from "./domains/cartCheckout";
import { commonTranslations } from "./domains/common";
import { landingTranslations } from "./domains/landing";
import { legalTranslations } from "./domains/legal";
import { storefrontTranslations } from "./domains/storefront";
import { supportTranslations } from "./domains/support";

export type { Lang, TranslationEntry } from "./types";

export const translations = {
  ...landingTranslations,
  ...storefrontTranslations,
  ...cartCheckoutTranslations,
  ...accountTranslations,
  ...supportTranslations,
  ...legalTranslations,
  ...commonTranslations
} as const satisfies Record<string, TranslationEntry>;

export type TranslationKey = keyof typeof translations;
