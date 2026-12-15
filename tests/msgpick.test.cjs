// Tests for the pure message-container picker inside probe.js.
// The picker code is extracted verbatim from probe.js so the test
// exercises the real logic, not a copy. Descriptors describe the
// anchor element and each ancestor above it, nearest first.
const assert = require("assert");
const fs = require("fs");
const path = require("path");

const probe = fs.readFileSync(
  path.join(__dirname, "..", "src-tauri", "src", "probe.js"), "utf8");
const begin = probe.indexOf("// PURE-MSG-PICK-BEGIN");
const end = probe.indexOf("// PURE-MSG-PICK-END");
assert.ok(begin !== -1 && end > begin, "pure picker markers missing");
const code = probe.slice(begin, end);
const pickMessageContainer =
  new Function(code + "\nreturn pickMessageContainer;")();

function level(over) {
  return Object.assign({
    textLength: 0, copyCount: 1, containsComposer: false,
    inSidePanel: false, width: 640, composerWidth: 600
  }, over);
}

// Case from Agung's second test: a long multi-paragraph reply.
// Anchor is the copy-response button; ancestors widen from the
// action bar to the whole message, then the scroll list holds
// the previous message too (copyCount 2) and must stop the climb.
let picked = pickMessageContainer([
  level({ textLength: 0 }),                    // copy button itself
  level({ textLength: 30 }),                   // action bar
  level({ textLength: 147 }),                  // first paragraph only
  level({ textLength: 4500 }),                 // whole message: paragraphs, list, code
  level({ textLength: 4520 }),                 // message row
  level({ textLength: 9100, copyCount: 2 }),   // scroll list, previous message inside
  level({ textLength: 9500, copyCount: 2, containsComposer: true })
]);
assert.strictEqual(picked.index, 4, "must climb to the whole message row");
assert.strictEqual(picked.suspect, false);

// Short one-block reply like the coordinator JSON: message and
// row are nearly the same size, no truncation suspicion.
picked = pickMessageContainer([
  level({ textLength: 0 }),
  level({ textLength: 631 }),
  level({ textLength: 640 }),
  level({ textLength: 1500, copyCount: 2 })
]);
assert.strictEqual(picked.index, 2);
assert.strictEqual(picked.suspect, false);

// A bigger single-message ancestor rejected only by width:
// the pick is a fragment and must be flagged.
picked = pickMessageContainer([
  level({ textLength: 147 }),
  level({ textLength: 4500, width: 1400 }),
  level({ textLength: 9100, copyCount: 2, width: 1400 })
]);
assert.strictEqual(picked.index, 0);
assert.strictEqual(picked.suspect, true, "fragment must be flagged");

// Composer inside the very first container: nothing is picked.
picked = pickMessageContainer([
  level({ textLength: 500, containsComposer: true })
]);
assert.strictEqual(picked.index, -1);

// Side panel anchor: nothing is picked.
picked = pickMessageContainer([
  level({ textLength: 500, inSidePanel: true })
]);
assert.strictEqual(picked.index, -1);

// Message over the pull cap is flagged, not silently whole.
picked = pickMessageContainer([
  level({ textLength: 45000 }),
  level({ textLength: 46000, copyCount: 2 })
]);
assert.strictEqual(picked.index, 0);
assert.strictEqual(picked.suspect, true);

console.log("msgpick tests ok");
