import { memo, useState } from "react";
import { AppWindow, Shield, Terminal } from "lucide-react";
import { cn } from "@/shared/ui/cn";

const SYSTEM_PROCESS_NAMES = new Set([
  "system",
  "registry",
  "memory compression",
  "smss.exe",
  "csrss.exe",
  "wininit.exe",
  "services.exe",
  "lsass.exe",
  "svchost.exe",
  "winlogon.exe",
  "dwm.exe",
  "fontdrvhost.exe",
  "securityhealthservice.exe",
  "ntoskrnl.exe",
]);

const TERMINAL_PROCESS_NAMES = new Set([
  "cmd.exe",
  "powershell.exe",
  "pwsh.exe",
  "conhost.exe",
  "wt.exe",
  "windowsterminal.exe",
  "bash.exe",
  "sh.exe",
  "wsl.exe",
  "wslhost.exe",
  "node.exe",
  "bun.exe",
  "deno.exe",
  "python.exe",
  "pythonw.exe",
  "cargo.exe",
  "rustc.exe",
  "git.exe",
  "ssh.exe",
  "go.exe",
  "java.exe",
  "dotnet.exe",
]);

function resolveFallbackKind(
  name: string,
  protectedProcess?: boolean,
): "system" | "terminal" | "app" {
  const lower = name.trim().toLowerCase();
  if (protectedProcess || SYSTEM_PROCESS_NAMES.has(lower)) {
    return "system";
  }
  if (TERMINAL_PROCESS_NAMES.has(lower)) {
    return "terminal";
  }
  return "app";
}

export interface ProcessIconProps {
  name: string;
  iconSrc?: string | null;
  protectedProcess?: boolean;
  size?: "sm" | "md";
  className?: string;
}

export const ProcessIcon = memo(function ProcessIcon({
  name,
  iconSrc,
  protectedProcess,
  size = "sm",
  className,
}: ProcessIconProps) {
  const [failedSrc, setFailedSrc] = useState<string | null>(null);
  const showImage = Boolean(iconSrc) && iconSrc !== failedSrc;
  const fallbackKind = resolveFallbackKind(name, protectedProcess);

  const frameClass = size === "md" ? "h-7 w-7 rounded-lg" : "h-6 w-6 rounded-md";
  const imgSize = size === "md" ? 18 : 16;
  const imgClass = size === "md" ? "h-[18px] w-[18px]" : "h-4 w-4";
  const glyphClass = size === "md" ? "h-4 w-4" : "h-3.5 w-3.5";

  return (
    <span
      aria-hidden="true"
      className={cn(
        "inline-flex shrink-0 items-center justify-center overflow-hidden border border-[var(--border-subtle)]/80 bg-[var(--well)]/70 select-none",
        frameClass,
        className,
      )}
    >
      {showImage && iconSrc ? (
        <img
          src={iconSrc}
          alt=""
          width={imgSize}
          height={imgSize}
          draggable={false}
          decoding="async"
          onError={() => setFailedSrc(iconSrc)}
          className={cn("object-contain", imgClass)}
        />
      ) : fallbackKind === "system" ? (
        <Shield className={cn("text-[var(--ink-muted)]", glyphClass)} />
      ) : fallbackKind === "terminal" ? (
        <Terminal className={cn("text-[var(--ink-muted)]", glyphClass)} />
      ) : (
        <AppWindow className={cn("text-[var(--ink-muted)]", glyphClass)} />
      )}
    </span>
  );
});
