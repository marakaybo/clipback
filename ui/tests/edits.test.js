// Незаконченные правки клипов: node ui/tests/edits.test.js
const assert = require("assert");
const path = require("path");
const { Edits } = require(path.join(__dirname, "..", "edits.js"));
const { Cuts, History } = require(path.join(__dirname, "..", "montage.js"));

const clip = (p, modified = 1) => ({ path: p, modified });
const whole = { inT: 0, outT: 60 };
const state = (patch = {}) => ({ ...whole, t: 0, trackOn: {}, trackVol: {}, montage: { ...History().dump(), anchor: null }, ...patch });
let n = 0;
const t = (name, fn) => {
  fn();
  n++;
};

t("нетронутый клип — не правка", () => {
  assert.strictEqual(Edits.changed(whole, state()), false);
  // дорожку выключили и включили, громкость вернули
  assert.strictEqual(Edits.changed(whole, state({ trackOn: { 1: true }, trackVol: { 2: 100 } })), false);
  // клип открылся с последних 30 секунд — это настройка, а не правка
  assert.strictEqual(Edits.changed({ inT: 30, outT: 60 }, state({ inT: 30 })), false);
});

t("отрезок, дорожка, громкость, монтаж и начатая вырезка — правка", () => {
  const h = History();
  h.apply([{ s: 0, e: 10 }]);
  for (const st of [
    state({ inT: 5 }),
    state({ outT: 50 }),
    state({ trackOn: { 1: false } }),
    state({ trackVol: { 2: 40 } }),
    state({ montage: { ...h.dump(), anchor: null } }),
    state({ montage: { ...History().dump(), anchor: 12 } }),
  ]) assert.strictEqual(Edits.changed(whole, st), true, JSON.stringify(st));
  // всё отменили, но «повторить» ещё можно
  h.back();
  assert.strictEqual(Edits.changed(whole, state({ montage: { ...h.dump(), anchor: null } })), true);
});

t("правка ждёт своего клипа", () => {
  const e = Edits.create();
  e.put(clip("C:\\Клипы\\a.mp4"), state({ inT: 5 }));
  assert.strictEqual(e.get(clip("C:\\Клипы\\b.mp4")), null);
  assert.strictEqual(e.get(clip("c:\\клипы\\A.MP4")).inT, 5, "регистр в пути не важен");
  e.drop("C:\\Клипы\\a.mp4");
  assert.strictEqual(e.get(clip("C:\\Клипы\\a.mp4")), null);
});

t("файл заменили — старая правка к нему не подходит", () => {
  const e = Edits.create();
  e.put(clip("a", 1), state({ inT: 5 }));
  assert.strictEqual(e.get(clip("a", 2)), null);
  assert.strictEqual(e.get(clip("a", 1)), null, "и больше не вернётся");
});

t("переименовали — правка идёт за файлом", () => {
  const e = Edits.create();
  e.put(clip("a", 1), state({ inT: 5 }));
  e.move("a", clip("b", 1));
  assert.strictEqual(e.get(clip("a", 1)), null);
  assert.strictEqual(e.get(clip("b", 1)).inT, 5);
  e.move("нет такого", clip("c"));
  assert.strictEqual(e.get(clip("c")), null);
});

t("монтаж возвращается вместе с отменой", () => {
  const a = [{ s: 0, e: 60 }];
  const b = Cuts.removeRange(a, 10, 20, 1 / 60);
  const h = History();
  h.apply(a);
  h.apply(b);
  const e = Edits.create();
  e.put(clip("a"), state({ montage: { ...h.dump(), anchor: null } }));
  h.apply([]); // прежний плеер работает дальше и снимок не портит
  const back = History().load(e.get(clip("a")).montage);
  assert.deepStrictEqual(back.cur, [{ s: 0, e: 10 }, { s: 20, e: 60 }]);
  assert.ok(back.back());
  assert.deepStrictEqual(back.cur, a);
  assert.ok(back.forward());
  assert.deepStrictEqual(back.cur, b);
});

t("правки переживают закрытие окна, но не сутки", () => {
  let now = 1e12;
  const e = Edits.create([], () => now);
  e.put(clip("a"), state({ inT: 5 }));
  const saved = JSON.parse(JSON.stringify(e.dump()));
  assert.strictEqual(Edits.create(saved, () => now + 3600e3).get(clip("a")).inT, 5);
  assert.strictEqual(Edits.create(saved, () => now + 24 * 3600e3).get(clip("a")), null);
});

t("список правок не растёт без конца", () => {
  const e = Edits.create();
  for (let i = 0; i < 100; i++) e.put(clip(`c${i}`), state({ inT: 1 }));
  assert.strictEqual(e.dump().length, 60);
  assert.strictEqual(e.get(clip("c0")), null);
  assert.ok(e.get(clip("c99")));
});

console.log(`все ${n} ок`);
