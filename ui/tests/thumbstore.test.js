// Какие превью можно хранить на диске: node ui/tests/thumbstore.test.js
const assert = require("assert");
const { ThumbStore } = require("../thumbstore.js");

let n = 0;
const t = (name, f) => (f(), n++);
const key = (c) => `${c.path}|${c.modified}`;
const clip = (path, modified, more = {}) => ({ path, modified, ...more });

t("скрытые, битые и демо-клипы не хранятся", () => {
  const list = [clip("a", 5), clip("b", 4, { hidden: true }), clip("c", 3, { broken: true }), clip("d", 2, { demo: true }), clip("e", 1)];
  assert.deepStrictEqual([...ThumbStore.allowed(list, key)], ["a|5", "e|1"]);
});

t("хранятся только самые свежие, в каком бы порядке ни пришёл список", () => {
  const list = [clip("old", 1), clip("new", 9), clip("mid", 5)];
  assert.deepStrictEqual([...ThumbStore.allowed(list, key, 2)], ["new|9", "mid|5"]);
  assert.strictEqual(list[0].path, "old", "сам список не переставляется");
});

t("скрытая запись не занимает место в пределе", () => {
  const list = [clip("h", 9, { hidden: true }), clip("a", 8), clip("b", 7)];
  assert.deepStrictEqual([...ThumbStore.allowed(list, key, 2)], ["a|8", "b|7"]);
});

t("изменённый файл — другой ключ", () => {
  assert.ok(!ThumbStore.allowed([clip("a", 6)], key).has("a|5"));
});

console.log(`все ${n} ок`);
