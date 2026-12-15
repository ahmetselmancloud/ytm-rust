// Runs inside music.youtube.com. Only listens to player events: no page observers and no polling, they made the old app stutter.
(() => {
  if (location.hostname !== "music.youtube.com") return;

  const send = message => window.ipc.postMessage(JSON.stringify(message));
  const toggleLyrics = () => send({ kind: "toggle" });

  const button = document.createElement("button");
  button.title = "Şarkı sözleri (Ctrl+L)";
  button.setAttribute("aria-label", "Şarkı sözleri penceresini aç veya kapat");
  button.style.cssText =
    "width:40px;height:40px;padding:8px;border:0;border-radius:50%;background:none;color:inherit;cursor:pointer;flex:none;opacity:.7";
  button.onmouseenter = () => (button.style.opacity = 1);
  button.onmouseleave = () => (button.style.opacity = 0.7);
  button.onclick = event => {
    event.stopPropagation(); // the player bar itself opens the player page when clicked
    toggleLyrics();
  };
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.style.cssText = "display:block;width:24px;height:24px;pointer-events:none";
  const path = document.createElementNS(svg.namespaceURI, "path");
  path.setAttribute("d", "M4 6h16M4 11h10M4 16h7M19 11v7m0 0a2 2 0 1 1-4 0 2 2 0 0 1 4 0");
  path.setAttribute("style", "fill:none;stroke:currentColor;stroke-width:1.7;stroke-linecap:round");
  svg.append(path);
  button.append(svg);

  let lastReport = 0;
  function report(event) {
    const video = event.target;
    if (!(video instanceof HTMLVideoElement)) return;
    const now = performance.now();
    if (event.type === "timeupdate" && now - lastReport < 2000) return;
    lastReport = now;

    if (!button.isConnected) document.querySelector("ytmusic-player-bar .right-controls-buttons")?.prepend(button);

    const player = document.getElementById("movie_player");
    const data = player?.getVideoData?.();
    if (!data?.video_id) return;
    send({
      kind: "sync",
      id: data.video_id,
      title: data.title ?? "",
      artist: data.author ?? "",
      duration: player.getDuration() || 0,
      position: player.getCurrentTime() || 0,
      playing: !video.paused && event.type !== "waiting",
      rate: video.playbackRate,
      ad: player.classList.contains("ad-showing")
    });
  }
  // Media events do not bubble but can be captured
  for (const type of ["playing", "pause", "waiting", "seeked", "ratechange", "durationchange", "timeupdate"]) {
    document.addEventListener(type, report, true);
  }

  document.addEventListener("fullscreenchange", () => send({ kind: "fullscreen", on: !!document.fullscreenElement }));
  window.addEventListener(
    "keydown",
    event => {
      if (event.ctrlKey && !event.altKey && !event.shiftKey && event.code === "KeyL") {
        event.preventDefault();
        toggleLyrics();
      }
    },
    true
  );
})();
