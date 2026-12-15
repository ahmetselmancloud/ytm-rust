// Runs inside music.youtube.com. Only listens to player events: no page observers and no polling, they made the old app stutter.
(() => {
  if (location.hostname !== "music.youtube.com" || window !== top) return;

  const send = message => window.ipc.postMessage(JSON.stringify(message));
  const toggleLyrics = () => send({ kind: "toggle" });

  function iconButton(title, label, drawing, onclick) {
    const button = document.createElement("button");
    button.title = title;
    button.setAttribute("aria-label", label);
    button.style.cssText =
      "width:40px;height:40px;padding:8px;border:0;border-radius:50%;background:none;color:inherit;cursor:pointer;flex:none;opacity:.7";
    button.onmouseenter = () => (button.style.opacity = 1);
    button.onmouseleave = () => (button.style.opacity = 0.7);
    button.onclick = event => {
      event.stopPropagation(); // the player bar itself opens the player page when clicked
      onclick();
    };
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("aria-hidden", "true");
    svg.style.cssText = "display:block;width:24px;height:24px;pointer-events:none";
    const path = document.createElementNS(svg.namespaceURI, "path");
    path.setAttribute("d", drawing);
    path.setAttribute("style", "fill:none;stroke:currentColor;stroke-width:1.7;stroke-linecap:round;stroke-linejoin:round");
    svg.append(path);
    button.append(svg);
    return button;
  }

  const lyricsButton = iconButton(
    "Şarkı sözleri (Ctrl+L)",
    "Şarkı sözleri penceresini aç veya kapat",
    "M4 6h16M4 11h10M4 16h7M19 11v7m0 0a2 2 0 1 1-4 0 2 2 0 0 1 4 0",
    toggleLyrics
  );

  // Themes: the app adds PICKER_CSS and PAGE_CSS in front of this script
  const THEMES = { "": "Orijinal", kadife: "Kadife", plak: "Plak", kutup: "Kutup", konsol: "Konsol", gunduz: "Gündüz" };
  const [, pageSheet] = [PICKER_CSS, PAGE_CSS].map(css => {
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(css);
    document.adoptedStyleSheets.push(sheet);
    return sheet;
  });

  const picker = document.createElement("div");
  picker.id = "tm-picker";
  picker.popover = "auto";
  const heading = document.createElement("h2");
  heading.textContent = "Tema";
  const choices = document.createElement("div");
  picker.append(heading, choices);
  for (const [name, label] of Object.entries(THEMES)) {
    const choice = document.createElement("button");
    choice.dataset.tm = name;
    choice.textContent = label;
    choice.onclick = () => {
      localStorage.setItem("ytm-rust-theme", name);
      applyTheme();
    };
    choices.append(choice);
  }
  const togglePicker = () => {
    if (!picker.isConnected) document.body.append(picker);
    picker.togglePopover();
  };
  const themeButton = iconButton(
    "Tema (Ctrl+T)",
    "Tema seçiciyi aç veya kapat",
    "M12 3a9 9 0 0 0 0 18c2 0 2-1.4 1.4-2.4-.8-1.4 0-2.6 1.6-2.6h2a4 4 0 0 0 4-4c0-5-4-9-9-9ZM7.5 12.5v.01M9 8v.01M14 7v.01M17.5 10.5v.01",
    togglePicker
  );
  // Without this, pressing the button while the picker is open closes it and opens it again
  themeButton.onpointerdown = () => picker.matches(":popover-open") && themeButton.addEventListener("click", event => event.stopImmediatePropagation(), { capture: true, once: true });

  function applyTheme() {
    const saved = localStorage.getItem("ytm-rust-theme");
    const name = saved in THEMES ? saved : "";
    const root = document.documentElement;
    if (name) root.dataset.tm = name;
    else delete root.dataset.tm;
    pageSheet.disabled = !name;
    picker.dataset.tm = name;
    for (const choice of choices.children) choice.setAttribute("aria-pressed", choice.dataset.tm === name);
    const background = name ? getComputedStyle(root).getPropertyValue("--tm-bg").trim() : "#030303";
    send({ kind: "theme", name, background });
  }
  if (document.documentElement) applyTheme();
  else document.addEventListener("readystatechange", applyTheme, { once: true });

  const addThemeButton = () => {
    if (!themeButton.isConnected) document.querySelector("ytmusic-nav-bar #right-content")?.prepend(themeButton);
  };
  for (const type of ["load", "yt-navigate-finish"]) window.addEventListener(type, addThemeButton);

  let lastReport = 0;
  function report(event) {
    const video = event.target;
    if (!(video instanceof HTMLVideoElement)) return;
    const now = performance.now();
    if (event.type === "timeupdate" && now - lastReport < 2000) return;
    lastReport = now;

    if (!lyricsButton.isConnected) document.querySelector("ytmusic-player-bar .right-controls-buttons")?.prepend(lyricsButton);
    addThemeButton();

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
      if (!event.ctrlKey || event.altKey || event.shiftKey) return;
      const action = { KeyL: toggleLyrics, KeyT: togglePicker }[event.code];
      if (!action) return;
      event.preventDefault();
      action();
    },
    true
  );
})();
