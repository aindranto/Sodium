// Guard: t is the global i18n function. Any local t, or t. member
// access, means a rename shadowed it and panels die silently.
const fs = require("fs");
const file = process.argv[2] || "ui/main.js";
const lines = fs.readFileSync(file, "utf8").split("\n");
let bad = 0;
lines.forEach((line, i) => {
  const code = line.replace(/\/\/.*$/, "");
  if (/window\.SodiumI18n\.t/.test(code)) return;
  if (/\b(const|let|var)\s+t\b/.test(code) || /\bt\./.test(code)) {
    console.log(file + ":" + (i + 1) + ": " + line.trim());
    bad++;
  }
});
if (bad) { console.error(bad + " shadow t ditemukan"); process.exit(1); }
console.log("OK: tidak ada shadow t di " + file);
