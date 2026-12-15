const assert = require("assert");
const { parsePlan, validatePlan } = require("../ui/plan.js");
const good = { tugas: "uji", member: [{ akun: "kru-2", peran: "peneliti", tugas: "kumpulkan bahan", bahan: "tugas Agung", hasil: "daftar", batas: "hanya membaca", selesai: "daftar terkirim", menunggu: [] }] };
assert.strictEqual(parsePlan("```json\n" + JSON.stringify(good) + "\n```").ok, true);
assert.strictEqual(parsePlan("tidak ada json").ok, false);
assert.deepStrictEqual(validatePlan(good, ["kru-1", "kru-2"], ["kru-1", "kru-2"]), []);
const missing = JSON.parse(JSON.stringify(good)); missing.member[0].peran = "";
assert.ok(validatePlan(missing, ["kru-1", "kru-2"], ["kru-1", "kru-2"]).length > 0);
const cycle = { member: [
  { akun: "kru-1", peran: "a", tugas: "a", bahan: "a", hasil: "a", batas: "a", selesai: "a", menunggu: ["kru-2"] },
  { akun: "kru-2", peran: "b", tugas: "b", bahan: "b", hasil: "b", batas: "b", selesai: "b", menunggu: ["kru-1"] }
]};
assert.ok(validatePlan(cycle, ["kru-1", "kru-2"], ["kru-1", "kru-2"]).some(e => e.includes("berputar")));
const notReady = validatePlan(good, ["kru-1", "kru-2"], ["kru-1"]);
assert.ok(notReady.some(e => e.includes("belum siap")));
console.log("plan tests ok");
