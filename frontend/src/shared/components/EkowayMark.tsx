export function EkowayMark({ compact = false }: { compact?: boolean }) {
  return (
    <div className={`ekoway-mark ${compact ? "compact" : ""}`} aria-hidden="true">
      <img src="/ekoway/ekoway-logo.jpeg" alt="" decoding="async" />
    </div>
  );
}
