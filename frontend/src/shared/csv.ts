/**
 * CSV cell serializer with spreadsheet formula-injection neutralization (OWASP CSV Injection).
 * Prefixes cells whose first non-whitespace/non-BOM character is =, +, -, @, tab, CR, or LF
 * with a leading apostrophe before RFC 4180 quoting.
 */
export function escapeCsvCell(value: string): string {
  const trimmedStart = value.replace(/^[\uFEFF\s]+/, "");
  const firstVisible = trimmedStart.charAt(0);
  const firstRaw = value.charAt(0);
  const isFormula =
    firstVisible === "=" ||
    firstVisible === "+" ||
    firstVisible === "-" ||
    firstVisible === "@" ||
    firstRaw === "\t" ||
    firstRaw === "\r" ||
    firstRaw === "\n";
  const safe = isFormula ? `'${value}` : value;
  return `"${safe.replaceAll('"', '""')}"`;
}
