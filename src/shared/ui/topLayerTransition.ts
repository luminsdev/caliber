export const TOP_LAYER_EXIT_FALLBACK_MS = 220;

let cachedDisplayTransitionProbe: {
  cssSupports: typeof CSS.supports;
  getComputedStyleFn: typeof window.getComputedStyle;
  supported: boolean;
} | null = null;

function canTransitionDisplay(): boolean {
  if (
    typeof CSS === "undefined" ||
    typeof CSS.supports !== "function" ||
    !CSS.supports("transition-behavior", "allow-discrete") ||
    typeof document === "undefined" ||
    !document.body ||
    typeof window === "undefined"
  ) {
    return false;
  }
  const cssSupports = CSS.supports;
  const getComputedStyleFn = window.getComputedStyle;
  if (
    cachedDisplayTransitionProbe !== null &&
    cachedDisplayTransitionProbe.cssSupports === cssSupports &&
    cachedDisplayTransitionProbe.getComputedStyleFn === getComputedStyleFn
  ) {
    return cachedDisplayTransitionProbe.supported;
  }
  const probe = document.createElement("div");
  probe.style.cssText =
    "transition: display 1s allow-discrete !important; display: block;";
  document.body.appendChild(probe);
  void getComputedStyleFn(probe).display;
  probe.style.display = "none";
  const supported = getComputedStyleFn(probe).display === "block";
  probe.remove();
  cachedDisplayTransitionProbe = {
    cssSupports,
    getComputedStyleFn,
    supported,
  };
  return supported;
}

/** @internal Exposed for unit tests that mock CSS / computed style support. */
export function resetTopLayerExitTransitionCache(): void {
  cachedDisplayTransitionProbe = null;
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
