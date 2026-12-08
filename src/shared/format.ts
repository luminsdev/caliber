export function formatBytes(bytes: number | null | undefined): string {
  if (bytes === null || bytes === undefined || bytes <= 0 || !Number.isFinite(bytes)) {
    return "0 B";
  }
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

export function formatMemoryKb(memoryKb: number): string {
  if (!Number.isFinite(memoryKb) || memoryKb <= 0) {
    return "0 KB";
  }
  if (memoryKb < 1024) {
    return `${Math.round(memoryKb)} KB`;
  }
  const mb = memoryKb / 1024;
  if (mb < 100) {
    return `${mb.toFixed(1)} MB`;
  }
  if (mb < 1024) {
    return `${Math.round(mb)} MB`;
  }
  const gb = mb / 1024;
  return `${gb.toFixed(2)} GB`;
}

export function formatCpuTenths(cpuTenths: number): string {
  if (!Number.isFinite(cpuTenths)) {
    return "0.0%";
  }
  const clamped = Math.max(0, Math.min(1000, cpuTenths));
  return `${(clamped / 10).toFixed(1)}%`;
}
