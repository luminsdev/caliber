export type HygieneTab = "cleanUp" | "space" | "startup";

/** The tab that a Command Palette or tray link opens, or `null` when the link names none. */
export function hygieneTabForLink(query: string | null): HygieneTab | null {
  if (query === "startup") return "startup";
  if (query === "clean:radar") return "space";
  return query?.startsWith("clean:") ? "cleanUp" : null;
}
