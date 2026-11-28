import { describe, expect, test } from "bun:test";

import { isSafePaymentRedirectUrl } from "../../src/modules/storefront/helpers";

describe("isSafePaymentRedirectUrl", () => {
  test("accepts https URLs", () => {
    expect(isSafePaymentRedirectUrl("https://sandbox.hit-pay.com/payment-requests/abc")).toBe(true);
    expect(isSafePaymentRedirectUrl("  https://app.senangpay.my/payment/12345  ")).toBe(true);
  });

  test("rejects javascript, data, file, and external http URLs", () => {
    expect(isSafePaymentRedirectUrl("javascript:alert(1)")).toBe(false);
    expect(isSafePaymentRedirectUrl("data:text/html,<script>alert(1)</script>")).toBe(false);
    expect(isSafePaymentRedirectUrl("file:///etc/passwd")).toBe(false);
    expect(isSafePaymentRedirectUrl("http://evil.example/phish")).toBe(false);
    expect(isSafePaymentRedirectUrl("")).toBe(false);
  });
});
