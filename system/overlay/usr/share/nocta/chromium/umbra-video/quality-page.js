// Seite von YouTube: kennt die Qualitätsstufen und schaltet um. Geredet wird über Ereignisse mit quality.js.
(() => {
  const player = () => document.getElementById("movie_player");
  const tell = () => {
    const p = player();
    if (!document.pictureInPictureElement || !p?.getAvailableQualityLevels) return;
    const names = new Map((p.getAvailableQualityData?.() ?? []).map((q) => [q.quality, q.qualityLabel]));
    const levels = p.getAvailableQualityLevels().map((id) => ({ id, label: names.get(id) ?? "" }));
    const detail = JSON.stringify({ levels, current: p.getPlaybackQuality?.() ?? "" });
    document.dispatchEvent(new CustomEvent("umbra-quality", { detail }));
  };
  // Beim nächsten Video und nach dem Umschalten gelten andere Werte
  for (const e of ["enterpictureinpicture", "loadedmetadata", "playing", "resize"]) addEventListener(e, tell, true);
  document.addEventListener("umbra-quality-set", ({ detail }) => player()?.setPlaybackQualityRange?.(detail, detail));
})();
