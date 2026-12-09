const EM_DASH = "—";
const BYTES_PER_GIB = 1_073_741_824;

function normalizeZero(value: number): number {
  return Object.is(value, -0) ? 0 : value;
}

export function formatPercent(
  value: number | null | undefined,
  digits = 0,
): string {
  if (value == null || !Number.isFinite(value)) {
    return EM_DASH;
  }
  const safeDigits = Math.max(0, Math.min(4, Math.trunc(digits)));
  const clamped = Math.min(100, Math.max(0, value));
  const rounded = normalizeZero(Number(clamped.toFixed(safeDigits)));
  return `${rounded.toFixed(safeDigits)}%`;
}

export function formatFrequencyGhz(mhz: number | null | undefined): string {
  if (mhz == null || !Number.isFinite(mhz) || mhz <= 0) {
    return EM_DASH;
  }
  const ghz = mhz / 1000;
  if (!Number.isFinite(ghz)) {
    return EM_DASH;
  }
  return `${normalizeZero(ghz).toFixed(2)} GHz`;
}

export function formatBytesGb(bytes: number | null | undefined): string {
  if (bytes == null || !Number.isFinite(bytes) || bytes < 0) {
    return EM_DASH;
  }
  const gb = bytes / BYTES_PER_GIB;
  if (!Number.isFinite(gb)) {
    return EM_DASH;
  }
  return `${normalizeZero(gb).toFixed(1)} GB`;
}

export function formatTemperature(celsius: number | null | undefined): string {
  if (celsius == null || !Number.isFinite(celsius)) {
    return EM_DASH;
  }
  const rounded = normalizeZero(Math.round(celsius));
  if (!Number.isFinite(rounded)) {
    return EM_DASH;
  }
  return `${rounded}°C`;
}

export function formatWatts(watts: number | null | undefined): string {
  if (watts == null || !Number.isFinite(watts) || watts < 0) {
    return EM_DASH;
  }
  return `${normalizeZero(watts).toFixed(1)} W`;
}

export function formatClockMhz(mhz: number | null | undefined): string {
  if (mhz == null || !Number.isFinite(mhz) || mhz <= 0) {
    return EM_DASH;
  }
  const rounded = normalizeZero(Math.round(mhz));
  if (!Number.isFinite(rounded)) {
    return EM_DASH;
  }
  return `${rounded} MHz`;
}

export function formatFps(fps: number | null | undefined): string {
  if (fps == null || !Number.isFinite(fps) || fps < 0) {
    return EM_DASH;
  }
  const rounded = normalizeZero(Math.round(fps));
  if (!Number.isFinite(rounded)) {
    return EM_DASH;
  }
  return `${rounded} FPS`;
}

export function formatFrameTimeMs(ms: number | null | undefined): string {
  if (ms == null || !Number.isFinite(ms) || ms < 0) {
    return EM_DASH;
  }
  return `${normalizeZero(ms).toFixed(1)} ms`;
}

export function formatUptime(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds < 0) {
    return EM_DASH;
  }
  const totalSeconds = Math.floor(seconds);
  if (!Number.isFinite(totalSeconds)) {
    return EM_DASH;
  }
  const days = Math.floor(totalSeconds / 86_400);
  const hours = Math.floor((totalSeconds % 86_400) / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);

  if (days > 0) {
    return `${days}d ${hours}h ${minutes}m`;
  }
  if (hours > 0) {
    return `${hours}h ${minutes}m`;
  }
  if (minutes > 0) {
    return `${minutes}m`;
  }
  return `${totalSeconds}s`;
}
