const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);
const levels = ["focus", "power"];
const levelLabels = { focus: "Focus", power: "Power mode" };

let loggedIn = false;
let hasClientId = true;
let inputNotice = null;
let statusMsg = "";
let playlists = [];
let pairs = [];
let activePair = null;
let pairText = "";
let appNames = [];
let desktop = null;
let desktopRules = [];
const picked = new Set();
let pairKind = "focus";

function renderStatus() {
  $("status").textContent = statusMsg || inputNotice || "";
}

function setStatus(msg) {
  statusMsg = msg || "";
  renderStatus();
}

function renderPaused(paused) {
  $("pause-btn").textContent = paused ? "Resume" : "Pause";
}

function renderAuth(value) {
  loggedIn = value;
  $("auth-text").textContent = value ? "Spotify connected" : "Spotify not connected";
  $("auth-dot").classList.toggle("on", value);
  $("auth-btn").hidden = value;
  $("pause-btn").hidden = !value;
  $("cid-mask").hidden = !value || !clientIdHint;
  $("set-auth-text").textContent = value ? "Logged in" : "Not connected";
  $("set-dot").classList.toggle("on", value);
  $("set-auth-btn").textContent = value ? "Log out" : "Log in";
  renderClientId(hasClientId);
}

function renderClientId(has) {
  hasClientId = has;
  $("auth-btn").disabled = !has && !loggedIn;
  $("set-auth-btn").disabled = !has && !loggedIn;
  $("cid-hint").classList.toggle("missing", !has);
}

let clientIdHint = "";

function renderClientIdHint(hint) {
  clientIdHint = hint || "";
  $("cid-mask").textContent = clientIdHint ? "Client ID " + clientIdHint : "";
  $("cid-mask").hidden = !loggedIn || !clientIdHint;
  $("set-cid-mask").textContent = clientIdHint ? clientIdHint.replace("...", "\u2022".repeat(8)) : "Not set";
}

function setSlider(el, value) {
  el.value = value;
  el.style.setProperty("--p", ((el.value - el.min) / (el.max - el.min)) * 100 + "%");
  $(el.id + "-val").textContent = Number(el.value).toFixed(1);
}

function renderNowPlaying(name) {
  $("now-playing").textContent = name || "—";
}

const viaLabels = { pace: "via pace", pair: "via app pair", desktop: "via desktop" };

let cidEditing = false;

function renderCid() {
  const line = !!hasClientId && !cidEditing;
  $("cid-line").hidden = !line;
  $("cid-edit").hidden = line;
  $("cid-cancel").hidden = !hasClientId;
  $("cid-hint").hidden = !!hasClientId;
  $("client-id").value = "";
}

function renderFeatures(f) {
  for (const [name, section] of [["pace", "pace-section"], ["pairs", "pairs-section"], ["desktops", "desktops-section"]]) {
    $("use-" + name).checked = f[name];
    $(section).classList.toggle("off", !f[name]);
  }
}

async function loadPlaylists(selected) {
  playlists = [];
  if (loggedIn) {
    try {
      playlists = await invoke("list_playlists");
    } catch (e) {
      setStatus(String(e));
    }
  }
  for (const level of levels) {
    const sel = $("map-" + level);
    sel.replaceChildren(new Option("(auto lofi)", ""));
    for (const p of playlists) sel.add(new Option(p.name, p.id));
    // Keep a saved mapping visible even if the list could not be loaded.
    if (selected[level] && !playlists.some((p) => p.id === selected[level])) {
      sel.add(new Option(selected[level], selected[level]));
    }
    sel.value = selected[level] || "";
    sel.hidden = !sel.value;
  }
  fillPlaylistSelect();
  renderPairs();
  renderDesktops();
}

function fillPlaylistSelect() {
  const sel = $("pair-playlist");
  const prev = sel.value;
  sel.replaceChildren(...playlists.map((p) => new Option(p.name, p.id)));
  if ([...sel.options].some((o) => o.value === prev)) sel.value = prev;
  updateSave();
}

function fillTargetOptions(sel, first) {
  sel.replaceChildren(...(first ? [first] : []), new Option("Focus mode", "focus"), new Option("Power mode", "power"));
  for (const p of playlists) sel.add(new Option(p.name, "playlist:" + p.id));
}

function targetValue(t) {
  if (!t) return "";
  return t.kind === "playlist" ? "playlist:" + t.id : t.kind;
}

function parseTarget(v) {
  if (!v) return null;
  return v.startsWith("playlist:") ? { kind: "playlist", id: v.slice(9) } : { kind: v };
}

function desktopRuleSelect(i) {
  const sel = document.createElement("select");
  sel.className = "full";
  sel.setAttribute("aria-label", "Music for Desktop " + (i + 1));
  sel.add(new Option("Power", "power"));
  sel.add(new Option("Focus", "focus"));
  for (const p of playlists) sel.add(new Option(p.name, "playlist:" + p.id));
  sel.add(new Option("(no rule)", ""));
  const rule = desktopRules[i] || null;
  const v = targetValue(rule);
  if (![...sel.options].some((o) => o.value === v)) sel.add(new Option(targetLabel(rule), v));
  sel.value = v;
  sel.addEventListener("change", () =>
    invoke("set_desktop_rule", { index: i, target: parseTarget(sel.value) })
      .then((rules) => { desktopRules = rules; renderDesktops(); })
      .catch((e) => { sel.value = v; setStatus(String(e)); })
  );
  return sel;
}

function renderDesktopCards() {
  const row = $("desktop-row");
  const left = row.scrollLeft;
  row.replaceChildren();
  for (let i = 0; i < desktop.count; i++) {
    const here = i === desktop.current;
    const card = document.createElement("div");
    card.className = "card desk" + (here ? " here" : "");
    const head = document.createElement("div");
    head.className = "desk-head";
    head.innerHTML = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="4" width="18" height="12" rx="2"></rect><path d="M8 20h8M12 16v4"></path></svg>';
    const name = document.createElement("span");
    name.className = "desk-name";
    name.textContent = "Desktop " + (i + 1);
    head.append(name);
    if (here) {
      const chip = document.createElement("span");
      chip.className = "chip green";
      chip.textContent = "You are here";
      head.append(chip);
    }
    const thumb = document.createElement("div");
    thumb.className = "desk-thumb";
    thumb.textContent = here ? "Current desktop" : "Desktop " + (i + 1);
    const plays = document.createElement("span");
    plays.className = "muted";
    plays.textContent = "Plays";
    card.append(head, thumb, plays, desktopRuleSelect(i));
    row.append(card);
  }
  row.scrollLeft = left;
}

function renderDesktops() {
  $("exp-chip").hidden = $("exp-hint").hidden = !navigator.userAgent.includes("Mac");
  $("tab-windows").hidden = !desktop;
  $("desktops-section").hidden = !desktop;
  if (!desktop) {
    if (!$("view-windows").hidden) showView("home");
    return;
  }
  renderDesktopCards();
}

function renderSource(source) {
  for (const c of document.querySelectorAll(".who .chip")) c.classList.toggle("dim", c.dataset.source !== source);
}

function setDesktop(d) {
  desktop = d && d.current != null && d.count != null ? { current: d.current, count: d.count } : null;
  renderDesktops();
}

function targetLabel(t) {
  if (t.kind === "focus") return "Focus mode";
  if (t.kind === "power") return "Power mode";
  const p = playlists.find((x) => x.id === t.id);
  return p ? p.name : t.id;
}

function samePair(a, b) {
  return !!a && !!b &&
    a.apps.length === b.apps.length &&
    a.apps.every((x, i) => x === b.apps[i]) &&
    a.target.kind === b.target.kind &&
    a.target.id === b.target.id;
}

function pairLabel(p) {
  return p.apps.join(" + ") + " → " + targetLabel(p.target);
}

function appInitials(name) {
  return name.slice(0, 2).replace(/^./, (c) => c.toUpperCase());
}

function targetChip(p, index) {
  const wrap = document.createElement("label");
  wrap.className = "chip chip-select " + (p.target.kind === "power" ? "amber" : p.target.kind === "focus" ? "green" : "");
  const text = document.createElement("span");
  text.textContent = (p.target.kind === "playlist" ? targetLabel(p.target) : p.target.kind === "power" ? "Power" : "Focus") + " \u2304";
  const sel = document.createElement("select");
  sel.setAttribute("aria-label", "Music for " + (p.name || "pair"));
  fillTargetOptions(sel);
  const v = targetValue(p.target);
  if (![...sel.options].some((o) => o.value === v)) sel.add(new Option(targetLabel(p.target), v));
  sel.value = v;
  sel.addEventListener("change", () =>
    invoke("set_pair_target", { index, target: parseTarget(sel.value) }).then(setPairs).catch((e) => { sel.value = v; setStatus(String(e)); })
  );
  wrap.append(text, sel);
  return wrap;
}

function renderPairs() {
  const list = $("pairs");
  list.replaceChildren();
  if (!pairs.length) {
    const li = document.createElement("li");
    li.className = "empty";
    li.textContent = "No pairs yet. Add apps you use together.";
    list.append(li);
    return;
  }
  pairs.forEach((p, index) => {
    const li = document.createElement("li");
    const active = samePair(p, activePair);
    li.classList.toggle("active", active);
    const head = document.createElement("div");
    head.className = "pair-head";
    const name = document.createElement("span");
    name.className = "pair-name";
    name.textContent = p.name || p.apps.join(" + ");
    head.append(name);
    if (active) {
      const chip = document.createElement("span");
      chip.className = "chip green";
      chip.textContent = "Active";
      head.append(chip);
    }
    const rm = document.createElement("button");
    rm.className = "x-btn";
    rm.textContent = "\u00d7";
    rm.setAttribute("aria-label", "Remove pair");
    rm.addEventListener("click", () =>
      invoke("remove_pair", { index }).then(setPairs).catch((e) => setStatus(String(e)))
    );
    head.append(targetChip(p, index), rm);
    const apps = document.createElement("div");
    apps.className = "app-tiles";
    for (const a of p.apps) {
      const t = document.createElement("div");
      t.className = "app-tile";
      const ab = document.createElement("span");
      ab.className = "app-ab";
      ab.textContent = appInitials(a);
      const nm = document.createElement("span");
      nm.className = "app-name";
      nm.textContent = a;
      t.append(ab, nm);
      apps.append(t);
    }
    li.append(head, apps);
    list.append(li);
  });
}

function setPairs(list) {
  pairs = list;
  renderPairs();
}

function setActivePair(p) {
  activePair = p;
  renderPairs();
  const prev = pairText;
  pairText = p ? "Pair: " + pairLabel(p) : "";
  if (!statusMsg || statusMsg === prev) setStatus(pairText);
}

async function loadApps() {
  try {
    appNames = await invoke("running_apps");
    for (const n of [...picked]) if (!appNames.includes(n)) picked.delete(n);
    filterApps();
  } catch (e) {
    setStatus(String(e));
  }
}

function filterApps() {
  const q = $("app-filter").value.trim().toLowerCase();
  $("apps").replaceChildren(
    ...appNames
      .filter((n) => n.toLowerCase().includes(q))
      .map((n) => {
        const li = document.createElement("li");
        const label = document.createElement("label");
        const box = document.createElement("input");
        box.type = "checkbox";
        box.className = "check";
        box.checked = picked.has(n);
        box.addEventListener("change", () => {
          if (box.checked) picked.add(n);
          else picked.delete(n);
          updateSave();
        });
        label.append(box, n);
        li.append(label);
        return li;
      })
  );
  updateSave();
}

function updateSave() {
  const needsList = pairKind === "playlist" && !$("pair-playlist").value;
  $("pair-add").disabled = !$("pair-name").value.trim() || !picked.size || needsList;
}

function currentMapping() {
  const m = {};
  for (const level of levels) m[level] = $("map-" + level).value || null;
  return m;
}

async function init() {
  const s = await invoke("get_state");
  inputNotice = s.input_notice;
  renderStatus();
  renderPaused(s.paused);
  hasClientId = s.has_client_id;
  renderAuth(s.logged_in);
  renderClientIdHint(s.client_id_hint);
  renderNowPlaying(s.now_playing);
  cidEditing = false;
  renderCid();
  renderFeatures(s.features);
  $("on-top").checked = s.on_top;
  setSlider($("sens"), s.sensitivity);
  setSlider($("switch-sens"), s.switch_sensitivity);
  for (const level of levels) $("query-" + level).value = s[level + "_query"];
  pairs = s.pairs || [];
  desktopRules = s.desktops || [];
  setDesktop(s.desktop);
  await loadPlaylists(s);
  setActivePair(s.active_pair);
  await loadApps();
}

function showView(name) {
  $("sheet").hidden = true;
  $("chrome").hidden = name === "settings";
  for (const v of document.querySelectorAll(".view")) v.hidden = v.id !== "view-" + name;
  for (const b of document.querySelectorAll(".tab")) b.classList.toggle("active", b.dataset.view === name);
}
for (const b of document.querySelectorAll("[data-view]")) b.addEventListener("click", () => showView(b.dataset.view));
$("sheet-open").addEventListener("click", () => { $("sheet").hidden = false; loadApps(); });
$("desk-next").addEventListener("click", () => {
  const row = $("desktop-row");
  const next = [...row.children].find((c) => c.offsetLeft > row.scrollLeft + row.offsetLeft + 5);
  if (next) row.scrollTo({ left: next.offsetLeft - row.offsetLeft, behavior: "smooth" });
});
$("sheet-close").addEventListener("click", () => { $("sheet").hidden = true; });

$("app-filter").addEventListener("input", filterApps);
$("pair-name").addEventListener("input", updateSave);
$("pair-playlist").addEventListener("change", updateSave);
for (const b of document.querySelectorAll("#pair-kind button")) {
  b.addEventListener("click", () => {
    pairKind = b.dataset.kind;
    for (const x of document.querySelectorAll("#pair-kind button")) x.classList.toggle("active", x === b);
    $("pair-playlist").hidden = pairKind !== "playlist";
    updateSave();
  });
}
$("apps-refresh").addEventListener("click", loadApps);
$("pair-add").addEventListener("click", async () => {
  const apps = [...picked];
  const name = $("pair-name").value.trim();
  const target = parseTarget(pairKind === "playlist" ? "playlist:" + $("pair-playlist").value : pairKind);
  try {
    setPairs(await invoke("add_pair", { name, apps, target }));
    picked.clear();
    $("pair-name").value = "";
    $("app-filter").value = "";
    filterApps();
    $("sheet").hidden = true;
  } catch (e) {
    setStatus(String(e));
  }
});

for (const level of levels) {
  $("map-" + level).addEventListener("change", (e) =>
    invoke("set_mapping", { level, playlistId: e.target.value || null }).catch((err) => setStatus(String(err)))
  );
}

for (const b of document.querySelectorAll(".pick")) {
  b.addEventListener("click", () => {
    const sel = $("map-" + b.dataset.level);
    sel.hidden = !sel.hidden;
  });
}

for (const level of levels) {
  // "change" fires on blur or Enter, not on every keystroke.
  $("query-" + level).addEventListener("change", (e) =>
    invoke("set_query", { level, query: e.target.value })
      .then((effective) => { e.target.value = effective; })
      .catch((err) => setStatus(String(err)))
  );
}

for (const name of ["pace", "pairs", "desktops"]) {
  $("use-" + name).addEventListener("change", async (e) => {
    try {
      await invoke("set_feature", { name, on: e.target.checked });
      $({ pace: "pace-section", pairs: "pairs-section", desktops: "desktops-section" }[name]).classList.toggle("off", !e.target.checked);
    } catch (err) {
      e.target.checked = !e.target.checked;
      setStatus(String(err));
    }
  });
}

$("on-top").addEventListener("change", (e) =>
  invoke("set_on_top", { on: e.target.checked }).catch((err) => {
    e.target.checked = !e.target.checked;
    setStatus(String(err));
  })
);

$("cid-change").addEventListener("click", () => {
  cidEditing = true;
  renderCid();
});
$("cid-cancel").addEventListener("click", () => {
  cidEditing = false;
  renderCid();
});

$("cid-save").addEventListener("click", async () => {
  try {
    renderClientId(await invoke("set_client_id", { value: $("client-id").value }));
    const st = await invoke("get_state");
    renderClientIdHint(st.client_id_hint);
    cidEditing = false;
    renderCid();
    setStatus("");
  } catch (e) {
    setStatus(String(e));
  }
});

$("switch-sens").addEventListener("input", (e) => setSlider(e.target, e.target.value));
$("switch-sens").addEventListener("change", (e) =>
  invoke("set_switch_sensitivity", { value: Number(e.target.value) }).catch((err) => setStatus(String(err)))
);
$("sens").addEventListener("input", (e) => setSlider(e.target, e.target.value));
$("sens").addEventListener("change", (e) =>
  invoke("set_sensitivity", { value: Number(e.target.value) }).catch((err) => setStatus(String(err)))
);

$("set-auth-btn").addEventListener("click", async () => {
  const btn = $("set-auth-btn");
  btn.disabled = true;
  try {
    await invoke(loggedIn ? "logout" : "login");
    setStatus("");
  } catch (e) {
    setStatus(String(e));
  } finally {
    btn.disabled = !hasClientId && !loggedIn;
  }
});

$("pause-btn").addEventListener("click", () =>
  invoke("set_paused", { paused: $("pause-btn").textContent === "Pause" })
);

$("reset-pace").addEventListener("click", () =>
  invoke("reset_pace").catch((e) => setStatus(String(e)))
);

$("auth-btn").addEventListener("click", async () => {
  const btn = $("auth-btn");
  btn.disabled = true;
  try {
    await invoke("login");
    setStatus("");
  } catch (e) {
    setStatus(String(e));
  } finally {
    btn.disabled = false;
  }
});

listen("pace", ({ payload }) => {
  $("score").textContent = Math.round(payload.score);
  document.body.dataset.level = payload.paused ? "paused" : payload.neutral ? "neutral" : payload.level;
  $("level").textContent = payload.paused ? "Paused" : levelLabels[payload.level] || payload.level;
  renderSource(payload.source);
  const via = payload.paused ? null : viaLabels[payload.source];
  $("via").hidden = !via;
  $("via").textContent = via || "";
  $("via").className = "chip " + (payload.level === "power" ? "amber" : "green");
  $("next-at").textContent = payload.next_level && payload.next_threshold != null
    ? `${levelLabels[payload.next_level] || payload.next_level} at ${Math.round(payload.next_threshold)}`
    : "\u00a0";
  const left = payload.hold_left, total = payload.hold_total;
  const pending = left != null && total > 0;
  $("hold").textContent = pending ? `${Math.round(left)} s` : "—";
  $("fill").style.width = pending ? Math.max(0, Math.min(100, ((total - left) / total) * 100)) + "%" : "0%";
});
listen("now_playing", ({ payload }) => renderNowPlaying(payload.name));
listen("pair", ({ payload }) => setActivePair(payload));
listen("desktop", ({ payload }) => setDesktop(payload));
listen("paused", ({ payload }) => renderPaused(payload));
listen("status", ({ payload }) => setStatus(payload));
listen("auth", async ({ payload }) => {
  renderAuth(payload.logged_in);
  await loadPlaylists(currentMapping());
});

init().catch((e) => setStatus(String(e)));
