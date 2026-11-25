const MYR_CURRENCY_FORMATTER = new Intl.NumberFormat("en-MY", {
  style: "currency",
  currency: "MYR",
  maximumFractionDigits: 2
});

const ORDER_DATE_FORMATTER = new Intl.DateTimeFormat("en-MY", {
  month: "short",
  day: "numeric",
  hour: "numeric",
  minute: "2-digit"
});

export function currencyFromCents(value: number): string {
  return MYR_CURRENCY_FORMATTER.format(value / 100).replace(/\u00a0/g, " ");
}

export function parseApiTimestamp(value: string): Date {
  const trimmed = value.trim();
  const normalizedValue = trimmed.includes("T") ? trimmed : trimmed.replace(" ", "T");
  const withFullOffset = normalizedValue.replace(/([+-]\d{2})$/, "$1:00");
  return new Date(withFullOffset.replace(/(\.\d{3})\d+/, "$1"));
}

export function formatOrderDate(value: string): string {
  const date = parseApiTimestamp(value);

  if (Number.isNaN(date.getTime())) {
    return value;
  }

  return ORDER_DATE_FORMATTER.format(date);
}

export function formatRelativeTime(value: string): string {
  const date = parseApiTimestamp(value);

  if (Number.isNaN(date.getTime())) {
    return value;
  }

  const diffMinutes = Math.round((Date.now() - date.getTime()) / 60000);

  if (diffMinutes < 1) {
    return "just now";
  }
  if (diffMinutes < 60) {
    return `${diffMinutes}m ago`;
  }

  const diffHours = Math.round(diffMinutes / 60);
  if (diffHours < 24) {
    return `${diffHours}h ago`;
  }

  const diffDays = Math.round(diffHours / 24);
  return `${diffDays}d ago`;
}
