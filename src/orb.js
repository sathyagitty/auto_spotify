// Animated glass orb drawn on #orb. Colour follows body.dataset.level.
(() => {
  const canvas = document.getElementById("orb");
  const ctx = canvas.getContext("2d");
  const home = document.getElementById("view-home");
  const SIZE = 220;
  const dpr = window.devicePixelRatio || 1;
  canvas.width = canvas.height = Math.round(SIZE * dpr);
  canvas.style.width = canvas.style.height = SIZE + "px";
  ctx.scale(dpr, dpr);

  // rgb: glow/rim/body tint, band: pale ribbon colour, speed: motion multiplier
  const THEMES = {
    focus: { rgb: [74, 222, 128], band: [190, 255, 215], speed: 1 },
    power: { rgb: [245, 165, 36], band: [255, 218, 190], speed: 1 },
    neutral: { rgb: [225, 232, 228], band: [245, 248, 246], speed: 1 },
    paused: { rgb: [110, 135, 120], band: [175, 190, 180], speed: 0.08 },
  };
  const cur = { rgb: [...THEMES.focus.rgb], band: [...THEMES.focus.band], speed: 1 };
  const rgba = (c, a) => `rgba(${c[0] | 0},${c[1] | 0},${c[2] | 0},${a})`;
  const lerp = (a, b, t) => a + (b - a) * t;

  let phase = 0;
  let last = 0;

  function draw() {
    const R = 86, C = SIZE / 2;
    ctx.clearRect(0, 0, SIZE, SIZE);
    ctx.globalCompositeOperation = "source-over";

    // soft outer glow
    const glow = ctx.createRadialGradient(C, C, R * 0.8, C, C, C);
    glow.addColorStop(0, rgba(cur.rgb, 0.45));
    glow.addColorStop(1, rgba(cur.rgb, 0));
    ctx.fillStyle = glow;
    ctx.fillRect(0, 0, SIZE, SIZE);

    ctx.save();
    ctx.beginPath();
    ctx.arc(C, C, R, 0, Math.PI * 2);
    ctx.clip();

    // glass body
    const body = ctx.createRadialGradient(C, C + 20, 10, C, C, R);
    body.addColorStop(0, rgba(cur.rgb, 0.35));
    body.addColorStop(1, rgba(cur.rgb, 0.08));
    ctx.fillStyle = body;
    ctx.fillRect(0, 0, SIZE, SIZE);

    // wavy ribbon bands
    ctx.globalCompositeOperation = "lighter";
    const bands = 4;
    for (let i = 0; i < bands; i++) {
      const y0 = C - R * 0.62 + i * (R * 1.24 / (bands - 1)) * 0.92 + 4;
      const amp = 9 + i * 2.5, k = 0.032 + i * 0.004, ph = phase * (1 + i * 0.15) + i * 1.7;
      const th = 17 + (i === 1 || i === 2 ? 5 : 0);
      ctx.beginPath();
      for (let x = C - R; x <= C + R; x += 4) {
        const dx = (x - C) / R;
        ctx.lineTo(x, y0 + Math.sin(x * k + ph) * amp * (0.5 + 0.5 * Math.abs(dx)) + dx * dx * 12);
      }
      for (let x = C + R; x >= C - R; x -= 4) {
        const dx = (x - C) / R;
        ctx.lineTo(x, y0 + th * (1 - 0.5 * dx * dx) + Math.sin(x * k + ph + 0.6) * amp * (0.5 + 0.5 * Math.abs(dx)) + dx * dx * 12);
      }
      ctx.closePath();
      const g = ctx.createLinearGradient(0, y0 - amp, 0, y0 + th + amp);
      g.addColorStop(0, rgba(cur.rgb, 0.35));
      g.addColorStop(0.5, rgba(cur.band, 0.5));
      g.addColorStop(1, rgba(cur.rgb, 0.25));
      ctx.shadowColor = rgba(cur.rgb, 0.9);
      ctx.shadowBlur = 14;
      ctx.fillStyle = g;
      ctx.fill();
    }
    ctx.shadowBlur = 0;
    ctx.globalCompositeOperation = "source-over";

    // inner shade for depth
    const shade = ctx.createRadialGradient(C, C, R * 0.6, C, C, R);
    shade.addColorStop(0, "rgba(0,0,0,0)");
    shade.addColorStop(1, "rgba(0,0,0,0.35)");
    ctx.fillStyle = shade;
    ctx.fillRect(0, 0, SIZE, SIZE);
    ctx.restore();

    // rim with slight chromatic fringe (warm red edge, cool-tinted opposite)
    ctx.lineWidth = 2;
    ctx.strokeStyle = "rgba(255,110,60,0.5)";
    ctx.beginPath(); ctx.arc(C + 1, C + 0.5, R, 0, Math.PI * 2); ctx.stroke();
    ctx.strokeStyle = rgba(cur.band, 0.85);
    ctx.lineWidth = 1.5;
    ctx.beginPath(); ctx.arc(C - 0.5, C, R, 0, Math.PI * 2); ctx.stroke();

    // specular highlight
    ctx.save();
    ctx.translate(C - R * 0.38, C - R * 0.5);
    ctx.rotate(-0.7);
    const hl = ctx.createRadialGradient(0, 0, 0, 0, 0, 30);
    hl.addColorStop(0, "rgba(255,255,255,0.75)");
    hl.addColorStop(1, "rgba(255,255,255,0)");
    ctx.fillStyle = hl;
    ctx.scale(1, 0.35);
    ctx.beginPath(); ctx.arc(0, 0, 30, 0, Math.PI * 2); ctx.fill();
    ctx.restore();
  }

  function frame(now) {
    const dt = Math.min((now - last) / 1000, 0.1);
    last = now;
    const t = THEMES[document.body.dataset.level] || THEMES.focus;
    const f = Math.min(dt, 1); // ~1 s ease
    for (let i = 0; i < 3; i++) {
      cur.rgb[i] = lerp(cur.rgb[i], t.rgb[i], f);
      cur.band[i] = lerp(cur.band[i], t.band[i], f);
    }
    cur.speed = lerp(cur.speed, t.speed, f);
    phase += dt * 0.6 * cur.speed;
    draw();
    running = requestAnimationFrame(frame);
  }

  let running = 0;
  function sync() {
    const should = !home.hidden && !document.hidden;
    if (should && !running) {
      last = performance.now();
      running = requestAnimationFrame(frame);
    } else if (!should && running) {
      cancelAnimationFrame(running);
      running = 0;
    }
  }
  document.addEventListener("visibilitychange", sync);
  new MutationObserver(sync).observe(home, { attributes: true, attributeFilter: ["hidden"] });
  sync();
})();
