// Превью списка между запусками (IndexedDB). Окно в трее закрывается совсем, и без этого при каждом
// открытии пришлось бы заново открывать каждое видео ради одного кадра.
// Скрытые записи сюда не попадают никогда; запись скрыли — её превью удаляется сразу.

(function () {
  const DB = "clipback.thumbs", STORE = "t";
  const MAX = 500; // свежих клипов; превью около 5 КБ, всего — не больше нескольких МБ

  /// Ключи клипов, чьи превью можно хранить.
  function allowed(list, key, max = MAX) {
    const ok = list.filter((c) => !c.hidden && !c.broken && !c.demo);
    ok.sort((a, b) => b.modified - a.modified);
    return new Set(ok.slice(0, max).map(key));
  }

  const done = (req) => new Promise((res, rej) => ((req.onsuccess = () => res(req.result)), (req.onerror = () => rej(req.error))));

  /// key(clip) — путь и время изменения: у изменённого файла превью другое.
  function create(key) {
    let keep = new Set();
    let db = null; // обещание базы; не открылась — живём без неё, превью рисуются как раньше
    const store = async (mode) => {
      if (!db) {
        const req = indexedDB.open(DB, 1);
        req.onupgradeneeded = () => req.result.createObjectStore(STORE);
        db = done(req);
      }
      return (await db).transaction(STORE, mode).objectStore(STORE);
    };
    const drop = async (keys) => {
      if (!keys.length) return;
      const s = await store("readwrite");
      for (const k of keys) s.delete(k);
    };

    return {
      /// Список клипов обновился: лишнее забыть.
      async sync(list) {
        keep = allowed(list, key);
        try {
          const have = await done((await store("readonly")).getAllKeys());
          await drop(have.filter((k) => !keep.has(k)));
        } catch {}
      },
      /// Картинка превью (canvas w×h) или null.
      async get(c, w, h) {
        if (c.hidden) return null;
        try {
          const blob = await done((await store("readonly")).get(key(c)));
          if (!blob) return null;
          const bmp = await createImageBitmap(blob);
          const cv = document.createElement("canvas");
          cv.width = w; cv.height = h;
          cv.getContext("2d").drawImage(bmp, 0, 0, w, h);
          bmp.close();
          return cv;
        } catch {
          return null;
        }
      },
      async put(c, cv) {
        try {
          const blob = await new Promise((res) => cv.toBlob(res, "image/webp", 0.8));
          const s = await store("readwrite");
          // запись могли скрыть или удалить, пока картинка готовилась
          if (blob && keep.has(key(c))) s.put(blob, key(c));
        } catch {}
      },
      /// Запись скрыли или показали снова, переименовали.
      forbid(c) {
        keep.delete(key(c));
        return drop([key(c)]).catch(() => {});
      },
      allow: (c) => keep.add(key(c)),
    };
  }

  const ThumbStore = { allowed, create };
  if (typeof module !== "undefined" && module.exports) module.exports = { ThumbStore };
  else window.ThumbStore = ThumbStore;
})();
