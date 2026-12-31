import { Check, Copy, FolderOpen } from "lucide-react";
import type { CopyText } from "./useCopyText";

const ICON_BUTTON_CLASS =
  "caliber-pressable caliber-btn caliber-btn-icon caliber-btn-quiet caliber-btn-sm";

export function CopyIcon({ copied }: { copied: boolean }) {
  return copied ? (
    <Check
      aria-hidden="true"
      className="h-4 w-4 text-[var(--signal-ok)]"
    />
  ) : (
    <Copy aria-hidden="true" className="h-4 w-4" />
  );
}

/** Announces the result of a copy. Rendered once for a whole list. */
export function CopyFeedback({ copiedText, copyError }: CopyText) {
  return (
    <>
      <p role="status" className="sr-only">
        {copiedText ? "Copied to the clipboard." : ""}
      </p>
      {copyError ? (
        <p role="alert" className="text-[0.875rem] text-[var(--signal-warn)]">
          {copyError}
        </p>
      ) : null}
    </>
  );
}

export interface PathActionsProps {
  name: string;
  path: string;
  isFolder: boolean;
  copyText: CopyText;
  onRevealPath: (path: string) => void;
}

/** The two things that the read-only Space tab offers for a path. */
export function PathActions({
  name,
  path,
  isFolder,
  copyText,
  onRevealPath,
}: PathActionsProps) {
  return (
    <div className="flex gap-1.5">
      <button
        type="button"
        aria-label={`Copy path for ${name}`}
        title="Copy path"
        onClick={() => void copyText.copy(path)}
        className={ICON_BUTTON_CLASS}
      >
        <CopyIcon copied={copyText.copiedText === path} />
      </button>
      <button
        type="button"
        aria-label={isFolder ? `Open ${name} folder` : `Show ${name} in folder`}
        title={
          isFolder ? "Open folder in File Explorer" : "Show in File Explorer"
        }
        onClick={() => onRevealPath(path)}
        className={ICON_BUTTON_CLASS}
      >
        <FolderOpen aria-hidden="true" className="h-4 w-4" />
      </button>
    </div>
  );
}
