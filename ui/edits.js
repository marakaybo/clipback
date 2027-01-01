// Незаконченные правки клипов: отрезок, монтаж, дорожки и их громкость. Заглянули в соседний клип,
// сохранился новый повтор или клип переименовали — правка ждёт на своём месте.
// Правка привязана к пути и времени изменения файла: к заменённому файлу старая не подойдёт.

(function () {
  const MAX = 60; // правок в памяти
  const KEEP_MS = 12 * 3600e3; // правка с прошлого вечера никому не нужна
  const EPS = 0.01;
  // пути в Windows не различают регистр
  const key = (path) => path.toLowerCase();

  const Edits = {
    /// Отличается ли состояние от того, каким клип открылся (он может открываться с последних 30 с).
    changed(opened, st) {
      const m = st.montage;
      return (
        Math.abs(st.inT - opened.inT) > EPS ||
        Math.abs(st.outT - opened.outT) > EPS ||
        Object.values(st.trackOn).some((on) => on === false) ||
        Object.values(st.trackVol).some((v) => v !== 100) ||
        (!!m && (!!m.cur || m.undo.length > 0 || m.redo.length > 0 || m.anchor != null))
      );
    },

    create(saved = [], now = Date.now) {
      const map = new Map();
      for (const [k, e] of saved) if (e && now() - e.at < KEEP_MS) map.set(k, e);
      return {
        put(clip, st) {
          const k = key(clip.path);
          map.delete(k); // свежая правка — в конец
          map.set(k, { ...st, modified: clip.modified, at: now() });
          while (map.size > MAX) map.delete(map.keys().next().value);
        },
        /// Правка этого клипа или null. Файл уже другой — правка выбрасывается.
        get(clip) {
          const e = map.get(key(clip.path));
          if (!e) return null;
          if (e.modified === clip.modified) return e;
          map.delete(key(clip.path));
          return null;
        },
        /// Файл переименовали — правка идёт за ним.
        move(from, clip) {
          const e = map.get(key(from));
          if (!e) return;
          map.delete(key(from));
          map.set(key(clip.path), { ...e, modified: clip.modified });
        },
        drop: (path) => map.delete(key(path)),
        dump: () => [...map],
      };
    },
  };

  if (typeof module !== "undefined" && module.exports) module.exports = { Edits };
  else window.Edits = Edits;
})();
