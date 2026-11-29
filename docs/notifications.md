# Notifications & Error Handling

The shared notification and error-reporting system lives in `frontend/src/shared/notifications/`. The rest of the implemented system is recorded in [platform.md](platform.md). In `frontend/src/main.tsx`, `NotificationProvider` wraps `AppErrorBoundary`, `LanguageProvider`, and `App`:

```tsx
<NotificationProvider>
  <AppErrorBoundary>
    <LanguageProvider>
      <App />
    </LanguageProvider>
  </AppErrorBoundary>
</NotificationProvider>
```

`NotificationProvider` owns notification lifecycle, queueing, auto-dismissal, retry locking, deduplication, `registerGlobalNotificationHandlers` (window `error`/`unhandledrejection` + online/offline connectivity notices), and exposes the `useNotifications()` hook. Do not create page-specific toast state.

## Severity & Presentation (`SEVERITY_CONFIG`)

| Severity | Use | Default behavior |
|---|---|---|
| `info` | Neutral progress, instructions, or status | Temporary `toast` |
| `success` | Confirmed completed action | Temporary `toast` |
| `warning` | Attention needed, work may continue | Longer `toast` |
| `error` | Operation failed | Persistent `toast` |
| `critical` | Availability, integrity, security, or core UI failure | Persistent `banner` |

Choose presentation intentionally: `toast` for non-blocking feedback, `inline` or `field` beside the affected form/section, `banner` for connectivity/session/payment-return conditions, and `modal` only for critical blocking conditions.

```tsx
const { notify, notifyError, dismiss, clearScope } = useNotifications();

notify({
  severity: "success",
  title: "Changes saved",
  message: "Your changes are available now.",
  scope: "product-editor",
  dedupeKey: "product-saved"
});

try {
  await saveProduct(input);
} catch (error) {
  notifyError(error, {
    operation: "save-product",
    scope: "product-editor",
    presentation: "inline",
    retry: { label: "Try saving again", run: () => saveProduct(input) }
  });
}

// Clear local feedback when leaving the editor; global notices remain.
clearScope("product-editor");
```

Only provide `retry` when repeating the operation is safe; the store prevents concurrent retry clicks, and backend mutations must remain idempotent.

## Errors, Logging & Reference IDs

`notifyError` delegates to `reportError` and `normalizeError` (`frontend/src/shared/notifications/errors.ts`), which map known API error codes in `ERROR_MESSAGE_MAP` (including auth, validation, payment activation, and `TURNSTILE_REQUIRED` / `TURNSTILE_FAILED` / `TURNSTILE_UNAVAILABLE`) to safe user copy.

- Never put raw exception messages, stacks, endpoints, tokens, request headers, SQL text, or submitted values into `title`, `message`, or `details`.
- Technical diagnostics stay in the dev console or pass to `configureErrorReporter`:

```ts
configureErrorReporter((normalized, context) => {
  monitoring.capture(normalized.technicalDetails, {
    referenceId: normalized.referenceId,
    code: normalized.code,
    operation: context?.operation
  });
});
```

## Validation & Accessibility

- Use `normalizeError(error).fieldErrors` to map server validation errors onto known inputs (`aria-invalid`, `aria-describedby`, and focus/scroll to the first invalid field).
- Ignore unknown field names rather than turning them into selectors or raw HTML.
- Give repeated conditions a stable `dedupeKey` and `scope`. `NotificationBox` provides severity icons, borders, ARIA roles, keyboard dismiss/retry controls, forced-color support, and reduced-motion styles.
