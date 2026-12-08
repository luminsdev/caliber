(() => {
  const kind = new URLSearchParams(window.location.search).get("window");
  if (kind === "mini" || kind === "palette") {
    document.documentElement.classList.add("window-transparent");
  }
})();
