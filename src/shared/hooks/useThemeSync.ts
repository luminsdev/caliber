import { useEffect, useState } from "react";
import type { ThemeMode } from "@/shared/ipc";

function getSystemScheme(): "dark" | "light" {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return "dark";
  }
  return window.matchMedia("(prefers-color-scheme: dark)").matches
    ? "dark"
    : "light";
}

export function useThemeSync(
  theme: ThemeMode | null | undefined,
): "dark" | "light" {
  const [systemScheme, setSystemScheme] = useState<"dark" | "light">(
    getSystemScheme,
  );

  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
      return;
    }
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = (event: MediaQueryListEvent) => {
      setSystemScheme(event.matches ? "dark" : "light");
    };
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, []);

  useEffect(() => {
    if (!theme) return;
    const meta = document.querySelector<HTMLMetaElement>(
      'meta[name="color-scheme"]',
    );
    const content = theme === "system" ? "light dark" : theme;
    if (meta) {
      meta.content = content;
    }
    try {
      window.localStorage.setItem("caliber:theme", theme);
    } catch {
      // Ignore storage access errors in restricted webview contexts.
    }
  }, [theme]);

  return systemScheme;
}
