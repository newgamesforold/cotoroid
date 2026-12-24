// SPDX-License-Identifier: GPL-3.0-or-later
"use strict";

// The emblem, as tooling/brand-art.py draws it, turning slowly: two linked
// tori drawn as depth-sorted tube segments inside an octagonal plate.
(function emblem() {
  const canvas = document.getElementById("emblem");
  const g = canvas.getContext("2d");
  const size = canvas.width, mid = size / 2;
  const RADIUS = 38, OFFSET = 19, WIDTH = 18, N = 120;
  const RINGS = [
    { x: -OFFSET, flat: true, back: [94, 69, 31], front: [227, 194, 122] },
    { x: OFFSET, flat: false, back: [36, 72, 110], front: [140, 202, 255] },
  ];
  const unit = (size * 0.45) / 82;
  const tiltX = (-62 * Math.PI) / 180;

  function octagon(r, colour) {
    g.beginPath();
    for (let k = 0; k < 8; k++) {
      const a = ((22.5 + 45 * k) * Math.PI) / 180;
      g.lineTo(mid + r * Math.cos(a), mid + r * Math.sin(a));
    }
    g.fillStyle = colour;
    g.fill();
  }

  function draw(turn) {
    g.clearRect(0, 0, size, size);
    octagon(size * 0.49, "#7a5c2a");
    octagon(size * 0.47, "#d6b56a");
    octagon(size * 0.43, "#7a5c2a");
    octagon(size * 0.415, "#0b1220");
    const cx = Math.cos(tiltX), sx = Math.sin(tiltX);
    const cy = Math.cos(turn), sy = Math.sin(turn);
    const view = (x, y, z) => {
      const y1 = cx * y - sx * z, z1 = sx * y + cx * z;
      return [cy * x + sy * z1, y1, cy * z1 - sy * x];
    };
    const segments = [];
    for (const ring of RINGS) {
      let last = null;
      for (let k = 0; k <= N; k++) {
        const u = (2 * Math.PI * k) / N;
        const x = ring.x + RADIUS * Math.cos(u), v = RADIUS * Math.sin(u);
        const p = ring.flat ? view(x, v, 0) : view(x, 0, v);
        if (last) segments.push({ z: (p[2] + last[2]) / 2, a: last, b: p, ring });
        last = p;
      }
    }
    segments.sort((s, t) => s.z - t.z);
    g.lineCap = "round";
    g.lineWidth = WIDTH * unit;
    for (const { z, a, b, ring } of segments) {
      const t = Math.max(0, Math.min(1, z / RADIUS / 2 + 0.5));
      g.strokeStyle = `rgb(${ring.back.map((c, i) => Math.round(c + (ring.front[i] - c) * t))})`;
      g.beginPath();
      g.moveTo(mid + a[0] * unit, mid + a[1] * unit);
      g.lineTo(mid + b[0] * unit, mid + b[1] * unit);
      g.stroke();
    }
  }

  const rest = (22 * Math.PI) / 180;
  const still = matchMedia("(prefers-reduced-motion: reduce)");
  let seen = true, queued = false;
  function frame(now) {
    queued = false;
    // It sways rather than spins, so the rings always read as linked.
    draw(still.matches ? rest : rest + 0.5 * Math.sin(now / 3200));
    next();
  }
  function next() {
    if (seen && !still.matches && !queued) {
      queued = true;
      requestAnimationFrame(frame);
    }
  }
  new IntersectionObserver(([e]) => { seen = e.isIntersecting; next(); }).observe(canvas);
  still.addEventListener("change", () => { draw(rest); next(); });
  draw(rest);
})();

// The trailer loads from YouTube only when it is clicked.
(function trailer() {
  const box = document.getElementById("trailer");
  const id = box?.dataset.youtube;
  if (!id) return;
  const button = document.createElement("button");
  button.type = "button";
  button.innerHTML = "<span>Play the trailer</span>";
  button.addEventListener("click", () => {
    const film = document.createElement("iframe");
    film.src = `https://www.youtube-nocookie.com/embed/${encodeURIComponent(id)}?autoplay=1`;
    film.title = "Cotoroid trailer";
    film.allow = "autoplay; fullscreen; encrypted-media; picture-in-picture";
    film.allowFullscreen = true;
    box.replaceChildren(film);
  });
  box.replaceChildren(button);
})();

// Point the download buttons at the newest release's files. Without an answer
// from GitHub they keep their link to the release list.
(async function downloads() {
  try {
    const answer = await fetch("https://api.github.com/repos/newgamesforold/cotoroid/releases/latest");
    if (!answer.ok) return;
    const release = await answer.json();
    const endings = { windows: "-Setup.exe", linux: "-linux-x86_64.tar.gz" };
    for (const link of document.querySelectorAll("[data-asset]")) {
      const file = release.assets.find((a) => a.name.endsWith(endings[link.dataset.asset]));
      if (file) link.href = file.browser_download_url;
    }
    document.getElementById("version").textContent = `Version ${release.tag_name.replace(/^v/, "")}. `;
  } catch {
    // Offline or rate limited.
  }
})();
