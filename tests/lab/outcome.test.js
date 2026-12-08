"use strict";
// What the workbench page shows for a finished check (assets/lab/app.js). Only the part before the DOM wiring is loaded.
// Run: node tests/lab/outcome.test.js (tests/lab_report_js.rs runs it with `cargo test` when node is installed).
const assert = require("assert");
const fs = require("fs");
const path = require("path");

const source = fs.readFileSync(path.join(__dirname, "../../assets/lab/app.js"), "utf8").split("// ---------- wiring")[0];
const page = new Function("document", "navigator", source + "\nreturn { outcome, outcomeOf };")({ body: { dataset: {} } }, {});

const done = { kind: "exited", line: "" };
const check = (kind, host_reference = null) => ({ engines: [{ engine: "tier3", stop: done }, { engine: "tier4", stop: done }], verdict: { kind, detail: "The program printed nothing." }, host_reference });

// Nothing to check is neutral, even when the recorded reference says it matches.
for (const hr of [null, { status: "matches", expected_lines: 1, harness: "x" }, { status: "unknown-program" }]) {
  const o = page.outcome(check("unchecked", hr));
  assert.strictEqual(o.tone, "none");
  assert.strictEqual(o.label, "Could not check");
}
assert.strictEqual(page.outcomeOf({ status: "done", kind: "unchecked" }), "Could not check");
// A real difference from the reference still shows as one.
assert.strictEqual(page.outcome(check("unchecked", { status: "differs" })).tone, "bad");
assert.strictEqual(page.outcome(check("agrees")).tone, "ok");
// The grey tone has a style of its own.
const css = fs.readFileSync(path.join(__dirname, "../../assets/lab/app.css"), "utf8");
assert(css.includes(".verdict.none{"), "neutral verdict style");
assert(css.includes(".box.none{"), "neutral box style");

// Workbench HTML shows the honest top banner and Real satellite orbits buttons without inline scripts/styles.
const html = fs.readFileSync(path.join(__dirname, "../../assets/lab/index.html"), "utf8");
assert(html.includes("We cannot yet check a paper you drop in."), "top honest banner");
assert(html.includes('id="runOrbits"'), "Real satellite orbits button");
assert(html.includes('id="runOrbitsEmpty"'), "Run without data button");

// Orbit machine-check outcome is green on agreement with data, neutral on no-data.
const orbitsOk = {
  engines: [{ engine: "interpreter", stop: done }, { engine: "tier3", stop: done }, { engine: "tier4", stop: done }],
  verdict: { kind: "agrees", detail: "agreed" },
  machine_check: {
    status: "matches",
    headline: "Live engines agreed and matched recorded ARM hardware",
    arm_hardware: { recorded: true, date: "2026-12-02", run_id: "46833157538", status: "matches" },
  },
  science_check: { status: "not_compared", headline: "Not compared with a paper." },
};
assert.strictEqual(page.outcome(orbitsOk).tone, "ok");
assert(page.outcome(orbitsOk).why.includes("2026-12-02") && page.outcome(orbitsOk).why.includes("46833157538"));

const orbitsEmpty = { ...orbitsOk, verdict: { kind: "unchecked", detail: "0 points" } };
assert.strictEqual(page.outcome(orbitsEmpty).tone, "none");
assert.strictEqual(page.outcome(orbitsEmpty).label, "Could not check");
