import { useEffect, useState, type RefObject } from "react";

export interface UseTableWindowOptions {
  itemCount: number;
  rowHeight: number;
  overscan?: number;
  scrollRef: RefObject<HTMLElement | null>;
}

export interface TableWindow {
  startIndex: number;
  endIndex: number;
  topSpacerPx: number;
  bottomSpacerPx: number;
}

const DEFAULT_VIEWPORT_HEIGHT = 560;

export function useTableWindow({
  itemCount,
  rowHeight,
  overscan = 6,
  scrollRef,
}: UseTableWindowOptions): TableWindow {
  const [metrics, setMetrics] = useState({
    scrollTop: 0,
    viewportHeight: DEFAULT_VIEWPORT_HEIGHT,
  });

  const hasItems = itemCount > 0;
  const [prevHasItems, setPrevHasItems] = useState(hasItems);
  if (hasItems !== prevHasItems) {
    setPrevHasItems(hasItems);
    if (!hasItems) {
      setMetrics((prev) =>
        prev.scrollTop === 0 ? prev : { ...prev, scrollTop: 0 },
      );
    }
  }

  useEffect(() => {
    if (!hasItems) return;
    const el = scrollRef.current;
    if (!el) return;

    let cancelled = false;
    let rafId: number | null = null;

    const sync = () => {
      if (cancelled) return;
      const nextScrollTop = el.scrollTop;
      const nextViewportHeight =
        el.clientHeight > 0 ? el.clientHeight : DEFAULT_VIEWPORT_HEIGHT;
      setMetrics((prev) =>
        prev.scrollTop === nextScrollTop &&
        prev.viewportHeight === nextViewportHeight
          ? prev
          : {
              scrollTop: nextScrollTop,
              viewportHeight: nextViewportHeight,
            },
      );
    };

    el.addEventListener("scroll", sync, { passive: true });

    let observer: ResizeObserver | null = null;
    if (typeof ResizeObserver !== "undefined") {
      observer = new ResizeObserver(sync);
      observer.observe(el);
    }

    if (
      typeof window !== "undefined" &&
      typeof window.requestAnimationFrame === "function"
    ) {
      rafId = window.requestAnimationFrame(sync);
    } else {
      queueMicrotask(sync);
    }

    return () => {
      cancelled = true;
      el.removeEventListener("scroll", sync);
      observer?.disconnect();
      if (
        rafId !== null &&
        typeof window !== "undefined" &&
        typeof window.cancelAnimationFrame === "function"
      ) {
        window.cancelAnimationFrame(rafId);
      }
    };
  }, [scrollRef, hasItems]);

  const safeCount = Math.max(0, itemCount);
  if (safeCount === 0) {
    return { startIndex: 0, endIndex: 0, topSpacerPx: 0, bottomSpacerPx: 0 };
  }

  const safeRowHeight = Math.max(1, rowHeight);
  const totalHeight = safeCount * safeRowHeight;
  const maxScrollTop = Math.max(0, totalHeight - metrics.viewportHeight);
  const clampedScrollTop = Math.min(
    Math.max(0, metrics.scrollTop),
    maxScrollTop,
  );

  const startIndex = Math.max(
    0,
    Math.min(
      safeCount,
      Math.floor(clampedScrollTop / safeRowHeight) - overscan,
    ),
  );
  const endIndex = Math.max(
    startIndex,
    Math.min(
      safeCount,
      Math.ceil((clampedScrollTop + metrics.viewportHeight) / safeRowHeight) +
        overscan,
    ),
  );

  return {
    startIndex,
    endIndex,
    topSpacerPx: startIndex * safeRowHeight,
    bottomSpacerPx: Math.max(0, (safeCount - endIndex) * safeRowHeight),
  };
}
