export type ShortcutCaptureResult =
  | { kind: "ignore" }
  | { kind: "cancel" }
  | { kind: "captured"; shortcut: string }
  | { kind: "error"; message: string };

const MODIFIER_KEYS = new Set([
  "Control",
  "Alt",
  "Shift",
  "Meta",
  "OS",
  "AltGraph",
]);

const CODE_KEY_MAP: Readonly<Record<string, string>> = {
  Space: "Space",
  Minus: "Minus",
  Equal: "Equal",
  BracketLeft: "BracketLeft",
  BracketRight: "BracketRight",
  Backslash: "Backslash",
  Semicolon: "Semicolon",
  Quote: "Quote",
  Backquote: "Backquote",
  Comma: "Comma",
  Period: "Period",
  Slash: "Slash",
  Enter: "Enter",
  Tab: "Tab",
  Backspace: "Backspace",
  Delete: "Delete",
  Insert: "Insert",
  Home: "Home",
  End: "End",
  PageUp: "PageUp",
  PageDown: "PageDown",
  ArrowUp: "ArrowUp",
  ArrowDown: "ArrowDown",
  ArrowLeft: "ArrowLeft",
  ArrowRight: "ArrowRight",
};

/**
 * Formats stored or backend shortcut strings for Windows UI display,
 * mapping legacy `Super`/`Meta` modifier labels to `Win`.
 */
export function formatShortcutDisplay(shortcut: string): string {
  return shortcut.replace(/\b(?:Super|Meta)\b/gi, "Win");
}

function normalizeCapturedKey(
  code: string,
  key: string,
): string | null {
  if (/^Key[A-Z]$/.test(code)) {
    return code.slice(3);
  }
  if (/^Digit[0-9]$/.test(code)) {
    return code.slice(5);
  }
  if (/^F(?:[1-9]|1[0-9]|2[0-4])$/.test(code)) {
    return code;
  }
  const mapped = CODE_KEY_MAP[code];
  if (mapped) {
    return mapped;
  }

  if (key === " ") {
    return "Space";
  }
  if (/^[a-zA-Z0-9]$/.test(key)) {
    return key.toUpperCase();
  }
  if (/^F(?:[1-9]|1[0-9]|2[0-4])$/.test(key)) {
    return key;
  }
  return null;
}

export function captureShortcutFromKeyEvent(
  event: Pick<
    KeyboardEvent,
    "ctrlKey" | "altKey" | "shiftKey" | "metaKey" | "code" | "key"
  >,
): ShortcutCaptureResult {
  if (MODIFIER_KEYS.has(event.key)) {
    return { kind: "ignore" };
  }

  const hasModifier =
    event.ctrlKey || event.altKey || event.shiftKey || event.metaKey;

  if (!hasModifier && event.key === "Escape") {
    return { kind: "cancel" };
  }

  if (!hasModifier) {
    return {
      kind: "error",
      message:
        "Include at least one modifier key (Ctrl, Alt, Shift, or Win).",
    };
  }

  const normalizedKey = normalizeCapturedKey(event.code, event.key);
  if (!normalizedKey) {
    return {
      kind: "error",
      message: `Unsupported key "${event.key || event.code}". Press a letter, digit, Space, or function key with a modifier.`,
    };
  }

  const parts: string[] = [];
  if (event.ctrlKey) parts.push("Ctrl");
  if (event.altKey) parts.push("Alt");
  if (event.shiftKey) parts.push("Shift");
  if (event.metaKey) parts.push("Win");
  parts.push(normalizedKey);

  return { kind: "captured", shortcut: parts.join("+") };
}
