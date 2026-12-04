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
let ruleActive = false;
const picked = new Set();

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
  $("auth-text").textContent = value ? "Spotify: connected" : "Spotify: not connected";
  $("auth-btn").textContent = value ? "Log out" : "Log in";
  renderClientId(hasClientId);
}

function renderClientId(has) {
  hasClientId = has;
  $("auth-btn").disabled = !has && !loggedIn;
  $("cid-hint").classList.toggle("missing", !has);
}

let cidHint = null;
let cidEditing = false;

function renderCid() {
  const line = !!cidHint && !cidEditing;
  $("cid-line").hidden = !line;
  $("cid-edit").hidden = line;
  $("cid-cancel").hidden = !cidHint;
  $("cid-hint").hidden = !!cidHint;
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
  }
  fillTargets();
  renderPairs();
  renderDesktops();
}

function fillTargets() {
  const sel = $("pair-target");
  const prev = sel.value;
  fillTargetOptions(sel);
  if ([...sel.options].some((o) => o.value === prev)) sel.value = prev;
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

function renderDesktops() {
  $("exp-chip").hidden = $("exp-hint").hidden = !navigator.userAgent.includes("Mac");
  $("desktops-section").hidden = !desktop;
  $("tab-windows").hidden = !desktop;
  if (!desktop && !$("view-windows").hidden) showView("home");
  const box = $("desktops");
  box.replaceChildren();
  if (!desktop) return;
  const n = Math.max(desktop.count, desktopRules.length);
  for (let i = 0; i < n; i++) {
    const row = document.createElement("label");
    row.className = "desktop-row";
    const here = i === desktop.current;
    row.classList.toggle("current", here);
    const name = document.createElement("span");
    name.textContent = "Desktop " + (i + 1) + (here ? " ● here" + (ruleActive ? " (active)" : "") : "");
    const sel = document.createElement("select");
    fillTargetOptions(sel, new Option("(no rule)", ""));
    const v = targetValue(desktopRules[i]);
    if (v && ![...sel.options].some((o) => o.value === v)) sel.add(new Option(desktopRules[i].id, v));
    sel.value = v;
    sel.addEventListener("change", () =>
      invoke("set_desktop_rule", { index: i, target: parseTarget(sel.value) })
        .then((list) => { desktopRules = list; renderDesktops(); })
        .catch((e) => { setStatus(String(e)); renderDesktops(); })
    );
    row.append(name, sel);
    box.append(row);
  }
}

function setDesktop(d, active) {
  desktop = d && d.current != null && d.count != null ? { current: d.current, count: d.count } : null;
  ruleActive = !!active && !!desktop;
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
    const text = document.createElement("span");
    text.textContent = pairLabel(p) + (samePair(p, activePair) ? " ● playing" : "");
    const btn = document.createElement("button");
    btn.textContent = "Remove";
    btn.addEventListener("click", () =>
      invoke("remove_pair", { index }).then(setPairs).catch((e) => setStatus(String(e)))
    );
    li.classList.toggle("active", samePair(p, activePair));
    li.append(text, btn);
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
      .map((n) => new Option(n, n, false, picked.has(n)))
  );
  renderPicked();
}

function renderPicked() {
  $("apps-count").textContent = picked.size ? picked.size + " selected" : "";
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
  cidHint = s.has_client_id;
  cidEditing = false;
  renderCid();
  renderFeatures(s.features);
  $("sens").value = s.sensitivity;
  $("sens-val").textContent = Number(s.sensitivity).toFixed(1);
  $("switch-sens").value = s.switch_sensitivity;
  $("switch-sens-val").textContent = Number(s.switch_sensitivity).toFixed(1);
  for (const level of levels) $("query-" + level).value = s[level + "_query"];
  pairs = s.pairs || [];
  desktopRules = s.desktops || [];
  setDesktop(s.desktop, s.rule_active);
  await loadPlaylists(s);
  setActivePair(s.active_pair);
  await loadApps();
}

function showView(name) {
  $("sheet").hidden = true;
  for (const v of document.querySelectorAll(".view")) v.hidden = v.id !== "view-" + name;
  for (const b of document.querySelectorAll(".tab")) b.classList.toggle("active", b.dataset.view === name);
}
for (const b of document.querySelectorAll("[data-view]")) b.addEventListener("click", () => showView(b.dataset.view));
$("sheet-open").addEventListener("click", () => { $("sheet").hidden = false; });
$("sheet-close").addEventListener("click", () => { $("sheet").hidden = true; });

$("app-filter").addEventListener("input", filterApps);
$("apps").addEventListener("change", () => {
  for (const o of $("apps").options) {
    if (o.selected) picked.add(o.value);
    else picked.delete(o.value);
  }
  renderPicked();
});
$("apps-refresh").addEventListener("click", loadApps);
$("pair-add").addEventListener("click", async () => {
  const apps = [...picked];
  const v = $("pair-target").value;
  const target = parseTarget(v);
  try {
    setPairs(await invoke("add_pair", { apps, target }));
    picked.clear();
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
    cidHint = (await invoke("get_state")).has_client_id;
    cidEditing = false;
    renderCid();
    setStatus("");
  } catch (e) {
    setStatus(String(e));
  }
});

$("switch-sens").addEventListener("input", (e) => {
  $("switch-sens-val").textContent = Number(e.target.value).toFixed(1);
});
$("switch-sens").addEventListener("change", (e) =>
  invoke("set_switch_sensitivity", { value: Number(e.target.value) }).catch((err) => setStatus(String(err)))
);
$("sens").addEventListener("input", (e) => {
  $("sens-val").textContent = Number(e.target.value).toFixed(1);
});
$("sens").addEventListener("change", (e) =>
  invoke("set_sensitivity", { value: Number(e.target.value) }).catch((err) => setStatus(String(err)))
);

$("pause-btn").addEventListener("click", () =>
  invoke("set_paused", { paused: $("pause-btn").textContent === "Pause" })
);

$("auth-btn").addEventListener("click", async () => {
  const btn = $("auth-btn");
  btn.disabled = true;
  try {
    if (loggedIn) await invoke("logout");
    else await invoke("login");
    setStatus("");
  } catch (e) {
    setStatus(String(e));
  } finally {
    btn.disabled = false;
  }
});

listen("pace", ({ payload }) => {
  $("score").textContent = Math.round(payload.score);
  $("fill").style.width = Math.min(100, payload.score) + "%";
  document.body.dataset.level = payload.paused ? "paused" : payload.level;
  $("level").textContent = payload.paused ? "Paused" : levelLabels[payload.level] || payload.level;
});
listen("pair", ({ payload }) => setActivePair(payload));
listen("desktop", ({ payload }) => setDesktop(payload, payload.rule_active));
listen("paused", ({ payload }) => renderPaused(payload));
listen("status", ({ payload }) => setStatus(payload));
listen("auth", async ({ payload }) => {
  renderAuth(payload.logged_in);
  await loadPlaylists(currentMapping());
});

init().catch((e) => setStatus(String(e)));
