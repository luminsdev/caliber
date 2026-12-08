import { lazy, Suspense } from "react";

const AppShell = lazy(() =>
  import("./AppShell").then((module) => ({ default: module.AppShell })),
);
const MiniShell = lazy(() =>
  import("./windows/MiniShell").then((module) => ({
    default: module.MiniShell,
  })),
);
const PaletteShell = lazy(() =>
  import("./windows/PaletteShell").then((module) => ({
    default: module.PaletteShell,
  })),
);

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

  return (
    <Suspense fallback={null}>
      {kind === "mini" ? (
        <MiniShell />
      ) : kind === "palette" ? (
        <PaletteShell />
      ) : (
        <AppShell />
      )}
    </Suspense>
  );
}
