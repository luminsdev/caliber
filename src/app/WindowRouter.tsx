import { AppShell } from "./AppShell";
import { MiniShell } from "./windows/MiniShell";
import { PaletteShell } from "./windows/PaletteShell";

function resolveWindowKind(search: string): "main" | "mini" | "palette" {
  const params = new URLSearchParams(search);
  const kind = params.get("window");
  if (kind === "mini" || kind === "palette") {
    return kind;
  }
  return "main";
}

export function WindowRouter() {
  const kind = resolveWindowKind(window.location.search);
  if (kind === "mini") return <MiniShell />;
  if (kind === "palette") return <PaletteShell />;
  return <AppShell />;
}
