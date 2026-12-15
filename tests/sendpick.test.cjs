// Tests for the pure send-button picker inside probe.js.
// The picker code is extracted verbatim from probe.js so the test
// exercises the real logic, not a copy.
const assert = require("assert");
const fs = require("fs");
const path = require("path");

const probe = fs.readFileSync(
  path.join(__dirname, "..", "src-tauri", "src", "probe.js"), "utf8");
const begin = probe.indexOf("// PURE-SEND-PICK-BEGIN");
const end = probe.indexOf("// PURE-SEND-PICK-END");
assert.ok(begin !== -1 && end > begin, "pure picker markers missing");
const code = probe.slice(begin, end);
const pickSendCandidate = new Function(code + "\nreturn pickSendCandidate;")();

// Composer pill geometry like Agung's screenshot: wide, low,
// send icon at the right edge, mic icon just left of it.
const composer = { left: 100, top: 800, right: 700, bottom: 856, width: 600, height: 56 };
function cand(over) {
  return Object.assign({
    index: 0, ariaLabel: "", title: "", text: "", disabled: false,
    type: "button", inScope: true,
    rect: { left: 640, top: 812, right: 672, bottom: 844, width: 32, height: 32 }
  }, over);
}

// Case from Agung's first test: a task card whose text contains
// "Kirim" must be rejected, the icon button must win.
let picked = pickSendCandidate([
  cand({ index: 0, text: "Kirim ulang 60 order format baru", inScope: false,
         rect: { left: 120, top: 200, right: 680, bottom: 260, width: 560, height: 60 } }),
  cand({ index: 1 }) // blue arrow icon, no text
], composer);
assert.strictEqual(picked.index, 1, "task card must not be clicked");

// Long-text card inside the scope is still rejected.
picked = pickSendCandidate([
  cand({ index: 0, text: "Kirim ulang 60 order format baru" }),
  cand({ index: 1 })
], composer);
assert.strictEqual(picked.index, 1);

// Mic icon left of send: rightmost icon wins.
picked = pickSendCandidate([
  cand({ index: 0, rect: { left: 596, top: 812, right: 628, bottom: 844, width: 32, height: 32 } }),
  cand({ index: 1 })
], composer);
assert.strictEqual(picked.index, 1);

// Plus button at the left edge is not a candidate.
picked = pickSendCandidate([
  cand({ index: 0, rect: { left: 116, top: 812, right: 148, bottom: 844, width: 32, height: 32 } })
], composer);
assert.strictEqual(picked.index, -1);

// aria-label send beats a plain icon, even if the icon is righter.
picked = pickSendCandidate([
  cand({ index: 0, ariaLabel: "Send message",
         rect: { left: 596, top: 812, right: 628, bottom: 844, width: 32, height: 32 } }),
  cand({ index: 1 })
], composer);
assert.strictEqual(picked.index, 0);
assert.strictEqual(picked.tier, 1);

// "kirim" in inner text alone does not count as a send label;
// a short text button without aria/title is not clicked.
picked = pickSendCandidate([
  cand({ index: 0, text: "Kirim" })
], composer);
assert.strictEqual(picked.index, -1);

// Disabled send icon and an approve button: nothing is clicked.
picked = pickSendCandidate([
  cand({ index: 0, disabled: true }),
  cand({ index: 1, ariaLabel: "Approve",
         rect: { left: 596, top: 812, right: 628, bottom: 844, width: 32, height: 32 } })
], composer);
assert.strictEqual(picked.index, -1);

// Button far above the composer (gift/phone row) is out of scope.
picked = pickSendCandidate([
  cand({ index: 0, inScope: false,
         rect: { left: 640, top: 40, right: 672, bottom: 72, width: 32, height: 32 } })
], composer);
assert.strictEqual(picked.index, -1);

// Send icon slightly right of the composer element still counts
// (textarea ends before the mic and send buttons).
picked = pickSendCandidate([
  cand({ index: 0, rect: { left: 748, top: 812, right: 780, bottom: 844, width: 32, height: 32 } })
], composer);
assert.strictEqual(picked.index, 0);

console.log("sendpick tests ok");
