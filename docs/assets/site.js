/* sdeck-plus website behaviour. Progressive enhancement only: every page is
   complete without this file. No dependencies, no tracking, no network. */
(function () {
  "use strict";

  var doc = document;
  var root = doc.documentElement;

  /* ---------- Old documentation addresses ---------- */
  /* The long docs.html is split into one page per topic. This table says where
     each old anchor went, as "old id": "page.html#new-id"; an id that is not
     listed stays where it is. It acts only on a page whose <body> carries
     data-forward, so it is off until that page asks for it. */
  /* forward:begin */
  var MOVED = {
    "install": "install.html#install",
    "install-title": "install.html#install",
    "install-details": "install.html#install",
    "requirements": "install.html#requirements",
    "devices": "models.html#devices",
    "devices-title": "models.html#devices",
    "device-models": "models.html#device-models",
    "device-plus": "models.html#device-plus",
    "device-plus-xl": "models.html#device-plus-xl",
    "device-classic": "models.html#device-classic",
    "device-xl": "models.html#device-xl",
    "device-mini": "models.html#device-mini",
    "device-neo": "models.html#device-neo",
    "device-virtual": "models.html#device-virtual",
    "device-detection": "models.html#device-detection",
    "device-data": "models.html#device-data",
    "device-registry": "development.html#device-registry",
    "configuration": "controls.html#configuration",
    "configuration-title": "controls.html#configuration",
    "getting-around": "controls.html#getting-around",
    "studio-editor": "controls.html#studio-editor",
    "configure": "controls.html#configure",
    "autosave": "controls.html#autosave",
    "first-run": "controls.html#first-run",
    "controls-and-actions": "controls.html#controls-and-actions",
    "page-return": "controls.html#page-return",
    "multi-action": "controls.html#multi-action",
    "live-information": "controls.html#live-information",
    "touch-strip": "controls.html#touch-strip",
    "merged-sections": "controls.html#merged-sections",
    "profiles-pages-folders": "controls.html#profiles-pages-folders",
    "sidebar": "controls.html#sidebar",
    "page-names": "controls.html#page-names",
    "automatic-switching": "controls.html#automatic-switching",
    "appearance": "controls.html#appearance",
    "button-text": "controls.html#button-text",
    "connection-status": "troubleshooting.html#connection-status",
    "obs-studio": "obs-plugins.html#obs-studio",
    "plugins": "obs-plugins.html#plugins",
    "plugin-remove": "obs-plugins.html#plugin-remove",
    "plugin-images": "obs-plugins.html#plugin-images",
    "plugin-presets": "obs-plugins.html#plugin-presets",
    "virtual-deck": "virtual-deck.html#virtual-deck",
    "touchscreen-data": "development.html#touchscreen-data",
    "data-tray-lifecycle": "development.html#data-tray-lifecycle",
    "development": "development.html#development",
    "development-title": "development.html#development",
    "dev-checks": "development.html#dev-checks",
    "dev-screenshots": "development.html#dev-screenshots",
    "dev-simulated": "development.html#dev-simulated",
    "dev-virtual-deck": "development.html#dev-virtual-deck",
    "dev-device-checks": "development.html#dev-device-checks",
    "dev-event-api": "development.html#dev-event-api",
    "dev-plugins": "development.html#dev-plugins",
    "dev-code": "development.html#dev-code"
  };
  /* forward:end */
  function forwardOldAddress() {
    if (!doc.body.hasAttribute("data-forward")) return false;
    var old = location.hash.slice(1);
    if (!Object.prototype.hasOwnProperty.call(MOVED, old)) return false;
    var parts = MOVED[old].split("#");
    /* replace() keeps the back button working; the query (theme) travels along. */
    location.replace(parts[0] + location.search + (parts[1] ? "#" + parts[1] : ""));
    return true;
  }
  if (forwardOldAddress()) return;
  window.addEventListener("hashchange", forwardOldAddress);

  var motionQuery = window.matchMedia ? window.matchMedia("(prefers-reduced-motion: reduce)") : null;
  var darkQuery = window.matchMedia ? window.matchMedia("(prefers-color-scheme: dark)") : null;

  function reducedMotion() { return !!(motionQuery && motionQuery.matches); }
  function qs(selector, context) { return (context || doc).querySelector(selector); }
  function qsa(selector, context) { return Array.prototype.slice.call((context || doc).querySelectorAll(selector)); }

  var liveRegion = qs("#live-status");
  function announce(message) {
    if (!liveRegion) return;
    liveRegion.textContent = "";
    window.setTimeout(function () { liveRegion.textContent = message; }, 40);
  }

  /* ---------- Theme ---------- */
  var THEME_KEY = "sdeck-plus-theme";
  function effectiveTheme() {
    var forced = root.getAttribute("data-theme");
    if (forced === "light" || forced === "dark") return forced;
    return darkQuery && darkQuery.matches ? "dark" : "light";
  }
  function syncThemeButtons() {
    var next = effectiveTheme() === "dark" ? "light" : "dark";
    qsa(".theme-toggle").forEach(function (button) {
      var label = "Switch to " + next + " theme";
      button.setAttribute("aria-label", label);
      button.setAttribute("title", label);
    });
  }
  qsa(".theme-toggle").forEach(function (button) {
    button.addEventListener("click", function () {
      var next = effectiveTheme() === "dark" ? "light" : "dark";
      root.setAttribute("data-theme", next);
      try { window.localStorage.setItem(THEME_KEY, next); } catch (e) { /* not persisted */ }
      syncThemeButtons();
      announce((next === "dark" ? "Dark" : "Light") + " theme");
    });
  });
  if (darkQuery) {
    var onSchemeChange = function () { syncThemeButtons(); };
    if (darkQuery.addEventListener) darkQuery.addEventListener("change", onSchemeChange);
    else if (darkQuery.addListener) darkQuery.addListener(onSchemeChange);
  }
  syncThemeButtons();

  /* ---------- Mobile navigation ---------- */
  var menuButton = qs(".menu-toggle");
  var siteNav = qs("#site-nav");
  function setMenu(open) {
    if (!menuButton || !siteNav) return;
    menuButton.setAttribute("aria-expanded", open ? "true" : "false");
    menuButton.setAttribute("aria-label", open ? "Close menu" : "Open menu");
    siteNav.classList.toggle("is-open", open);
  }
  if (menuButton && siteNav) {
    menuButton.addEventListener("click", function () {
      setMenu(menuButton.getAttribute("aria-expanded") !== "true");
    });
    siteNav.addEventListener("click", function (event) {
      if (event.target.closest("a")) setMenu(false);
    });
    doc.addEventListener("keydown", function (event) {
      if (event.key === "Escape" && menuButton.getAttribute("aria-expanded") === "true") {
        setMenu(false);
        menuButton.focus();
      }
    });
  }

  /* ---------- Copy buttons on code blocks ---------- */
  function fallbackCopy(text) {
    var area = doc.createElement("textarea");
    area.value = text;
    area.setAttribute("readonly", "");
    area.style.position = "fixed";
    area.style.opacity = "0";
    doc.body.appendChild(area);
    area.select();
    var ok = false;
    try { ok = doc.execCommand("copy"); } catch (e) { ok = false; }
    doc.body.removeChild(area);
    return ok;
  }
  function copyText(text) {
    if (navigator.clipboard && window.isSecureContext) {
      return navigator.clipboard.writeText(text).then(function () { return true; }, function () { return fallbackCopy(text); });
    }
    return Promise.resolve(fallbackCopy(text));
  }
  var COPY_ICON = '<svg aria-hidden="true"><use href="#i-copy"/></svg><span>Copy</span>';
  var COPIED_ICON = '<svg aria-hidden="true"><use href="#i-check"/></svg><span>Copied</span>';
  qsa(".code-block").forEach(function (block) {
    if (!qs("pre > code", block) || qs(".copy-btn", block)) return;
    var button = doc.createElement("button");
    button.type = "button";
    button.className = "copy-btn";
    button.setAttribute("aria-label", "Copy code to clipboard");
    button.innerHTML = COPY_ICON;
    block.classList.add("has-copy");
    block.appendChild(button);
  });
  /* Delegated, so it keeps working when the filter re-renders cards. */
  doc.addEventListener("click", function (event) {
    var button = event.target.closest(".copy-btn");
    if (!button) return;
    var code = qs("pre > code", button.parentNode);
    if (!code) return;
    copyText(code.textContent).then(function (ok) {
      if (ok) {
        button.classList.add("is-copied");
        button.innerHTML = COPIED_ICON;
        announce("Copied to clipboard");
      } else {
        var range = doc.createRange();
        range.selectNodeContents(code);
        var selection = window.getSelection();
        selection.removeAllRanges();
        selection.addRange(range);
        announce("Copy is unavailable; the code is selected, press Ctrl+C");
      }
      window.setTimeout(function () {
        button.classList.remove("is-copied");
        button.innerHTML = COPY_ICON;
      }, 2000);
    });
  });

  /* ---------- Lightbox ---------- */
  var lightbox = qs("#lightbox");
  var zoomLinks = qsa("a.zoom");
  if (lightbox && typeof lightbox.showModal === "function" && zoomLinks.length) {
    var lbImage = qs("#lb-img", lightbox);
    var lbCaption = qs("#lb-caption", lightbox);
    var lbCount = qs("#lb-count", lightbox);
    var lbIndex = 0;
    var lbTrigger = null;
    var showShot = function (index) {
      lbIndex = (index + zoomLinks.length) % zoomLinks.length;
      var link = zoomLinks[lbIndex];
      var thumb = qs("img", link);
      lbImage.src = link.getAttribute("href");
      lbImage.alt = thumb ? thumb.alt : "";
      lbCaption.textContent = link.getAttribute("data-caption") || (thumb ? thumb.alt : "");
      lbCount.textContent = (lbIndex + 1) + " / " + zoomLinks.length;
    };
    zoomLinks.forEach(function (link, index) {
      link.setAttribute("aria-haspopup", "dialog");
      link.addEventListener("click", function (event) {
        if (event.metaKey || event.ctrlKey || event.shiftKey || event.button === 1) return;
        event.preventDefault();
        lbTrigger = link;
        showShot(index);
        if (!lightbox.open) lightbox.showModal();
        var closeButton = qs('[data-lb="close"]', lightbox);
        if (closeButton) closeButton.focus();
      });
    });
    lightbox.addEventListener("click", function (event) {
      var action = event.target.closest("[data-lb]");
      if (action) {
        var kind = action.getAttribute("data-lb");
        if (kind === "close") lightbox.close();
        else showShot(lbIndex + (kind === "next" ? 1 : -1));
        return;
      }
      if (event.target === lightbox) lightbox.close();
    });
    lightbox.addEventListener("keydown", function (event) {
      if (event.key === "ArrowRight") { event.preventDefault(); showShot(lbIndex + 1); }
      else if (event.key === "ArrowLeft") { event.preventDefault(); showShot(lbIndex - 1); }
      else if (event.key === "Home") { event.preventDefault(); showShot(0); }
      else if (event.key === "End") { event.preventDefault(); showShot(zoomLinks.length - 1); }
    });
    lightbox.addEventListener("close", function () {
      lbImage.removeAttribute("src");
      /* After the browser's own focus restoration, return focus to the thumbnail. */
      if (lbTrigger) window.setTimeout(function () { lbTrigger.focus(); }, 0);
    });
  }

  /* ---------- Interactive Stream Deck + ---------- */
  var device = qs("#device");
  if (device) initDevice(device);

  function initDevice(deviceEl) {
    var caption = qs("#device-caption");
    var capKind = qs(".caption-kind", caption);
    var capTitle = qs(".caption-title", caption);
    var capDesc = qs(".caption-desc", caption);
    var capList = qs(".caption-list", caption);
    var capHint = qs(".caption-hint", caption);
    var defaultHint = capHint ? capHint.textContent : "";
    var strip = qs("#strip", deviceEl);
    var zones = qsa(".zone", deviceEl);
    var pageLabel = qs('[data-live="strip-page"]', deviceEl);
    var state = {
      pinned: null,
      volume: 65, volumeDir: 1,
      brightness: 80, brightnessDir: 1,
      playing: true, track: 0, output: 0, recording: false,
      page: 0
    };
    var tracks = ["Midnight Drive · The Example Band", "Open Roads · Demo Ensemble", "Low Light · Placeholder Trio"];
    var outputs = ["Speakers", "Headset", "HDMI"];

    function famColor(fam) { return "var(--fam-" + (fam || "media") + ")"; }

    function describe(ctl, hint) {
      if (!ctl || !ctl.getAttribute("data-title")) return;
      qsa(".ctl.is-active", deviceEl).forEach(function (el) { if (el !== ctl) el.classList.remove("is-active"); });
      ctl.classList.add("is-active");
      caption.style.setProperty("--tone-text", famColor(ctl.getAttribute("data-fam")));
      capKind.textContent = ctl.getAttribute("data-kind");
      capTitle.textContent = ctl.getAttribute("data-title");
      capDesc.textContent = ctl.getAttribute("data-desc");
      capList.innerHTML = "";
      (ctl.getAttribute("data-ex") || "").split("|").forEach(function (item) {
        if (!item) return;
        var li = doc.createElement("li");
        li.textContent = item;
        capList.appendChild(li);
      });
      if (capHint) capHint.textContent = hint || defaultHint;
    }

    function press(el) {
      el.classList.add("is-pressed");
      window.setTimeout(function () { el.classList.remove("is-pressed"); }, 180);
    }

    /* Touch strip pages: page 1 is the static markup, page 2 is rendered here. */
    var page1 = zones.map(function (zone) {
      return {
        fam: zone.getAttribute("data-fam"), kind: zone.getAttribute("data-kind"), title: zone.getAttribute("data-title"),
        desc: zone.getAttribute("data-desc"), ex: zone.getAttribute("data-ex"), label: zone.getAttribute("aria-label")
      };
    });
    var page2 = [
      { fam: "obs", title: "OBS state", desc: "OBS state shows recording, streaming and the current scene.", ex: "Select a scene on Tap|Toggle streaming on Hold|Names must match OBS", icon: "i-scene", value: "Studio", cap: "OBS scene" },
      { fam: "load", title: "CPU", desc: "Bars turn amber and red under load.", ex: "Readings sit beside the icon, with no tile behind them|The binding's action still runs", icon: "i-cpu", meterKey: "cpu" },
      { fam: "load", title: "Memory", desc: "Memory usage, drawn over the section's own image.", ex: "Each section shows information for its Tap or Hold binding", icon: "i-memory", value: "41%", meter: 41 },
      { fam: "system", title: "Temperature", desc: "Temperature bars turn amber and red under load.", ex: "Flick, swipes and whole-strip gestures cannot show information", icon: "i-thermo", value: "52°C", meter: 52 }
    ];
    var cpu = 23;

    function meterHTML(value, live, tone) {
      return '<span class="meter"><span' + (live ? ' data-live="' + live + '"' : "") +
        ' style="--v: ' + value + '%' + (tone ? "; --tone: " + tone : "") + '"></span></span>';
    }
    function zoneHTML(index) {
      var icon, body;
      if (state.page === 0) {
        if (index === 0) {
          icon = state.volume === 0 ? "i-mute" : "i-speaker";
          body = '<span class="zone-value" data-live="volume">' + state.volume + "%</span>" + meterHTML(state.volume, "volume-bar");
        } else if (index === 1) {
          icon = "i-cloud";
          body = '<span class="zone-value">18°</span><span class="zone-cap">Lisbon</span>';
        } else if (index === 2) {
          icon = state.playing ? "i-music" : "i-stop";
          body = '<span class="marquee"><span class="marquee-track">' + tracks[state.track] + "</span></span>" +
            '<span class="zone-cap">' + (state.playing ? "Now playing" : "Paused") + "</span>";
        } else {
          icon = "i-sun";
          body = '<span class="zone-value" data-live="brightness">' + state.brightness + "%</span>" + meterHTML(state.brightness, "brightness-bar");
        }
      } else {
        var z = page2[index];
        icon = z.icon;
        if (z.meterKey === "cpu") body = '<span class="zone-value" data-live="cpu2">' + cpu + "%</span>" + meterHTML(cpu, "cpu2-bar", loadTone(cpu));
        else if (z.meter !== undefined) body = '<span class="zone-value">' + z.value + "</span>" + meterHTML(z.meter, null);
        else body = '<span class="zone-value">' + z.value + '</span><span class="zone-cap">' + z.cap + "</span>";
      }
      return '<svg class="zone-icon" aria-hidden="true"><use href="#' + icon + '"/></svg><span class="zone-body">' + body + "</span>";
    }
    function renderZone(index) {
      var zone = zones[index];
      if (state.page === 0) {
        var p = page1[index];
        zone.setAttribute("data-fam", p.fam); zone.setAttribute("data-title", p.title);
        zone.setAttribute("data-desc", p.desc); zone.setAttribute("data-ex", p.ex);
        zone.setAttribute("aria-label", p.label);
      } else {
        var z = page2[index];
        zone.setAttribute("data-fam", z.fam); zone.setAttribute("data-title", z.title);
        zone.setAttribute("data-desc", z.desc); zone.setAttribute("data-ex", z.ex);
        zone.setAttribute("aria-label", "Touch section " + (index + 1) + ": " + z.title.toLowerCase());
      }
      zone.classList.toggle("is-paused", state.page === 0 && index === 2 && !state.playing);
      zone.innerHTML = zoneHTML(index);
      if (state.page === 0 && index === 2) startMarquee();
    }
    function setPage(page) {
      if (page < 0 || page > 1 || page === state.page) return;
      var focused = doc.activeElement;
      state.page = page;
      zones.forEach(function (_, i) { renderZone(i); });
      var prev = qs('[data-strip="prev"]', deviceEl);
      var next = qs('[data-strip="next"]', deviceEl);
      prev.hidden = page === 0;
      next.hidden = page === 1;
      if (focused === prev && prev.hidden) next.focus();
      if (focused === next && next.hidden) prev.focus();
      if (pageLabel) pageLabel.textContent = "Touch page " + (page + 1) + " / 2";
      if (!reducedMotion()) {
        strip.classList.remove("is-paging-next", "is-paging-prev");
        void strip.offsetWidth;
        strip.classList.add(page === 1 ? "is-paging-next" : "is-paging-prev");
      }
      describe(zones[0], "Touch page " + (page + 1) + " of 2. Swipe or use the edge arrows.");
      announce("Touch page " + (page + 1) + " of 2");
    }

    /* Now playing marquee: scrolls only when the title does not fit. */
    function startMarquee() {
      var marquee = qs(".marquee", zones[2]);
      if (!marquee) return;
      var track = qs(".marquee-track", marquee);
      marquee.classList.remove("is-scrolling");
      if (reducedMotion() || !state.playing) return;
      if (marquee.scrollWidth > marquee.clientWidth + 2) {
        var text = track.textContent;
        track.innerHTML = "<span>" + text + '</span><span aria-hidden="true">' + text + "</span>";
        marquee.classList.add("is-scrolling");
      }
    }
    startMarquee();

    /* Clock key: real local time. */
    var clockEl = qs('[data-live="clock"]', deviceEl);
    var dateEl = qs('[data-live="date"]', deviceEl);
    function tick() {
      var now = new Date();
      var hh = String(now.getHours()).padStart(2, "0");
      var mm = String(now.getMinutes()).padStart(2, "0");
      if (clockEl) clockEl.textContent = hh + ":" + mm;
      if (dateEl) dateEl.textContent = now.toLocaleDateString("en-US", { weekday: "short" }) + " " + now.getDate();
    }
    tick();
    window.setInterval(tick, 10000);

    /* CPU key: a demonstration random walk; static under reduced motion. */
    function loadTone(value) { return value >= 80 ? "var(--dev-red)" : value >= 60 ? "var(--dev-amber)" : "var(--dev-green)"; }
    function renderCpu() {
      var text = qs('[data-live="cpu"]', deviceEl);
      var bar = qs('[data-live="cpu-bar"]', deviceEl);
      if (text) text.textContent = cpu + "%";
      if (bar) { bar.style.setProperty("--v", cpu + "%"); bar.style.setProperty("--tone", loadTone(cpu)); }
      var text2 = qs('[data-live="cpu2"]', deviceEl);
      var bar2 = qs('[data-live="cpu2-bar"]', deviceEl);
      if (text2) text2.textContent = cpu + "%";
      if (bar2) { bar2.style.setProperty("--v", cpu + "%"); bar2.style.setProperty("--tone", loadTone(cpu)); }
    }
    if (!reducedMotion()) {
      window.setInterval(function () {
        if (doc.hidden) return;
        var step = Math.round((Math.random() - 0.45) * 22);
        cpu = Math.min(94, Math.max(6, cpu + step));
        renderCpu();
      }, 1800);
    }

    function setBrightness() {
      deviceEl.style.setProperty("--dev-bright", String(0.45 + 0.55 * state.brightness / 100));
      if (state.page === 0) renderZone(3);
    }

    /* Key behaviours that mirror the configured demo actions. */
    function keyAction(key) {
      var label = key.getAttribute("aria-label") || "";
      if (label.indexOf("Key 4") === 0) {
        state.recording = !state.recording;
        key.classList.toggle("is-recording", state.recording);
        return state.recording ? "Recording started (demonstration)." : "Recording stopped (demonstration).";
      }
      if (label.indexOf("Key 5") === 0) {
        state.playing = !state.playing;
        qs(".key-face use", key).setAttribute("href", state.playing ? "#i-play" : "#i-stop");
        qs(".key-label", key).textContent = state.playing ? "Play" : "Paused";
        if (state.page === 0) renderZone(2);
        return state.playing ? "Playing: the title scrolls again." : "Paused: the title stays still and greys out.";
      }
      if (label.indexOf("Key 6") === 0) {
        state.output = (state.output + 1) % outputs.length;
        qs('[data-live="output"]', key).textContent = outputs[state.output];
        return "Rotated to " + outputs[state.output] + ".";
      }
      return null;
    }

    function dialAction(dial) {
      var kind = dial.getAttribute("data-dial");
      var knob = qs(".knob", dial);
      var dir = 1;
      var hint = null;
      if (kind === "volume") {
        if (state.volume >= 100) state.volumeDir = -1;
        if (state.volume <= 0) state.volumeDir = 1;
        dir = state.volumeDir;
        state.volume = Math.max(0, Math.min(100, state.volume + 5 * dir));
        if (state.page === 0) renderZone(0);
        hint = (dir > 0 ? "Turned clockwise" : "Turned counterclockwise") + " · volume " + state.volume + "%";
      } else if (kind === "brightness") {
        if (state.brightness >= 100) state.brightnessDir = -1;
        if (state.brightness <= 10) state.brightnessDir = 1;
        dir = state.brightnessDir;
        state.brightness = Math.max(10, Math.min(100, state.brightness + 10 * dir));
        setBrightness();
        hint = (dir > 0 ? "Turned clockwise" : "Turned counterclockwise") + " · brightness " + state.brightness + "%";
      } else if (kind === "track") {
        state.track = (state.track + 1) % tracks.length;
        if (state.page === 0) renderZone(2);
        hint = "Turned clockwise · next track";
      } else {
        hint = "Turned clockwise · scrolled down";
      }
      var rot = (parseFloat(knob.style.getPropertyValue("--rot")) || 0) + 30 * dir;
      knob.style.setProperty("--rot", rot + "deg");
      dial.classList.add("is-turning");
      window.setTimeout(function () { dial.classList.remove("is-turning"); }, 320);
      return hint;
    }

    var swiped = false;
    deviceEl.addEventListener("click", function (event) {
      var ctl = event.target.closest(".ctl");
      if (!ctl || !deviceEl.contains(ctl)) return;
      var stripNav = ctl.getAttribute("data-strip");
      if (stripNav) { setPage(state.page + (stripNav === "next" ? 1 : -1)); return; }
      if (swiped) { swiped = false; return; }
      var hint = null;
      if (ctl.classList.contains("dial")) hint = dialAction(ctl);
      else if (ctl.classList.contains("key")) { press(ctl); hint = keyAction(ctl); }
      else if (ctl.classList.contains("zone")) press(ctl);
      state.pinned = ctl;
      describe(ctl, hint);
    });
    deviceEl.addEventListener("mouseover", function (event) {
      var ctl = event.target.closest(".ctl");
      if (ctl && ctl.getAttribute("data-title")) describe(ctl);
    });
    deviceEl.addEventListener("focusin", function (event) {
      var ctl = event.target.closest(".ctl");
      if (ctl && ctl.getAttribute("data-title")) describe(ctl);
    });
    deviceEl.addEventListener("mouseleave", function () {
      if (state.pinned && deviceEl.contains(state.pinned)) describe(state.pinned);
    });

    /* Arrow keys move between the controls in reading order. */
    deviceEl.addEventListener("keydown", function (event) {
      var keys = ["ArrowRight", "ArrowDown", "ArrowLeft", "ArrowUp", "Home", "End"];
      if (keys.indexOf(event.key) < 0) return;
      var controls = qsa(".ctl", deviceEl).filter(function (el) { return !el.hidden; });
      var index = controls.indexOf(doc.activeElement);
      if (index < 0) return;
      event.preventDefault();
      if (event.key === "Home") index = 0;
      else if (event.key === "End") index = controls.length - 1;
      else if (event.key === "ArrowRight" || event.key === "ArrowDown") index = (index + 1) % controls.length;
      else index = (index - 1 + controls.length) % controls.length;
      controls[index].focus();
    });

    /* Swipe on the strip: left shows the next touch page, right the previous. */
    var startX = null;
    strip.addEventListener("pointerdown", function (event) { startX = event.clientX; });
    strip.addEventListener("pointerup", function (event) {
      if (startX === null) return;
      var dx = event.clientX - startX;
      startX = null;
      if (Math.abs(dx) > 36) {
        swiped = true;
        window.setTimeout(function () { swiped = false; }, 50);
        setPage(state.page + (dx < 0 ? 1 : -1));
      }
    });
    strip.addEventListener("pointercancel", function () { startX = null; });

    setBrightness();
    renderCpu();
  }

  /* ---------- Plugin SDK page: filter, scroll-spy, collapsible TOC ---------- */
  var searchInput = qs("#doc-search");
  var toc = qs("#toc");
  if (toc) initToc(toc);
  if (searchInput) initSearch(searchInput);

  function initToc(tocEl) {
    var narrow = window.matchMedia ? window.matchMedia("(max-width: 960px)") : null;
    if (narrow && narrow.matches) tocEl.open = false;
    tocEl.addEventListener("click", function (event) {
      if (event.target.closest("a") && narrow && narrow.matches) tocEl.open = false;
    });
    var links = qsa("a[href^='#']", tocEl);
    var targets = links.map(function (link) { return doc.getElementById(link.getAttribute("href").slice(1)); });
    var ticking = false;
    function update() {
      ticking = false;
      var line = (parseFloat(getComputedStyle(root).getPropertyValue("--header-h")) || 64) + 120;
      /* The last section that reached the line, or else the first one shown. */
      var current = -1;
      targets.forEach(function (target, i) {
        if (!target || target.hidden || target.offsetParent === null) return;
        if (target.getBoundingClientRect().top <= line) current = i;
      });
      if (current < 0) current = targets.findIndex(function (target) { return target && !target.hidden; });
      links.forEach(function (link, i) {
        link.classList.toggle("is-current", i === current);
        if (i === current) link.setAttribute("aria-current", "location");
        else link.removeAttribute("aria-current");
      });
      var toTop = qs(".to-top");
      if (toTop) toTop.classList.toggle("is-visible", window.scrollY > 900);
    }
    window.addEventListener("scroll", function () {
      if (!ticking) { ticking = true; window.requestAnimationFrame(update); }
    }, { passive: true });
    window.addEventListener("resize", update);
    update();
  }

  function initSearch(input) {
    var content = qs("#doc-content");
    var status = qs("#search-status");
    var empty = qs("#no-results");
    var cards = qsa(".card", content).map(function (card) {
      var section = card.closest(".doc-section");
      var title = section && qs("h2", section);
      var heading = title ? title.textContent : "";
      return { el: card, html: card.innerHTML, text: (card.textContent + " " + heading).toLowerCase().replace(/\s+/g, " ") };
    });
    var tocLinks = toc ? qsa("a[href^='#']", toc) : [];
    var timer = null;

    function escapeRegExp(s) { return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"); }
    function highlight(el, words) {
      if (!words.length) return;
      var pattern = new RegExp("(" + words.map(escapeRegExp).join("|") + ")", "gi");
      var walker = doc.createTreeWalker(el, NodeFilter.SHOW_TEXT, {
        acceptNode: function (node) {
          if (!node.nodeValue.trim() || node.parentNode.closest("button, pre")) return NodeFilter.FILTER_REJECT;
          return NodeFilter.FILTER_ACCEPT;
        }
      });
      var nodes = [];
      while (walker.nextNode()) nodes.push(walker.currentNode);
      nodes.forEach(function (node) {
        pattern.lastIndex = 0;
        if (!pattern.test(node.nodeValue)) return;
        var span = doc.createElement("span");
        span.innerHTML = node.nodeValue.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(pattern, "<mark>$1</mark>");
        node.parentNode.replaceChild(span, node);
      });
    }

    function apply() {
      var query = input.value.trim().toLowerCase();
      var words = query ? query.split(/\s+/) : [];
      var shown = 0;
      cards.forEach(function (card) {
        var match = words.every(function (w) { return card.text.indexOf(w) >= 0; });
        card.el.innerHTML = card.html;
        card.el.hidden = !match;
        if (match) {
          shown += 1;
          if (query.length >= 2) highlight(card.el, words);
        }
      });
      qsa(".doc-group", content).forEach(function (group) {
        group.hidden = !qsa(".card", group).some(function (c) { return !c.hidden; });
      });
      qsa(".doc-section", content).forEach(function (section) {
        section.hidden = !qsa(".card", section).some(function (c) { return !c.hidden; });
      });
      tocLinks.forEach(function (link) {
        var target = doc.getElementById(link.getAttribute("href").slice(1));
        var hidden = !target || target.hidden || !!target.closest("[hidden]");
        link.classList.toggle("is-filtered", hidden);
      });
      if (empty) empty.hidden = shown !== 0;
      if (status) {
        status.textContent = query
          ? (shown === 0 ? "No sections match “" + input.value.trim() + "”." : shown + " of " + cards.length + " sections match “" + input.value.trim() + "”.")
          : "";
      }
      window.dispatchEvent(new Event("scroll"));
    }

    input.addEventListener("input", function () {
      window.clearTimeout(timer);
      timer = window.setTimeout(apply, 90);
    });
    input.addEventListener("keydown", function (event) {
      if (event.key === "Escape" && input.value) { event.preventDefault(); input.value = ""; apply(); }
      if (event.key === "Enter") {
        event.preventDefault();
        var first = cards.filter(function (c) { return !c.el.hidden; })[0];
        if (first) {
          first.el.setAttribute("tabindex", "-1");
          first.el.scrollIntoView({ behavior: reducedMotion() ? "auto" : "smooth", block: "start" });
          first.el.focus({ preventScroll: true });
        }
      }
    });
    doc.addEventListener("keydown", function (event) {
      var tag = (event.target.tagName || "").toLowerCase();
      if (event.key === "/" && tag !== "input" && tag !== "textarea" && !event.target.isContentEditable) {
        event.preventDefault();
        input.focus();
      }
    });
    var initial = /[?&]q=([^&#]*)/.exec(location.search);
    if (initial) {
      try { input.value = decodeURIComponent(initial[1].replace(/\+/g, " ")); } catch (e) { input.value = ""; }
      apply();
    }
  }

  /* ---------- Documentation pages (body.guide-page) ---------- */
  /* Folded details with "Open all", links that open the fold they point into,
     the page navigation, and one search over every documentation page. */
  if (doc.body.classList.contains("guide-page")) initGuide();

  function initGuide() {
    var article = qs(".guide-article");
    if (!article) return;
    /* What the reader searched for, handed to the page a result leads to. */
    var FIND_KEY = "sdeck-plus-find";

    function element(tag, className, text) {
      var made = doc.createElement(tag);
      if (className) made.className = className;
      if (text) made.textContent = text;
      return made;
    }

    /* Open all, per section. */
    qsa(".folds", article).forEach(function (group) {
      var head = qs(".folds-head", group);
      var folds = qsa("details.more", group);
      var section = group.closest("section");
      var question = section && qs("h2", section);
      if (!head || !folds.length) return;
      var button = element("button", "open-all");
      button.type = "button";
      function allOpen() { return folds.every(function (fold) { return fold.open; }); }
      function label() {
        var text = allOpen() ? "Close all" : "Open all";
        button.textContent = text;
        button.setAttribute("aria-label", text + " details" + (question ? ": " + question.textContent : ""));
      }
      button.addEventListener("click", function () {
        var open = !allOpen();
        folds.forEach(function (fold) { fold.open = open; });
        label();
      });
      folds.forEach(function (fold) { fold.addEventListener("toggle", label); });
      head.appendChild(button);
      label();
    });

    /* Printing shows every answer. */
    var openedForPrint = [];
    window.addEventListener("beforeprint", function () {
      openedForPrint = qsa("details.more", article).filter(function (fold) { return !fold.open; });
      openedForPrint.forEach(function (fold) { fold.open = true; });
    });
    window.addEventListener("afterprint", function () {
      openedForPrint.forEach(function (fold) { fold.open = false; });
    });

    /* Links into folded text. */
    function targetOf(hash) {
      if (hash.length < 2) return null;
      try { return doc.getElementById(decodeURIComponent(hash.slice(1))); } catch (e) { return null; }
    }
    function reveal(target, behavior) {
      for (var node = target; node; node = node.parentElement) {
        if (node.tagName === "DETAILS") node.open = true;
      }
      target.scrollIntoView({ behavior: behavior || "auto", block: "start" });
    }
    function unmark() {
      qsa("mark.hit", article).forEach(function (mark) {
        var parent = mark.parentNode;
        parent.replaceChild(doc.createTextNode(mark.textContent), mark);
        parent.normalize();
      });
    }
    /* Wraps every occurrence of the words in <mark>, as text, never as HTML. */
    function markWords(scope, words) {
      var walker = doc.createTreeWalker(scope, NodeFilter.SHOW_TEXT);
      var nodes = [];
      while (walker.nextNode()) {
        if (!walker.currentNode.parentNode.closest("button, svg")) nodes.push(walker.currentNode);
      }
      nodes.forEach(function (node) {
        var rest = node;
        while (rest) {
          var lower = rest.nodeValue.toLowerCase();
          var at = -1;
          var length = 0;
          words.forEach(function (word) {
            var found = lower.indexOf(word);
            if (found >= 0 && (at < 0 || found < at || (found === at && word.length > length))) {
              at = found;
              length = word.length;
            }
          });
          if (at < 0) return;
          var hit = rest.splitText(at);
          rest = hit.splitText(length);
          var mark = element("mark", "hit", hit.nodeValue);
          hit.parentNode.replaceChild(mark, hit);
        }
      });
    }
    /* Arriving at a search result: open it, show the words, move focus there. */
    function follow(target, words, behavior) {
      unmark();
      reveal(target, behavior);
      if (target !== article) markWords(target, words);
      var focus = target.tagName === "DETAILS" ? qs("summary", target) : qs("h2, h1", target) || target;
      if (focus.tagName !== "SUMMARY") focus.setAttribute("tabindex", "-1");
      focus.focus({ preventScroll: true });
      target.classList.remove("flash");
      void target.offsetWidth;
      if (target !== article) target.classList.add("flash");
    }

    window.addEventListener("hashchange", function () {
      var target = targetOf(location.hash);
      if (target) reveal(target);
    });
    /* A second click on the same link fires no hashchange: open the fold again. */
    doc.addEventListener("click", function (event) {
      var link = event.target.closest("a[href]");
      if (!link || !link.hash || link.hash !== location.hash || link.pathname !== location.pathname) return;
      var target = targetOf(link.hash);
      if (target) window.setTimeout(function () { reveal(target); }, 0);
    });

    /* Page navigation: lists beside the text on wide screens, closed boxes above
       it on narrow ones. */
    var toc = qs(".guide-toc");
    [[qs(".guide-pages"), "(max-width: 900px)"], [toc, "(max-width: 1100px)"]].forEach(function (pair) {
      var list = pair[0];
      if (!list || !window.matchMedia) return;
      var narrow = window.matchMedia(pair[1]);
      var fit = function () { list.open = !narrow.matches; };
      fit();
      if (narrow.addEventListener) narrow.addEventListener("change", fit);
      list.addEventListener("click", function (event) {
        if (event.target.closest("a") && narrow.matches) list.open = false;
      });
    });

    var tocLinks = toc ? qsa("a[href^='#']", toc) : [];
    var toTop = qs(".to-top");
    var ticking = false;
    function spy() {
      ticking = false;
      var line = (parseFloat(getComputedStyle(root).getPropertyValue("--header-h")) || 64) + 120;
      var current = 0;
      tocLinks.forEach(function (link, i) {
        var target = targetOf(link.getAttribute("href"));
        if (target && target.getBoundingClientRect().top <= line) current = i;
      });
      tocLinks.forEach(function (link, i) {
        if (i === current) link.setAttribute("aria-current", "location");
        else link.removeAttribute("aria-current");
      });
      if (toTop) toTop.classList.toggle("is-visible", window.scrollY > 900);
    }
    window.addEventListener("scroll", function () {
      if (!ticking) { ticking = true; window.requestAnimationFrame(spy); }
    }, { passive: true });
    window.addEventListener("resize", spy);

    var input = qs("#guide-search");
    if (input) initGuideSearch(input);

    /* Where the address points, once the navigation has its final size. */
    var arrived = null;
    try {
      arrived = JSON.parse(window.sessionStorage.getItem(FIND_KEY));
      window.sessionStorage.removeItem(FIND_KEY);
    } catch (e) { arrived = null; }
    var start = targetOf(location.hash);
    if (start) {
      reveal(start, "instant");
      /* The browser's own jump to the fragment resets focus, so move it after. */
      if (arrived && arrived.hash === location.hash) {
        window.addEventListener("load", function () {
          window.setTimeout(function () { follow(start, arrived.words, "instant"); }, 0);
        });
      }
    }
    spy();

    /* Search. The pages are the ones the page navigation lists; each is read
       from the site when the reader first searches, folded text included. */
    function initGuideSearch(field) {
      var box = field.closest(".search");
      var status = qs(".search-status", box);
      var panel = element("div", "results");
      var note = element("p", "results-note");
      var problem = element("p", "results-problem");
      var list = element("ul");
      panel.id = "guide-results";
      panel.hidden = true;
      problem.hidden = true;
      panel.appendChild(problem);
      panel.appendChild(note);
      panel.appendChild(list);
      field.parentNode.insertAdjacentElement("afterend", panel);
      field.setAttribute("aria-controls", panel.id);
      box.classList.add("is-ready");

      var pages = [];
      qsa("[data-search-pages] a[href]").forEach(function (link) {
        var url = link.getAttribute("href").split("#")[0];
        if (pages.some(function (page) { return page.url === url; })) return;
        pages.push({ url: url, name: link.textContent.trim(), current: link.getAttribute("aria-current") === "page" });
      });

      var index = null;
      var loading = null;
      var missing = [];
      var LIMIT = 30;

      /* The readable text of a part of a page, one space between blocks. */
      function textOf(part, without) {
        if (!part) return "";
        var copy = part.cloneNode(true);
        qsa(without ? "button, " + without : "button", copy).forEach(function (skip) { skip.remove(); });
        qsa("li, p, div, tr, th, td, h2, h3, h4, pre, figcaption, br, table, ul, ol", copy).forEach(function (block) {
          block.after(" ");
        });
        return copy.textContent.replace(/\s+/g, " ").trim();
      }
      /* `alias` is the section's short name in "On this page" ("Backup and
         restore"): the words a reader looks for, though not shown in the result. */
      function entry(page, names, id, folded, text, alias) {
        return {
          page: page, names: names, id: id, folded: folded, text: text, alias: alias || "",
          all: (names.join(" ") + " " + (alias || "") + " " + text).toLowerCase()
        };
      }
      function entriesOf(found, page) {
        var body = found.querySelector(".guide-article");
        if (!body) return null;
        var title = textOf(body.querySelector("h1"));
        var entries = [entry(page, [title], "content", false, textOf(body.querySelector(".lead")))];
        qsa("section.topic", body).forEach(function (topic) {
          var question = textOf(topic.querySelector("h2"));
          var alias = textOf(found.querySelector(".guide-toc a[href='#" + topic.id + "']"));
          entries.push(entry(page, [title, question], topic.id, false, textOf(topic, "h2, .folds"), alias));
          qsa("details.more", topic).forEach(function (fold) {
            entries.push(entry(page, [title, question, textOf(fold.querySelector(".more-title"))], fold.id, true,
              textOf(fold.querySelector(".more-hint")) + " " + textOf(fold.querySelector(".more-body"))));
          });
        });
        return entries;
      }
      function readPage(page) {
        if (page.current) return Promise.resolve(entriesOf(doc, page));
        var stop = window.AbortController ? new AbortController() : null;
        var timer = stop && window.setTimeout(function () { stop.abort(); }, 10000);
        return window.fetch(page.url, stop ? { signal: stop.signal } : {})
          .then(function (response) {
            if (!response.ok) throw new Error("HTTP " + response.status);
            return response.text();
          })
          .then(function (html) {
            window.clearTimeout(timer);
            return entriesOf(new DOMParser().parseFromString(html, "text/html"), page);
          });
      }
      function load() {
        if (loading) return loading;
        missing = [];
        loading = Promise.all(pages.map(function (page) {
          var read;
          try { read = readPage(page); } catch (e) { read = Promise.reject(e); }
          return read.then(function (entries) {
            if (!entries) missing.push(page.name);
            return entries || [];
          }, function () {
            missing.push(page.name);
            return [];
          });
        })).then(function (lists) {
          index = [].concat.apply([], lists);
          render();
        });
        return loading;
      }

      function wordsOf(value) {
        var query = value.trim().toLowerCase();
        return query.length < 2 ? [] : query.split(/\s+/);
      }
      /* The words side by side, as typed, come before the same words apart. Within
         each, a match in the closest title first, then in any title, then in the text. */
      function rank(found, words) {
        function holds(text) {
          var lower = text.toLowerCase();
          return words.every(function (word) { return lower.indexOf(word) >= 0; });
        }
        var phrase = words.join(" ");
        var exact = found.names.concat(found.alias, found.text).some(function (text) {
          return text.toLowerCase().indexOf(phrase) >= 0;
        });
        var where = holds(found.names[found.names.length - 1] + " " + found.alias) ? 0
          : holds(found.names.join(" ")) ? 1 : 2;
        return (exact ? 0 : 3) + where;
      }
      function snippet(text, words) {
        var lower = text.toLowerCase();
        var at = lower.indexOf(words[0]);
        var from = Math.max(0, at - 40);
        if (from > 0) from = text.indexOf(" ", from) + 1 || from;
        var part = text.slice(from, from + 130);
        return (from > 0 ? "…" : "") + part + (from + 130 < text.length ? "…" : "");
      }
      function close() { panel.hidden = true; }
      function say(message) {
        note.textContent = message;
        if (status) status.textContent = message + (problem.hidden ? "" : " " + problem.textContent);
      }
      function result(found, words) {
        var item = element("li");
        var link = element("a");
        var name = element("span", "result-name", found.names.join(" › "));
        var text = element("span", "result-text", snippet(found.text, words));
        var hash = "#" + found.id;
        link.href = found.page.current ? hash : found.page.url + hash;
        if (found.folded) name.appendChild(element("span", "result-folded", " (in details)"));
        markWords(name, words);
        markWords(text, words);
        link.appendChild(name);
        link.appendChild(text);
        link.addEventListener("click", function (event) {
          if (event.metaKey || event.ctrlKey || event.shiftKey || event.button !== 0) return;
          close();
          if (!found.page.current) {
            try { window.sessionStorage.setItem(FIND_KEY, JSON.stringify({ hash: hash, words: words })); } catch (e) { /* no highlight */ }
            return;
          }
          event.preventDefault();
          if (location.hash !== hash) history.pushState(null, "", hash);
          var target = targetOf(hash);
          if (target) follow(target, words);
        });
        item.appendChild(link);
        return item;
      }
      function render() {
        var words = wordsOf(field.value);
        list.textContent = "";
        if (!words.length) {
          close();
          if (status) status.textContent = "";
          return;
        }
        panel.hidden = false;
        if (!index) {
          problem.hidden = true;
          say("Reading the pages…");
          return;
        }
        problem.hidden = missing.length === 0;
        if (missing.length) {
          problem.textContent = location.protocol === "file:"
            ? "This page was opened from disk, so the browser does not let search read the other pages. Only this page was searched."
            : "Could not read " + missing.join(", ") + " (offline, or not there). The results leave " + (missing.length === 1 ? "it" : "them") + " out.";
        }
        var matches = index.filter(function (candidate) {
          return words.every(function (word) { return candidate.all.indexOf(word) >= 0; });
        });
        matches.sort(function (a, b) { return rank(a, words) - rank(b, words); });
        matches.slice(0, LIMIT).forEach(function (found) { list.appendChild(result(found, words)); });
        if (!matches.length) say("Nothing found for “" + field.value.trim() + "”. Try another word.");
        else if (matches.length > LIMIT) say(matches.length + " results, the first " + LIMIT + " shown. Add a word to narrow them.");
        else say(matches.length + (matches.length === 1 ? " result" : " results"));
      }
      function search() {
        if (wordsOf(field.value).length) load();
        render();
      }

      field.addEventListener("input", search);
      field.addEventListener("focus", function () {
        /* A page that could not be read is tried again. */
        if (index && missing.length) { index = null; loading = null; }
        if (field.value) search();
      });
      field.addEventListener("keydown", function (event) {
        var first = qs("a", list);
        if (event.key === "ArrowDown" && first && !panel.hidden) { event.preventDefault(); first.focus(); }
        if (event.key === "Enter") {
          event.preventDefault();
          if (first && !panel.hidden) first.click();
        }
        if (event.key === "Escape" && field.value) { event.preventDefault(); field.value = ""; render(); }
      });
      panel.addEventListener("keydown", function (event) {
        var links = qsa("a", list);
        var at = links.indexOf(doc.activeElement);
        if (event.key === "ArrowDown") { event.preventDefault(); if (links[at + 1]) links[at + 1].focus(); }
        if (event.key === "ArrowUp") { event.preventDefault(); if (at > 0) links[at - 1].focus(); else field.focus(); }
        if (event.key === "Escape") { event.preventDefault(); field.focus(); close(); }
      });
      box.addEventListener("focusout", function (event) {
        if (event.relatedTarget && !box.contains(event.relatedTarget)) close();
      });
      doc.addEventListener("click", function (event) {
        if (!box.contains(event.target)) close();
      });
      doc.addEventListener("keydown", function (event) {
        var tag = (event.target.tagName || "").toLowerCase();
        if (event.key !== "/" || event.ctrlKey || event.metaKey || event.altKey) return;
        if (tag === "input" || tag === "textarea" || event.target.isContentEditable || qs("dialog[open]")) return;
        event.preventDefault();
        field.focus();
      });
      var initial = /[?&]q=([^&#]*)/.exec(location.search);
      if (initial) {
        try { field.value = decodeURIComponent(initial[1].replace(/\+/g, " ")); } catch (e) { field.value = ""; }
        search();
      }
    }
  }
})();
