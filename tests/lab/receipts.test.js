"use strict";
// The recorded receipts on the workbench page (assets/lab/app.js, section "recorded receipts"): Analogue Hawking and
// Paper Check #1/#2. Only the part before the DOM wiring is loaded.
// Run: node tests/lab/receipts.test.js (tests/lab_report_js.rs runs it with `cargo test` when node is installed).
const assert = require("assert");
const fs = require("fs");
const path = require("path");

const root = path.join(__dirname, "../..");
const source = fs.readFileSync(path.join(root, "assets/lab/app.js"), "utf8").split("// ---------- wiring")[0];
const page = new Function("document", "navigator", source + "\nreturn { RECEIPTS, receiptView, receiptCheckView };")({ body: { dataset: {} } }, {});

const byId = Object.fromEntries(page.RECEIPTS.map(r => [r.id, r]));
assert.deepStrictEqual(Object.keys(byId).sort(), ["2202.03401", "analogue-hawking", "s42496"]);
const text = r => JSON.stringify(r);
const links = r => r.links.map(l => l.href);
const ART = "https://github.com/hffgzktbcc-blip/ounce-artifacts/";
const CORE = "https://github.com/hffgzktbcc-blip/ounce-core/";

// Analogue Hawking: the one Machine Check that ran on ounce-core and matched the Apple M3.
const hk = byId["analogue-hawking"];
assert(text(hk).includes("5,153,264,108") && text(hk).includes("hawking_tw.py") && text(hk).includes("N=512"), "Hawking machine numbers");
assert(text(hk).includes("2026-12-09-ounce-core") && text(hk).includes("analogue-hawking/2026-12-02"), "Hawking folders");
assert(text(hk).includes("1e-10") && text(hk).includes("-3.6e-5") && text(hk).includes("rho=1.25") && text(hk).includes("1.60") && text(hk).includes("2.84 sigma"), "Hawking science numbers");
assert(text(hk).includes("5.01 sigma") && text(hk).includes("480 of its 6,000") && !text(hk).includes("Not rerun on ounce-core"), "Hawking full-length run");
assert(links(hk).includes(ART + "tree/main/analogue-hawking/2026-12-26-full-length"));
assert(links(hk).includes(CORE + "pull/992") && links(hk).includes(ART + "pull/13"), "Hawking links");
assert(links(hk).includes(ART + "tree/main/analogue-hawking/2026-12-09-ounce-core"));
assert(links(hk).includes(ART + "tree/main/analogue-hawking/2026-12-02"));
assert.strictEqual(page.receiptCheckView(hk.machine).tone, "ok", "the verified Machine Check is the only green one");
assert.strictEqual(page.receiptCheckView(hk.machine).label, "Verified");
assert.notStrictEqual(page.receiptCheckView(hk.science).tone, "ok", "a recorded science run is not green");
assert.strictEqual(page.receiptCheckView(hk.science).label, "Recorded");

// Paper Check #1: 0 of 4 rows pass. Not green, and the Machine Check could not check.
const p1 = byId["s42496"];
assert(text(p1).includes("0 of 4") && text(p1).includes("48 readings") && text(p1).includes("De Leo") && text(p1).includes("Pontani"), "s42496 numbers");
assert(links(p1).includes(CORE + "pull/975") && links(p1).includes(ART + "tree/main/papers/s42496/2026-12-08"), "s42496 links");
assert.strictEqual(page.receiptCheckView(p1.science).tone, "bad");
assert.strictEqual(page.receiptCheckView(p1.science).label, "Did not match");

// Paper Check #2.
const p2 = byId["2202.03401"];
for (const s of ["247 of 324", "218 of 382", "102", "61", "9 of 10", "WASP-12", "Ivshina"]) assert(text(p2).includes(s), "2202.03401 has " + s);
assert(links(p2).includes(CORE + "pull/988") && links(p2).includes(ART + "tree/main/papers/2202.03401/2026-12-09"), "2202.03401 links");
assert.notStrictEqual(page.receiptCheckView(p2.science).tone, "ok", "a partial match is not green");

// Paper Check #1 ran natively only: never a green Machine Check, "Could not check", with a neutral Recorded badge.
{
  const v = page.receiptCheckView(p1.machine);
  assert.strictEqual(v.tone, "none");
  assert.strictEqual(v.label, "Could not check");
  assert.strictEqual(v.badge, "Recorded");
  assert(/Python stdlib/.test(text(p1.machine)) && /not executed on ounce-core/i.test(text(p1.machine)), "says what ran and where");
}
// Paper Check #2 ran inside ounce-core on all 3 engines and matched the chip: green machine box, and the text says it is regression evidence only.
{
  const v = page.receiptCheckView(p2.machine);
  assert.strictEqual(v.tone, "ok");
  assert.strictEqual(v.label, "Verified");
  assert(/All three engines/.test(text(p2.machine)) && /97,203,503,380/.test(text(p2.machine)), "says which engines and how big");
  assert(/one decoder/.test(text(p2.machine)) && /regression evidence only/.test(text(p2.machine)), "keeps the shared-decoder limit");
}

// Any check with 0 checked rows is "Could not check", whatever its status says.
for (const status of ["verified", "matches", "recorded", "ok"]) {
  for (const ran_on_ounce of [true, false]) {
    const v = page.receiptCheckView({ status, checked: 0, ran_on_ounce, headline: "x" });
    assert.strictEqual(v.tone, "none", status + " with 0 checked is neutral");
    assert.strictEqual(v.label, "Could not check");
  }
}
// A native-only run is never green, even when it claims verified rows.
assert.notStrictEqual(page.receiptCheckView({ status: "verified", checked: 5, ran_on_ounce: false }).tone, "ok");

// No copy says "never proof"; every receipt renders to DOM-free view data with the three checks' headlines.
assert(!/never proof/i.test(source) && !/never proof/i.test(fs.readFileSync(path.join(root, "assets/lab/index.html"), "utf8")));
for (const r of page.RECEIPTS) assert(r.title && r.machine.headline && r.science.headline, r.id + " has titles and headlines");

// The page has a place for them, with styles for every tone it uses, and no inline script or style.
const html = fs.readFileSync(path.join(root, "assets/lab/index.html"), "utf8");
assert(html.includes('id="recordedReceipts"'), "receipts section");
assert(html.indexOf('id="orbitsPreset"') < html.indexOf('id="recordedReceipts"') && html.indexOf('id="recordedReceipts"') < html.indexOf('id="choose"'), "right after Real satellite orbits");
const css = fs.readFileSync(path.join(root, "assets/lab/app.css"), "utf8");
assert(css.includes(".recorded-receipt{") && css.includes(".badge{"), "receipt styles");
