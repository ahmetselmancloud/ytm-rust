// Runs inside music.youtube.com. Only listens to player events: no page observers and no polling, they made the old app stutter.
(() => {
  if (location.hostname !== "music.youtube.com" || window !== top) return;

  const send = message => window.ipc.postMessage(JSON.stringify(message));
  const toggleLyrics = () => send({ kind: "toggle" });
  const toggleMini = () => send({ kind: "mini" });

  // The app reopened the last song: it stays silent until the user clicks, presses a key or uses the media controls.
  // The page itself starts the song, and sometimes an advert or the song again much later
  let silent = START_PAUSED && !sessionStorage.getItem("ytm-rust-started");
  sessionStorage.setItem("ytm-rust-started", "1");
  const allowSound = () => (silent = false);
  if (silent) {
    for (const type of ["pointerdown", "keydown"]) window.addEventListener(type, allowSound, { capture: true, once: true });
    for (const type of ["play", "playing"]) document.addEventListener(type, event => silent && event.target.pause(), true);
    const session = navigator.mediaSession;
    const setHandler = session.setActionHandler.bind(session);
    session.setActionHandler = (action, handler) =>
      setHandler(action, handler && (details => {
        allowSound();
        handler(details);
      }));
  }

  // English by default. Every text is kept with its Turkish version, so the language can change while a song plays
  const texts = [];
  let turkish = false;
  const say = (english, inTurkish) => (turkish ? inTurkish : english);
  function write(node, property, english, inTurkish) {
    texts.push(() => (node[property] = say(english, inTurkish)));
    node[property] = english;
    return node;
  }

  function iconButton(title, label, drawing, onclick) {
    const button = document.createElement("button");
    write(button, "title", ...title);
    write(button, "ariaLabel", ...label);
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
    ["Lyrics (Ctrl+L)", "Şarkı sözleri (Ctrl+L)"],
    ["Open or close the lyrics window", "Şarkı sözleri penceresini aç veya kapat"],
    "M4 6h16M4 11h10M4 16h7M19 11v7m0 0a2 2 0 1 1-4 0 2 2 0 0 1 4 0",
    toggleLyrics
  );

  const miniButton = iconButton(
    ["Mini player (Ctrl+M)", "Mini oynatıcı (Ctrl+M)"],
    ["Open or close the mini player", "Mini oynatıcıyı aç veya kapat"],
    "M5 5h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2M12 12h5.5v3.5H12z",
    toggleMini
  );

  // Settings panel: the app adds SETTINGS_CSS, PAGE_CSS and START_PAUSED in front of this script
  const THEMES = {
    "": ["Original", "Orijinal"],
    kadife: ["Velvet", "Kadife"],
    plak: ["Vinyl", "Plak"],
    kutup: ["Polar", "Kutup"],
    konsol: ["Console", "Konsol"],
    gunduz: ["Daylight", "Gündüz"]
  };
  const [, pageSheet] = [SETTINGS_CSS, PAGE_CSS].map(css => {
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(css);
    document.adoptedStyleSheets.push(sheet);
    return sheet;
  });

  function element(tag, properties = {}, ...children) {
    const node = Object.assign(document.createElement(tag), properties);
    node.append(...children);
    return node;
  }

  const choices = element("div", { className: "tm-themes" });
  for (const [name, label] of Object.entries(THEMES)) {
    const choice = write(element("button"), "textContent", ...label);
    choice.dataset.tm = name;
    choice.onclick = () => {
      localStorage.setItem("ytm-rust-theme", name);
      applyTheme();
    };
    choices.append(choice);
  }

  // One row per setting: title, note and control
  function row(title, control, text) {
    const note = element("small");
    if (text) write(note, "textContent", ...text);
    return { control, note, row: element("label", {}, element("span", {}, write(element("strong"), "textContent", ...title), note), control) };
  }
  function toggle(name, title, text) {
    const control = element("input", { type: "checkbox" });
    control.setAttribute("role", "switch");
    control.onchange = () => send({ kind: "set", name, on: control.checked });
    return row(title, control, text);
  }
  const toggles = {
    resume: toggle("resume", ["Continue where you left off", "Kaldığın yerden devam"], ["Opens with your last song, paused", "Açılışta son şarkı duraklatılmış olarak hazır bekler"]),
    background: toggle("background", ["Keep playing when closed", "Kapatınca çalmaya devam et"], ["Reopen it from the icon next to the clock", "Pencere kapanır, saatin yanındaki simgeden açılır"]),
    autostart: toggle("autostart", ["Start with Windows", "Windows ile başlat"], ["Waits as an icon next to the clock", "Pencere açılmadan, saatin yanındaki simgede bekler"]),
    shortcuts: toggle("shortcuts", ["Shortcuts that work everywhere", "Her yerde çalışan kısayollar"]),
    downloads: toggle("downloads", ["Download to this PC", "Bilgisayara indirme"])
  };

  const sleepChoice = element("select");
  sleepChoice.append(write(element("option", { value: 0 }), "textContent", "Off", "Kapalı"));
  for (const minutes of [15, 30, 45, 60, 90]) {
    sleepChoice.append(write(element("option", { value: minutes }), "textContent", `${minutes} minutes`, `${minutes} dakika`));
  }
  sleepChoice.append(write(element("option", { value: -1 }), "textContent", "End of this song", "Şarkı bitince"));
  sleepChoice.onchange = () => send({ kind: "sleep", minutes: +sleepChoice.value });
  const sleep = row(["Sleep timer", "Uyku zamanlayıcısı"], sleepChoice);

  const languageChoice = element("select", {}, element("option", { value: "en", textContent: "English" }), element("option", { value: "tr", textContent: "Türkçe" }));
  languageChoice.onchange = () => send({ kind: "language", name: languageChoice.value });
  const language = row(["Language", "Dil"], languageChoice, ["YouTube Music follows your Google account", "YouTube Music, Google hesabının dilini kullanır"]);

  const fontSize = element("output");
  const fontButton = (textContent, label, step) => {
    const button = element("button", { textContent, onclick: () => send({ kind: "font", step }) });
    write(button, "title", ...label);
    return write(button, "ariaLabel", ...label);
  };
  const font = element(
    "div",
    { className: "tm-row" },
    write(element("strong"), "textContent", "Lyrics text size", "Söz yazı boyutu"),
    element("span", { className: "tm-step" }, fontButton("−", ["Smaller lyrics", "Sözleri küçült"], -2), fontSize, fontButton("+", ["Larger lyrics", "Sözleri büyüt"], 2))
  );

  const version = element("span");
  const updateButton = element("button", { hidden: true, onclick: () => send({ kind: "update" }) });
  const releases = { href: "https://github.com/ahmetselmancloud/ytm-rust/releases", target: "_blank" };
  const panel = element(
    "div",
    { id: "tm-settings", popover: "auto" },
    element("section", {}, write(element("h2"), "textContent", "Theme", "Tema"), choices),
    element("section", {}, language.row, sleep.row, font, ...Object.values(toggles).map(setting => setting.row)),
    element("footer", {}, version, updateButton, write(element("a", releases), "textContent", "Release notes", "Sürüm notları"))
  );
  write(panel, "ariaLabel", "Settings", "Ayarlar");

  let stopAtEnd = false;
  // Called by the app. `downloads` is missing when the downloader is not installed
  window.ytmRustSettings = settings => {
    turkish = settings.language === "tr";
    for (const update of texts) update();
    languageChoice.value = settings.language;
    for (const [name, { control, row }] of Object.entries(toggles)) {
      row.hidden = settings[name] == null;
      control.checked = settings[name];
    }
    toggles.downloads.note.textContent = settings.failed
      ? say("The downloader could not start. Try switching it on again.", "İndirici başlatılamadı. Tekrar açmayı dene.")
      : say("Adds download buttons next to songs", "Şarkıların yanına indirme düğmeleri ekler");
    toggles.shortcuts.note.textContent = settings.taken.length
      ? say("Used by another program: Ctrl+Alt+ ", "Başka bir program kullandığı için çalışmayan: Ctrl+Alt+ ") + settings.taken.join(", ")
      : say("With Ctrl+Alt: P play, ← → song, Page Up/Down volume, L like", "Ctrl+Alt ile: P oynat, ← → şarkı, Page Up/Down ses, L beğen");

    const { minutes, until } = settings.sleep;
    stopAtEnd = minutes < 0;
    sleepChoice.value = minutes;
    const time = new Date(until).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
    sleep.note.textContent = minutes > 0 ? say(`Music stops at ${time}`, `Müziğin duracağı saat: ${time}`) : say("Stops the music by itself", "Müziği kendiliğinden durdurur");

    fontSize.textContent = settings.font;
    version.textContent = `YTM Rust ${settings.version}`;
    updateButton.hidden = !settings.update;
    updateButton.disabled = settings.updating === "busy";
    updateButton.textContent = 
      { busy: say("Downloading…", "İndiriliyor…"), failed: say("Failed, try again", "Olmadı, tekrar dene") }[settings.updating] ??
      say(`Update to ${settings.update}`, `${settings.update} sürümüne güncelle`);
    settingsButton.classList.toggle("tm-news", !!settings.update);
  };

  const togglePanel = () => {
    if (!panel.isConnected) document.body.append(panel);
    panel.togglePopover();
  };
  const settingsButton = iconButton(
    ["Settings (Ctrl+T)", "Ayarlar (Ctrl+T)"],
    ["Open or close the settings", "Ayarları aç veya kapat"],
    "M4 7h9M17 7h3M4 17h3M11 17h9M15 4.8a2.2 2.2 0 1 1 0 4.4 2.2 2.2 0 0 1 0-4.4M9 14.8a2.2 2.2 0 1 1 0 4.4 2.2 2.2 0 0 1 0-4.4",
    togglePanel
  );
  // Without this, pressing the button while the panel is open closes it and opens it again
  settingsButton.onpointerdown = () => panel.matches(":popover-open") && settingsButton.addEventListener("click", event => event.stopImmediatePropagation(), { capture: true, once: true });

  function applyTheme() {
    const saved = localStorage.getItem("ytm-rust-theme");
    const name = saved in THEMES ? saved : "";
    const root = document.documentElement;
    if (name) root.dataset.tm = name;
    else delete root.dataset.tm;
    pageSheet.disabled = !name;
    panel.dataset.tm = name;
    for (const choice of choices.children) choice.setAttribute("aria-pressed", choice.dataset.tm === name);
    const background = name ? getComputedStyle(root).getPropertyValue("--tm-bg").trim() : "#030303";
    send({ kind: "theme", name, background });
  }
  if (document.documentElement) applyTheme();
  else document.addEventListener("readystatechange", applyTheme, { once: true });

  const addSettingsButton = () => {
    if (!settingsButton.isConnected) document.querySelector("ytmusic-nav-bar #right-content")?.prepend(settingsButton);
  };
  for (const type of ["load", "yt-navigate-finish"]) window.addEventListener(type, addSettingsButton);

  // Called by the app for the mini player, the global shortcuts and the tray menu
  window.ytmRustPlay = action => {
    allowSound();
    const bar = document.querySelector("ytmusic-player-bar");
    const buttons = { toggle: "#play-pause-button", next: ".next-button", previous: ".previous-button", like: "ytmusic-like-button-renderer button" };
    if (buttons[action]) return bar?.querySelector(buttons[action])?.click();
    const slider = bar?.querySelector("#volume-slider");
    if (!slider) return;
    slider.value = Math.max(0, Math.min(100, slider.value + (action === "louder" ? 5 : -5)));
    slider.dispatchEvent(new CustomEvent("change", { bubbles: true }));
  };

  let lastReport = 0;
  function report(event) {
    const video = event.target;
    if (!(video instanceof HTMLVideoElement)) return;
    const player = document.getElementById("movie_player");
    // Just before the end, because the player cannot be stopped while it loads the next song
    if (stopAtEnd && video.duration - video.currentTime < 0.6 && !player?.classList.contains("ad-showing")) {
      stopAtEnd = false;
      player?.pauseVideo();
      send({ kind: "sleep", minutes: 0 });
    }
    const now = performance.now();
    if (event.type === "timeupdate" && now - lastReport < 2000) return;
    lastReport = now;

    if (!lyricsButton.isConnected) document.querySelector("ytmusic-player-bar .right-controls-buttons")?.prepend(lyricsButton, miniButton);
    addSettingsButton();

    const data = player?.getVideoData?.();
    if (!data?.video_id) return;
    send({
      kind: "sync",
      id: data.video_id,
      title: data.title ?? "",
      artist: data.author ?? "",
      list: player.getPlaylistId?.() ?? "",
      art: navigator.mediaSession.metadata?.artwork?.at(-1)?.src ?? "",
      liked: document.querySelector("ytmusic-player-bar ytmusic-like-button-renderer")?.getAttribute("like-status") === "LIKE",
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
  // Liking a song is no media event. The page needs a moment to show the new state
  document.addEventListener("click", event => {
    const video = document.querySelector("video");
    if (video && event.target.closest?.("ytmusic-like-button-renderer")) setTimeout(() => report({ type: "like", target: video }), 400);
  });

  send({ kind: "ready" });
  document.addEventListener("fullscreenchange", () => send({ kind: "fullscreen", on: !!document.fullscreenElement }));
  window.addEventListener(
    "keydown",
    event => {
      if (!event.ctrlKey || event.altKey || event.shiftKey) return;
      const action = { KeyL: toggleLyrics, KeyM: toggleMini, KeyT: togglePanel }[event.code];
      if (!action) return;
      event.preventDefault();
      action();
    },
    true
  );
})();
