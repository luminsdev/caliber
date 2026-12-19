(() => {
  const kind = new URLSearchParams(window.location.search).get("window");
  if (kind === "mini" || kind === "palette") {
    document.documentElement.classList.add("window-transparent");
  }

  let theme = "dark";
  try {
    const saved = window.localStorage.getItem("caliber:theme");
    if (saved === "light" || saved === "dark" || saved === "system") {
      theme = saved;
    }
  } catch {
    // Ignore storage access errors and keep dark default.
  }
  const meta = document.querySelector('meta[name="color-scheme"]');
  if (meta) {
    meta.content = theme === "system" ? "light dark" : theme;
  }
})();
