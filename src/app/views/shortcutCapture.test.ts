import { describe, expect, it } from "vitest";
import {
  captureShortcutFromKeyEvent,
  formatShortcutDisplay,
} from "./shortcutCapture";

describe("shortcutCapture", () => {
  it("formats legacy Super and Meta labels as Win", () => {
    expect(formatShortcutDisplay("Ctrl+Alt+Shift+Super+K")).toBe(
      "Ctrl+Alt+Shift+Win+K",
    );
    expect(formatShortcutDisplay("Meta+Shift+Space")).toBe("Win+Shift+Space");
    expect(formatShortcutDisplay("Alt+Space")).toBe("Alt+Space");
  });

  it("captures modifier combinations with Win and normalizes codes", () => {
    expect(
      captureShortcutFromKeyEvent({
        ctrlKey: true,
        altKey: true,
        shiftKey: false,
        metaKey: false,
        code: "KeyP",
        key: "p",
      }),
    ).toEqual({ kind: "captured", shortcut: "Ctrl+Alt+P" });

    expect(
      captureShortcutFromKeyEvent({
        ctrlKey: false,
        altKey: false,
        shiftKey: true,
        metaKey: true,
        code: "Space",
        key: " ",
      }),
    ).toEqual({ kind: "captured", shortcut: "Shift+Win+Space" });

    expect(
      captureShortcutFromKeyEvent({
        ctrlKey: true,
        altKey: false,
        shiftKey: false,
        metaKey: false,
        code: "Digit1",
        key: "1",
      }),
    ).toEqual({ kind: "captured", shortcut: "Ctrl+1" });

    expect(
      captureShortcutFromKeyEvent({
        ctrlKey: true,
        altKey: false,
        shiftKey: false,
        metaKey: false,
        code: "Backquote",
        key: "`",
      }),
    ).toEqual({ kind: "captured", shortcut: "Ctrl+Backquote" });
  });

  it("ignores lone modifiers, cancels on Escape, and rejects bare keys", () => {
    expect(
      captureShortcutFromKeyEvent({
        ctrlKey: true,
        altKey: false,
        shiftKey: false,
        metaKey: false,
        code: "ControlLeft",
        key: "Control",
      }),
    ).toEqual({ kind: "ignore" });

    expect(
      captureShortcutFromKeyEvent({
        ctrlKey: false,
        altKey: false,
        shiftKey: false,
        metaKey: false,
        code: "Escape",
        key: "Escape",
      }),
    ).toEqual({ kind: "cancel" });

    expect(
      captureShortcutFromKeyEvent({
        ctrlKey: false,
        altKey: false,
        shiftKey: false,
        metaKey: false,
        code: "KeyK",
        key: "k",
      }),
    ).toEqual({
      kind: "error",
      message:
        "Include at least one modifier key (Ctrl, Alt, Shift, or Win).",
    });
  });
});
