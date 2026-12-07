export function formatBytes(bytes: number | null): string {
  if (bytes === null || bytes <= 0 || !Number.isFinite(bytes)) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let idx = 0;
  while (value >= 1024 && idx < units.length - 1) {
    value /= 1024;
    idx += 1;
  }
  const formatted = idx === 0 ? String(Math.round(value)) : value.toFixed(1);
  return `${formatted} ${units[idx]}`;
}
