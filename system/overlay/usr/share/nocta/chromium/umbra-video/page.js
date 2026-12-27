// Läuft in jeder Seite (D-198).
(() => {
  // Das × am schwebenden Video schließt nur das Fenster: Chromium hält das Video dabei an, wir lassen es
  // weiterlaufen. Pause gibt es im Fenster und in Noctas Leiste.
  const SOON = 400;
  let paused = 0, closed = 0;
  addEventListener("pause", (e) => {
    paused = performance.now();
    if (paused - closed < SOON && !e.target.ended) { closed = 0; e.target.play().catch(() => {}); }
  }, true);
  addEventListener("leavepictureinpicture", (e) => {
    const now = performance.now();
    if (!e.target.paused) closed = now;
    else if (now - paused < SOON && !e.target.ended) e.target.play().catch(() => {});
  }, true);

  // Der Weiter-Pfeil im schwebenden Video erscheint nur, wenn die Seite ihn anbietet. YouTube bekommt ihn
  // immer, sobald es ein nächstes Video gibt. „enterpictureinpicture“ lassen wir weg, sonst öffnet die
  // Seite statt des reinen Videos ihr eigenes Fenster mit allem Drumherum.
  const session = navigator.mediaSession;
  if (!session) return;
  const set = MediaSession.prototype.setActionHandler;
  let next = false;
  MediaSession.prototype.setActionHandler = function setActionHandler(action, handler) {
    if (action === "enterpictureinpicture") return;
    if (action === "nexttrack") next = !!handler;
    return set.call(this, action, handler);
  };
  const button = () => document.querySelector(".ytp-next-button:not([aria-disabled=true])");
  if (/(^|\.)youtube\.com$/.test(location.hostname)) {
    addEventListener("enterpictureinpicture", () => {
      if (!next && button()) set.call(session, "nexttrack", () => button()?.click());
    }, true);
  }
})();
