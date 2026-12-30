import { useEffect, useRef, useState } from "react";

const COPIED_FEEDBACK_MS = 2000;

export interface CopyText {
  /** Text that was copied a moment ago. */
  copiedText: string | null;
  copyError: string | null;
  copy: (text: string) => Promise<void>;
}

export function useCopyText(): CopyText {
  const [copiedText, setCopiedText] = useState<string | null>(null);
  const [copyError, setCopyError] = useState<string | null>(null);
  const timerRef = useRef<number | undefined>(undefined);

  useEffect(() => () => window.clearTimeout(timerRef.current), []);

  const copy = async (text: string) => {
    setCopyError(null);
    try {
      await navigator.clipboard.writeText(text);
      setCopiedText(text);
      window.clearTimeout(timerRef.current);
      timerRef.current = window.setTimeout(
        () => setCopiedText(null),
        COPIED_FEEDBACK_MS,
      );
    } catch {
      setCopyError("Could not copy text to the clipboard.");
    }
  };

  return { copiedText, copyError, copy };
}
