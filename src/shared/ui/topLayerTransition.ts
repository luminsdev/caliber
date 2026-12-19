export const TOP_LAYER_EXIT_FALLBACK_MS = 220;

function canTransitionDisplay(): boolean {
  if (
    typeof CSS === "undefined" ||
    typeof CSS.supports !== "function" ||
    !CSS.supports("transition-behavior", "allow-discrete") ||
    typeof document === "undefined" ||
    !document.body
  ) {
    return false;
  }
  const probe = document.createElement("div");
  probe.style.cssText =
    "transition: display 1s allow-discrete !important; display: block;";
  document.body.appendChild(probe);
  void getComputedStyle(probe).display;
  probe.style.display = "none";
  const supported = getComputedStyle(probe).display === "block";
  probe.remove();
  return supported;
}

export function supportsTopLayerExitTransition(): boolean {
  if (typeof window === "undefined") {
    return false;
  }
  if (
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  ) {
    return false;
  }
  if (typeof CSS === "undefined" || typeof CSS.supports !== "function") {
    return false;
  }
  return CSS.supports("overlay", "auto") && canTransitionDisplay();
}
