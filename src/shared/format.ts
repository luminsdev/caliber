import type { TameResult } from "@/shared/ipc";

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

export function formatIoRate(
  bytesPerSec: number | null | undefined,
  ready = true,
): string {
  if (!ready) {
    return "—";
  }
  return `${formatBytes(bytesPerSec)}/s`;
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

export function formatTameSummary(
  result: TameResult,
  singlePid?: number,
): string {
  const skippedRestricted =
    result.skippedProtectedCount + result.skippedAccessDeniedCount;

  if (result.appliedCount === 0 && result.skippedAlreadyInStateCount > 0) {
    return result.tamed
      ? `All eligible ${result.targetName} processes are already in Efficiency mode.`
      : `All eligible ${result.targetName} processes are already in normal mode.`;
  }

  if (singlePid !== undefined && result.appliedCount === 1) {
    return result.tamed
      ? `Enabled Efficiency mode for ${result.targetName} (PID ${singlePid}).`
      : `Restored normal priority for ${result.targetName} (PID ${singlePid}).`;
  }

  const procWord = result.appliedCount === 1 ? "process" : "processes";
  const prefix = result.tamed
    ? `Enabled Efficiency mode for ${result.appliedCount} ${result.targetName} ${procWord}`
    : `Restored normal priority for ${result.appliedCount} ${result.targetName} ${procWord}`;

  const notes: string[] = [];
  if (skippedRestricted > 0) {
    notes.push(`${skippedRestricted} read-only/protected skipped`);
  }
  if (result.failedCount > 0) {
    notes.push(`${result.failedCount} failed`);
  }
  return notes.length > 0 ? `${prefix} (${notes.join(", ")}).` : `${prefix}.`;
}
