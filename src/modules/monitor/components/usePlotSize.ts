import { useEffect, useState, type RefObject } from "react";
import type { PlotSize } from "../chartGeometry";

const INITIAL_SIZE: PlotSize = { width: 720, height: 288 };

/** Tracks an element's size in CSS pixels, so grid rules can land on whole pixels. */
export function usePlotSize(ref: RefObject<HTMLElement | null>): PlotSize {
  const [size, setSize] = useState(INITIAL_SIZE);

  useEffect(() => {
    const element = ref.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => {
      if (!entry) return;
      const width = Math.round(entry.contentRect.width);
      const height = Math.round(entry.contentRect.height);
      if (width <= 0 || height <= 0) return;
      setSize((previous) =>
        previous.width === width && previous.height === height
          ? previous
          : { width, height },
      );
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [ref]);

  return size;
}
