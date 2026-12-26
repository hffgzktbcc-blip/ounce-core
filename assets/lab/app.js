"use strict";
// The Ounce Core workbench page. One flow: choose a program, pick how to check it, read the result.
// The page exposes `window.OunceWorkbench` for scripting (see docs/WORKBENCH_UI.md).
const TOKEN = document.body.dataset.token;
const COMPUTER = /Mac/i.test(navigator.platform || "") ? "this Mac" : "this computer";
const SETTINGS_KEY = "ounce.workbench.settings";

const $ = id => document.getElementById(id);
const el = (tag, props = {}, ...kids) => {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === "class") e.className = v;
    else if (k === "onclick") e.onclick = v;
    else if (v !== false && v != null) e.setAttribute(k, v === true ? "" : v);
  }
  for (const c of kids.flat()) if (c != null && c !== false) e.append(c.nodeType ? c : document.createTextNode(c));
  return e;
};
const api = (path, opts = {}) => fetch(path, { ...opts, headers: { "X-Ounce-Token": TOKEN, ...(opts.headers || {}) } }).then(async r => {
  const j = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(j.error || "The workbench returned an error (" + r.status + ").");
  return j;
});

let config = { default_budget: 2000000000, reference_data: false };
let staged = null;          // the file chosen in step 1, not yet checked
let checks = [], cur = null, detail = null, timer = null, starting = false;
let busySince = 0;         // when the check on screen started showing its progress
const MIN_BUSY_MS = 800;    // a very short check still shows its progress state, so the person sees it ran
let announced = null;       // id of the finished check whose result already took focus

// The outcomes, in the words the workbench and saved results use.
const LABELS = { match: "Results match", differ: "Results differ", fail: "Could not run this program", unchecked: "Could not check" };

const engineName = e => e === "interpreter" ? "Interpreter (reference)" : e === "tier3" ? "Tier-3" : e === "tier4" ? "Tier-4" : "Directly on " + COMPUTER;
const fmt = n => Number(n).toLocaleString();

// ---------- settings (step 2) ----------

function readBudget() {
  const text = $("budget").value.replace(/[,\s_]/g, "");
  if (text === "") return { value: null };
  if (!/^[0-9]+$/.test(text) || Number(text) < 1) return { error: "Enter a whole number greater than zero, or leave it empty for the default." };
  return { value: Number(text) };
}

// `native` stays in the options for scripts that pass it, but is always false: `run-elf` has no native engine.
function options() {
  const b = readBudget();
  return { engines: $("engines").value, budget: b.value ?? null, native: false, reference: $("reference").checked && config.reference_data };
}

function queryString(o = options()) {
  const q = new URLSearchParams();
  q.set("engines", o.engines);
  if (o.budget) q.set("budget", String(o.budget));
  q.set("native", o.native ? "1" : "0");
  if (o.reference) q.set("reference", "1");
  return q.toString();
}

function setOptions(o = {}) {
  if (o.engines && [...$("engines").options].some(x => x.value === o.engines)) $("engines").value = o.engines;
  if ("budget" in o) $("budget").value = o.budget ? String(o.budget) : "";
  if ("reference" in o) $("reference").checked = !!o.reference && config.reference_data;
  saveSettings();
  describeSettings();
}

function saveSettings() {
  try { localStorage.setItem(SETTINGS_KEY, JSON.stringify(options())); } catch (_) { /* private mode: settings just reset next time */ }
}

function loadSettings() {
  try { const s = JSON.parse(localStorage.getItem(SETTINGS_KEY) || "null"); if (s) setOptions(s); } catch (_) { /* ignore */ }
}

function describeSettings() {
  const o = options(), parts = [];
  parts.push(o.engines === "tier3,tier4" ? "runs the program on both of Ounce Core's engines and compares what they print" :
    "runs the program on the " + (o.engines === "tier3" ? "interpreter" : "recompiler") + " only");
  if (o.reference) parts.push("compares its output with the recorded reference");
  const custom = o.engines !== "tier3,tier4" || o.budget || o.reference;
  $("howSummary").textContent = (custom ? "Custom check: " : "Standard check: ") + parts.join(", ") + ".";
  const b = readBudget();
  $("budgetError").hidden = !b.error;
  $("budgetError").textContent = b.error || "";
}

function setupAvailability() {
  const ref = $("reference").closest(".field");
  if (!config.reference_data) {
    $("reference").disabled = true; ref.classList.add("off");
    $("referenceHint").textContent = "Not available: the recorded reference data is not installed with this copy of Ounce Core.";
  }
  $("budget").placeholder = "Default (" + fmt(config.default_budget) + ")";
}

// ---------- step 1: choose ----------

// Stage a program for the next check: a File, or the id of a check the server already holds.
async function stage(source) {
  $("chooseError").hidden = true;
  if (!source) return;
  let file = source;
  if (typeof source === "string") {
    try {
      const r = await fetch("/api/checks/" + encodeURIComponent(source) + "/program", { headers: { "X-Ounce-Token": TOKEN } });
      if (!r.ok) throw new Error();
      const d = checks.find(c => c.id === source) || (cur === source && detail) || (await api("/api/checks/" + encodeURIComponent(source)));
      file = new File([await r.blob()], d.name, { type: "application/octet-stream" });
    } catch (_) { return false; }
  }
  // The server checks the content; the name only rules out files that are plainly something else.
  if (!/\.elf$/i.test(file.name) && /\.[^./\\]+$/.test(file.name)) {
    chooseError("That is not a program Ounce Core can check. Choose a static Linux ARM64 program (.elf, or a file with no extension).");
    return false;
  }
  staged = file;
  renderStaged();
  return true;
}

function chooseError(message) {
  $("chooseError").textContent = message;
  $("chooseError").hidden = false;
}

function renderStaged() {
  // Once a program is chosen the drop zone gives way to its name and "Choose another".
  $("drop").hidden = !!staged;
  $("chosen").hidden = !staged;
  $("chosenName").textContent = staged ? staged.name : "";
  $("chosenSize").textContent = staged ? fmt(staged.size) + " bytes, Linux ARM64 program" : "";
  describeSettings();
  $("first").hidden = !!staged || checks.length > 0;
  $("go").disabled = !staged || starting;
  if ($("runOrbits")) $("runOrbits").disabled = starting;
  if ($("runOrbitsEmpty")) $("runOrbitsEmpty").disabled = starting;
  $("goHelp").textContent = staged ? "" : "Choose a program first.";
}

async function startOrbits(noData = false) {
  if (starting) return;
  $("chooseError").hidden = true;
  starting = true; renderStaged(); renderResult(); $("result").scrollIntoView({ block: "nearest" });
  try {
    const r = await api("/api/presets/real-orbits" + (noData ? "?no_data=1" : ""), { method: "POST" });
    showCheck(r.id, true);
  } catch (e) {
    chooseError(e.message);
  } finally {
    starting = false; renderStaged(); renderResult();
  }
}

async function startCheck() {
  if (!staged || starting) return;
  const b = readBudget();
  if (b.error) { $("advanced").open = true; $("budget").focus(); return describeSettings(); }
  const o = options();
  starting = true; renderStaged(); renderResult(); $("result").scrollIntoView({ block: "nearest" });
  try {
    const r = await api("/api/checks?name=" + encodeURIComponent(staged.name) + "&" + queryString(o), { method: "POST", body: staged });
    saveSettings();
    showCheck(r.id, true);
  } catch (e) {
    chooseError(e.message);
  } finally {
    starting = false; renderStaged(); renderResult();
  }
}

// ---------- step 3: result ----------

// fresh: a check that was just started, so its progress shows even when it ends at once.
function showCheck(id, fresh = false) {
  cur = id; detail = null; announced = null; busySince = fresh ? Date.now() : 0;
  refresh();
}

async function refresh() {
  try {
    checks = (await api("/api/checks")).checks;
    if (cur) detail = await api("/api/checks/" + cur);
  } catch (e) { chooseError(e.message); }
  render();
  clearTimeout(timer);
  if (checks.some(c => c.status === "running")) timer = setTimeout(refresh, 1500);
}

const FAULTS = {
  "unhandled-svc": "The program made a Linux system call that Ounce Core does not support yet.",
  "unimplemented": "The program uses a processor instruction that Ounce Core does not support yet.",
  "fault": "The program crashed while it was running.",
  "break": "The program stopped itself because it hit an error.",
  "halt": "The program's processor stopped unexpectedly.",
  "loader": "The program could not be loaded. The file may be damaged or built for something else.",
};

function describeRun(d) {
  const first = d.engines.find(e => FAULTS[e.stop.kind]);
  return first ? FAULTS[first.stop.kind] : null;
}

// What to tell the person: one of four outcomes, in plain words, plus what to do next.
// Linux programs run on Ounce Core's two engines only (`run-elf` has no native engine), so there is no run on this computer.
function outcome(d) {
  const v = d.verdict, hr = d.host_reference;
  if (hr && hr.status === "differs") {
    const f = hr.first_difference;
    return { tone: "bad", label: LABELS.differ, headline: "The output does not match the recorded reference.",
      why: "The program finished, but its output differs from the output recorded from a native build of the same program" + (f ? ", starting at line " + f.line + "." : "."),
      next: ["Send a report so this can be investigated. It includes the details below."], report: true };
  }
  if (!d.engines.length || d.engines.every(e => e.stop.kind === "unknown")) {
    const note = (d.engines.find(e => e.note) || {}).note;
    return { tone: "bad", label: LABELS.fail, headline: "The check could not start the program.",
      why: note || "Ounce Core did not report how the program ended.", next: ["Check that the program is a valid static Linux ARM64 program and try again. If it keeps happening, send a report."], report: true };
  }
  switch (v.kind) {
    case "agrees": {
      if (d.machine_check) {
        const arm = d.machine_check.arm_hardware || {};
        const armLine = arm.status === "matches"
          ? "Live engines agreed and matched recorded real ARM hardware (" + arm.date + ", run " + arm.run_id + ")."
          : "All live engines agreed.";
        return { tone: "ok", label: LABELS.match,
          headline: d.machine_check.headline || "Live engines agreed",
          why: armLine + " Machine check only — see Science Check below.",
          next: ["Read both the Machine Check and Science Check boxes below, or test \"Run without data\" to verify empty input shows \"Could not check\"."] };
      }
      if (hr && hr.status === "matches") return { tone: "ok", label: LABELS.match,
        headline: "The output matches the recorded reference.",
        why: "The program finished and printed exactly the output recorded from a native build of the same program (" + hr.expected_lines + " lines for " + hr.harness + "). It was run on Ounce Core's engines only, not on " + COMPUTER + "." + (d.engines.length < 2 ? "" : " The engines also agreed with each other."), next: ["Nothing more to do."] };
      return { tone: "ok", label: LABELS.match,
        headline: "Both of Ounce Core's engines agreed.",
        why: "Tier-3 and Tier-4 ended the same way and printed identical output. Linux programs are not run on " + COMPUTER + ", so this does not show it matches real hardware.",
        next: ["For one of the known test programs, turn on \"Compare with the recorded reference\" under Advanced and check again."] };
    }
    case "unchecked": return { tone: "none", label: LABELS.unchecked,
      headline: "Nothing here shows the result is right or wrong.",
      why: v.detail,
      next: ["Check that the program has the data it needs and prints its results. To compare, use both engines, or a known test program with its recorded reference."] };
    case "diverges": {
      const refd = hr && hr.status === "differs";
      return { tone: "bad", label: LABELS.differ,
        headline: refd ? "Ounce Core's output differs from the recorded reference." : "Ounce Core's two engines gave different results.",
        why: "Both finished, but they did not end the same way or write the same output. " + (v.diff ? "The first difference is below." : "The details show where."),
        next: ["Send a report so this can be investigated. It includes the details below."], report: true };
    }
    case "unfinished": return { tone: "warn", label: LABELS.fail,
      headline: "The program did not finish within the limit.",
      why: "It was still running when the step limit or time limit was reached. Programs that wait for input or a timer may never finish on their own.",
      next: ["Raise the step limit under Advanced and check again."],
      again: { label: "Check again with a larger limit", opts: { budget: Math.min((d.budget || config.default_budget) * 10, 100000000000) } } };
    case "fails": default: {
      const reason = describeRun(d) || "The program stopped with an error.";
      const next = ["Both engines stop the same way, so this does not say whether the program or Ounce Core is at fault. Linux programs cannot be run on " + COMPUTER + " here."];
      if (d.engines.some(e => e.stop.kind === "loader")) next.unshift("Check that the file is a complete, unmodified static AArch64 program, then try again.");
      next.push("If you think Ounce Core is at fault, send a report.");
      return { tone: "bad", label: LABELS.fail, headline: reason, why: "The check stopped before the program finished. The details show exactly where.", next, report: true };
    }
  }
}

// The report comes from report.js, so the button and Copy details agree.
const reportContext = () => ({ config, platform: navigator.platform });
const reportText = (d, o) => OunceReport.text(d, o, reportContext());
const reportUrl = (d, o) => OunceReport.url(d, o, reportContext());

// Opens the report form in a new tab.
function report(d, o) {
  const url = reportUrl(d, o);
  if (!window.open(url, "_blank", "noopener")) location.assign(url);
}

// The saved report: the answer in words first, then the same details Report This Problem carries.
function reportFile(d, o) {
  return [o.label, "", o.headline, o.why, "", "What to do next:", ...o.next.map(t => "- " + t), "", reportText(d, o), ""].join("\n");
}

// Saves the report as a text file (a download).
function saveReport(d, o) {
  const text = reportFile(d, o), name = d.name.replace(/\.elf$/i, "") + " - report.txt";
  const link = el("a", { href: URL.createObjectURL(new Blob([text], { type: "text/plain" })), download: name });
  document.body.append(link); link.click(); link.remove();
}

// The prefilled problem report, the same as the button produces, for the check on
// screen (or the newest finished one). Null when there is no finished check yet.
function reportRequest() {
  const d = detail && detail.status !== "running" ? detail : null;
  if (!d) return null;
  const o = outcome(d);
  return { url: reportUrl(d, o), text: reportText(d, o) };
}

async function copy(text, button) {
  try { await navigator.clipboard.writeText(text); button.textContent = "Copied"; }
  catch (_) { button.textContent = "Could not copy"; }
  setTimeout(() => { button.textContent = "Copy details"; }, 2000);
}

function evidence(d) {
  const rows = d.engines.map(e => {
    const tag = e.stop.kind === "exited" ? [d.verdict.kind === "unchecked" ? "mut" : "ok", "finished"] : ["warn", "did not finish"];
    return el("tr", {}, el("td", {}, engineName(e.engine)), el("td", {}, e.stop.line || e.stop.kind), el("td", {}, e.seconds + " s"), el("td", {}, el("span", { class: "pill " + tag[0] }, tag[1])));
  });
  const parts = [el("table", {}, el("thead", {}, el("tr", {}, el("th", {}, "Engine"), el("th", {}, "How it ended"), el("th", {}, "Time"), el("th", {}, "Outcome"))), el("tbody", {}, rows))];
  const x = d.verdict.diff;
  if (x) parts.push(el("div", { class: "diff" }, el("div", {}, x.path + (x.line ? ", line " + x.line : "")),
    x.note ? el("div", {}, x.note) : [el("div", { class: "a" }, x.a_label + ": " + x.a), el("div", { class: "b" }, x.b_label + ": " + x.b)]));
  if (d.native_note) parts.push(el("p", { class: "help" }, d.native_note));
  const hr = d.host_reference;
  if (hr) {
    const f = hr.first_difference;
    parts.push(el("p", { class: "help" }, hr.status === "matches" ? "Recorded reference: identical (" + hr.expected_lines + " lines)." :
      hr.status === "differs" ? "Recorded reference: differs" + (f ? " at line " + f.line + "." : ".") : "Recorded reference: " + (hr.note || hr.status) ));
    if (f) parts.push(el("div", { class: "diff" }, el("div", { class: "b" }, "Expected: " + (f.expected ?? "(no line)")), el("div", { class: "a" }, "Got: " + (f.actual ?? "(no line)"))));
  }
  return parts;
}

function details(d) {
  const facts = el("dl", { class: "facts" },
    el("dt", {}, "Program"), el("dd", {}, d.name), el("dt", {}, "Size"), el("dd", {}, fmt(d.bytes) + " bytes"),
    el("dt", {}, "Type"), el("dd", {}, "Linux ARM64 program (static ELF), run with run-elf on Tier-3 and Tier-4"),
    el("dt", {}, "SHA-256"), el("dd", { class: "mono" }, d.sha256),
    el("dt", {}, "Step limit"), el("dd", {}, fmt(d.budget || config.default_budget)),
    el("dt", {}, "Compared"), el("dd", {}, "Tier-3 against Tier-4: " + (Object.keys((d.engines[0] || { files: {} }).files).join(", ") || "nothing written")));
  const logs = d.engines.map(e => el("div", { class: "engine" }, el("h4", {}, engineName(e.engine)), el("pre", {}, e.log_tail.join("\n") || "(no output)")));
  return [facts, el("h3", {}, "Last lines of each log"), logs, el("p", { class: "help" }, d.verdict.detail ? "Technical summary: " + d.verdict.detail : "")];
}

// The progress state: what is happening now, in the three steps the person can follow.
function busyView(name, loading, d) {
  const where = "the engines";
  const step = (text, on) => el("span", { class: on ? "on" : "", "aria-current": on ? "step" : false }, text);
  return el("div", { class: "verdict busy", role: "status" }, el("div", { class: "label" }, "Checking " + name + "…"),
    el("p", { class: "why" }, "Running the program on " + where + ". Long programs can take a minute or two."),
    el("div", { class: "steps" }, step("Load program", loading), step("Run on engines", !loading), step("Compare results", false)),
    el("div", { class: "bar", "aria-hidden": "true" }));
}

function saveReceipt(d) {
  if (!d.receipt) return;
  const text = JSON.stringify({ id: d.id, name: d.name, machine_check: d.machine_check, science_check: d.science_check, receipt: d.receipt }, null, 2) + "\n";
  const link = el("a", { href: URL.createObjectURL(new Blob([text], { type: "application/json" })), download: (d.id || "check") + "-receipt.json" });
  document.body.append(link); link.click(); link.remove();
}

function renderBoxes(d) {
  if (!d.machine_check && !d.science_check) return null;
  const mc = d.machine_check || {};
  const sc = d.science_check || {};
  const arm = mc.arm_hardware || {};
  const mcTone = mc.status === "matches" || mc.status === "live_agrees" ? "ok" : mc.status === "unchecked" ? "none" : "bad";
  const armText = arm.recorded
    ? "ARM hardware (" + (arm.status === "matches" ? "matched" : arm.status || "recorded") + " — recorded " + arm.date + ", run " + arm.run_id + ")"
    : "ARM hardware: not compared";
  const machineBox = el("div", { class: "box " + mcTone, id: "machineBox" },
    el("h3", {}, "Machine Check"),
    el("div", { class: "box-head" }, mc.headline || "Could not check"),
    el("p", {}, mc.detail || ""),
    el("p", { class: "box-note" }, "Live engines: " + ((mc.live_engines || []).join(", ") || "none") + " · " + armText)
  );
  const scienceBox = el("div", { class: "box none", id: "scienceBox" },
    el("h3", {}, "Science Check"),
    el("div", { class: "box-head" }, sc.headline || "Not compared with a paper."),
    el("p", {}, sc.note || "No scientific or paper pass mark."),
    el("p", { class: "box-note" }, "This never shows the science is true in nature.")
  );
  return el("div", { class: "boxes" }, machineBox, scienceBox);
}

function renderOrbits(d) {
  const orb = d.orbits;
  if (!orb || !orb.positions || !orb.positions.length) return null;
  const chips = el("div", { class: "chips" }, (orb.satellites || []).map(s => el("span", { class: "chip" }, s)));
  const rows = orb.positions.map(p => el("tr", {},
    el("td", {}, p.satellite),
    el("td", {}, p.minutes + " min"),
    el("td", { class: "mono" }, String(p.x_km)),
    el("td", { class: "mono" }, String(p.y_km)),
    el("td", { class: "mono" }, String(p.z_km)),
    el("td", { class: "mono" }, String(p.alt_km)),
    el("td", { class: "mono" }, String(p.speed_kms))
  ));
  return el("div", { class: "orbits-card", id: "orbitsCard" },
    el("h3", {}, fmt(orb.points) + " positions worked out live (" + fmt(orb.ok) + " ok)"),
    chips,
    el("div", { class: "table-wrap" }, el("table", {},
      el("thead", {}, el("tr", {}, el("th", {}, "Satellite"), el("th", {}, "Epoch offset"), el("th", {}, "X (km)"), el("th", {}, "Y (km)"), el("th", {}, "Z (km)"), el("th", {}, "Alt (km)"), el("th", {}, "Speed (km/s)"))),
      el("tbody", {}, rows)
    ))
  );
}

function renderReceipt(d) {
  const r = d.receipt;
  if (!r) return null;
  const m = r.machine || {};
  const machineStr = [m.os, m.os_version, m.arch, m.chip].filter(Boolean).join(", ");
  return el("div", { class: "receipt-card", id: "receiptCard" },
    el("h3", {}, "Receipt"),
    el("dl", { class: "facts" },
      el("dt", {}, "Program"), el("dd", {}, r.program || d.name),
      el("dt", {}, "Program SHA-256"), el("dd", { class: "mono" }, r.program_sha256 || "none"),
      el("dt", {}, "Data"), el("dd", {}, r.data || "none"),
      el("dt", {}, "Data SHA-256"), el("dd", { class: "mono" }, r.data_sha256 || "none (no data)"),
      el("dt", {}, "Output SHA-256"), el("dd", { class: "mono" }, r.output_sha256 || "none"),
      el("dt", {}, "Command"), el("dd", { class: "mono" }, r.command || ""),
      el("dt", {}, "Machine"), el("dd", {}, machineStr || COMPUTER),
      el("dt", {}, "Date"), el("dd", {}, r.date_utc || "")
    ),
    el("div", { class: "actions" }, el("button", { type: "button", onclick: () => saveReceipt(d) }, "Save Receipt…"))
  );
}

function renderResult() {
  const sec = $("result"), body = $("resultBody");
  const showBusy = starting && !detail;
  sec.hidden = !detail && !showBusy;
  body.replaceChildren();
  if (showBusy) return body.append(busyView(staged ? staged.name : "the program", true));
  if (!detail) return;
  const d = detail;
  body.append(el("div", { class: "run-head" }, el("span", { class: "run-name" }, d.name), el("span", { class: "run-meta mono" }, d.sha256.slice(0, 12) + " · " + fmt(d.bytes) + " bytes")));
  const wait = MIN_BUSY_MS - (Date.now() - busySince);
  if (d.status === "running" || (wait > 0 && announced !== d.id && busySince)) {
    body.append(busyView(d.name, false, d));
    if (d.status !== "running") setTimeout(renderResult, wait + 20);
    return;
  }
  const o = outcome(d);
  const verdict = el("div", { class: "verdict " + o.tone, tabindex: "-1", id: "verdict" }, el("div", { class: "label" }, o.label), el("p", { class: "headline" }, o.headline), el("p", { class: "why" }, o.why));
  const acts = [];
  if (o.again) acts.push(el("button", { type: "button", class: "primary", onclick: () => rerun(o.again.opts) }, o.again.label));
  if (o.report) acts.push(el("button", { type: "button", class: o.again ? "" : "primary", onclick: () => report(d, o) }, "Report This Problem"), el("button", { type: "button", onclick: ev => copy(reportText(d, o), ev.target) }, "Copy details"));
  acts.push(el("button", { type: "button", onclick: () => saveReport(d, o) }, "Save Report…"), el("button", { type: "button", onclick: reset }, "Check another program"));
  verdict.append(el("div", { class: "next" }, el("h3", {}, "What to do next"), o.next.map(t => el("p", {}, t)), el("div", { class: "actions" }, acts)));
  body.append(verdict);
  const boxes = renderBoxes(d);
  if (boxes) body.append(boxes);
  const orbitsCard = renderOrbits(d);
  if (orbitsCard) body.append(orbitsCard);
  const receiptCard = renderReceipt(d);
  if (receiptCard) body.append(receiptCard);
  body.append(el("div", { class: "more" },
    el("details", {}, el("summary", {}, "Evidence"), el("div", {}, evidence(d))),
    el("details", {}, el("summary", {}, "Details"), el("div", {}, details(d)))));
  if (announced !== d.id) { announced = d.id; verdict.focus({ preventScroll: false }); }
}

async function rerun(opts) {
  // A program the app uploaded is not staged yet: ask the server for it.
  if (!staged && cur) await stage(cur);
  if (!staged) { reset(); return chooseError("Choose the program again to check it with different settings."); }
  setOptions(opts);
  startCheck();
}

function reset() {
  cur = null; detail = null; announced = null;
  render();
  $("chooseError").hidden = true;
  $("drop").focus();
  window.scrollTo(0, 0);
}

// ---------- recent checks ----------

function outcomeOf(c) {
  if (c.status === "running") return "Checking";
  return { matches: LABELS.match, agrees: LABELS.match, diverges: LABELS.differ, fails: LABELS.fail, unfinished: LABELS.fail, unchecked: LABELS.unchecked }[c.kind] || "Done";
}

function renderList() {
  const l = $("list");
  l.replaceChildren();
  $("recent").hidden = !checks.length;
  $("first").hidden = !!checks.length || !!staged;
  $("recentSummary").textContent = "Recent checks (" + checks.length + ")";
  for (const c of checks) l.append(el("li", {}, el("button", { type: "button", "aria-current": c.id === cur ? "true" : "false", onclick: () => { showCheck(c.id); $("result").scrollIntoView(); } },
    el("span", { class: "n" }, c.name), el("span", { class: "run-meta" }, outcomeOf(c)))));
}

function render() { renderList(); renderResult(); }

// ---------- recorded receipts ----------
// Read-only entries for runs that happened elsewhere, shown beside "Real satellite orbits". Nothing here runs a check.
// `checked` is the number of rows or instructions a check covered; 0 is always "Could not check". Only a check that
// ran on Ounce Core (`ran_on_ounce`) and matched can be "verified" (green). A native Python run is "Recorded".
const ARTIFACTS = "https://github.com/hffgzktbcc-blip/ounce-artifacts/";
const CORE_REPO = "https://github.com/hffgzktbcc-blip/ounce-core/";
const RECEIPTS = [
  {
    id: "analogue-hawking",
    title: "Analogue Hawking (small TWA config, 2026-12-09-ounce-core)",
    machine: {
      status: "verified", checked: 5153264108, ran_on_ounce: true,
      headline: "Matches the Apple M3 byte for byte",
      detail: "Ran 5,153,264,108 ARM64 instructions of tools/analogue-hawking/hawking_tw.py (Python, NumPy and SciPy in an Ubuntu 24.04 arm64 rootfs; N=512, 8 trajectories, t=4) inside ounce-core on the interpreter, Tier-3 and Tier-4. The output matches the Apple M3 chip byte for byte.",
    },
    science: {
      status: "recorded", checked: null, ran_on_ounce: false,
      headline: "Recorded 2 Dec 2026 x86-64 run",
      detail: "analogue-hawking/2026-12-02, compared with Bogoliubov theory and dispersion kinematics: stationarity residual < 1e-10, a -3.6e-5 correlation dip at rho=1.25, inside the predicted window (rho up to 1.60), flat controls. A 13 Dec repeat with a new seed narrowly missed its pass mark (2.84 sigma, 3 needed). On 26 Dec the full-length run was repeated on Arm chips: a new seed with 8,000 samples per case met the mark (5.01 sigma), and 480 of its 6,000 trajectories with the 2 Dec seed also ran under ounce-core, identical to the chip.",
    },
    links: [
      { label: "ounce-core#992", href: CORE_REPO + "pull/992" },
      { label: "ounce-artifacts#13", href: ARTIFACTS + "pull/13" },
      { label: "analogue-hawking/2026-12-09-ounce-core", href: ARTIFACTS + "tree/main/analogue-hawking/2026-12-09-ounce-core" },
      { label: "analogue-hawking/2026-12-02", href: ARTIFACTS + "tree/main/analogue-hawking/2026-12-02" },
      { label: "analogue-hawking/2026-12-26-full-length", href: ARTIFACTS + "tree/main/analogue-hawking/2026-12-26-full-length" },
    ],
  },
  {
    id: "s42496",
    title: "Paper Check #1: Low-Thrust Lunar Orbits (s42496, De Leo & Pontani 2022)",
    machine: {
      status: "unchecked", checked: 0, ran_on_ounce: false,
      headline: "Could not check",
      detail: "Run natively in Python stdlib, not executed on ounce-core.",
    },
    science: {
      status: "mismatch", checked: 4, passed: 0, ran_on_ounce: false,
      headline: "0 of 4 Table 2 rows pass",
      detail: "Pre-set tolerances, 48 readings. Orbit (a) is a near miss; (b) to (d) fail to close.",
    },
    links: [
      { label: "ounce-core#975", href: CORE_REPO + "pull/975" },
      { label: "papers/s42496/2026-12-08", href: ARTIFACTS + "tree/main/papers/s42496/2026-12-08" },
    ],
  },
  {
    id: "2202.03401",
    title: "Paper Check #2: Exoplanet Transit Ephemerides (2202.03401, Ivshina & Winn 2022)",
    machine: {
      status: "verified", checked: 97203503380, ran_on_ounce: true,
      headline: "All three engines match the Apple M3",
      detail: "check.py (Python 3.12 standard library, Ubuntu 24.04 arm64 root) printed the same 432 lines as the Apple M3 (Docker arm64) on the plain interpreter, Tier-3 and Tier-4 (97,203,503,380 instructions on Tier-4, about 45 minutes; the other two took 81 and 83 minutes). The engines share one decoder, so this is regression evidence only, and both sides are ARM64.",
    },
    science: {
      status: "partial", checked: 324, passed: 247, ran_on_ounce: false,
      headline: "247 of 324 refitted rows pass all 7 marks",
      detail: "218 of 382 claimed P/T0 ephemerides match the fitted observations (102 outside reported errors, 61 could not check, 1 no obs). 9 of 10 period changes match (the WASP-12 error bar differs).",
    },
    links: [
      { label: "ounce-core#988", href: CORE_REPO + "pull/988" },
      { label: "papers/2202.03401/2026-12-09", href: ARTIFACTS + "tree/main/papers/2202.03401/2026-12-09" },
    ],
  },
];

// How one recorded check is shown. 0 checked is never green; neither is anything that did not run on Ounce Core.
function receiptCheckView(c) {
  const recorded = c.ran_on_ounce ? "Verified" : "Recorded";
  if (c.checked === 0) return { tone: "none", label: LABELS.unchecked, badge: recorded === "Verified" ? "Not run" : recorded };
  if (c.status === "verified" && c.ran_on_ounce) return { tone: "ok", label: "Verified", badge: "Verified" };
  if (c.status === "mismatch") return { tone: "bad", label: "Did not match", badge: "Recorded" };
  if (c.status === "partial") return { tone: "warn", label: "Partly matched", badge: "Recorded" };
  return { tone: "none", label: "Recorded", badge: "Recorded" };
}

function receiptBox(title, c) {
  const v = receiptCheckView(c);
  return el("div", { class: "box " + v.tone },
    el("h3", {}, title),
    el("div", { class: "box-head" }, v.label, " ", el("span", { class: "badge" }, v.badge)),
    c.headline !== v.label && el("p", {}, c.headline),
    el("p", { class: "box-note" }, c.detail));
}

function receiptView(r) {
  return el("article", { class: "recorded-receipt", id: "receipt-" + r.id },
    el("h3", {}, r.title),
    el("div", { class: "boxes" }, receiptBox("Machine Check", r.machine), receiptBox("Science Check", r.science)),
    el("p", { class: "box-note" }, "Recorded: ", r.links.map((l, i) => [i ? " · " : "", el("a", { href: l.href, rel: "noopener noreferrer" }, l.label)])));
}

function renderRecordedReceipts() {
  const list = $("receiptList");
  if (list) list.replaceChildren(...RECEIPTS.map(receiptView));
}

// ---------- wiring ----------

function wire() {
  const drop = $("drop");
  drop.onclick = () => $("file").click();
  $("file").onchange = e => { stage(e.target.files[0]); e.target.value = ""; };
  drop.ondragover = e => { e.preventDefault(); drop.classList.add("over"); };
  drop.ondragleave = () => drop.classList.remove("over");
  drop.ondrop = e => { e.preventDefault(); drop.classList.remove("over"); if (e.dataTransfer.files[0]) stage(e.dataTransfer.files[0]); };
  document.addEventListener("dragover", e => e.preventDefault());
  document.addEventListener("drop", e => { e.preventDefault(); if (e.dataTransfer.files[0]) stage(e.dataTransfer.files[0]); });
  $("another").onclick = () => $("file").click();
  for (const id of ["engines", "budget", "reference"]) $(id).addEventListener("input", () => { describeSettings(); saveSettings(); });
  $("go").onclick = startCheck;
  if ($("runOrbits")) $("runOrbits").onclick = () => startOrbits(false);
  if ($("runOrbitsEmpty")) $("runOrbitsEmpty").onclick = () => startOrbits(true);
  $("budget").addEventListener("keydown", e => { if (e.key === "Enter") startCheck(); });
}

// The page-level actions a test may call.
window.OunceWorkbench = {
  choose: () => $("file").click(),
  options, setOptions, queryString,
  pick: id => showCheck(id, true),
  runRealOrbits: (noData = false) => startOrbits(noData),
  stage, reportRequest,
  reset,
};

(async function init() {
  wire();
  renderRecordedReceipts();
  try { config = { ...config, ...(await api("/api/config")) }; } catch (_) { /* older server: keep defaults */ }
  setupAvailability();
  loadSettings();
  describeSettings();
  renderStaged();
  refresh();
})();
