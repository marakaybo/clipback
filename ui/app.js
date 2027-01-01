// Clipback — интерфейс: главное окно, оверлей и окно-уведомление.

const $ = (s, el = document) => el.querySelector(s);
const $$ = (s, el = document) => [...el.querySelectorAll(s)];
const MODE = document.documentElement.dataset.mode; // window | overlay | browser

// ---------- утилиты ----------
const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
// пути в Windows не различают регистр
const samePath = (a, b) => !!a && !!b && a.toLowerCase() === b.toLowerCase();

function fmt(t, dec = 2) {
  t = Math.max(0, t || 0);
  const m = Math.floor(t / 60);
  const s = t - m * 60;
  const ss = dec ? s.toFixed(dec).padStart(3 + dec, "0") : String(Math.floor(s)).padStart(2, "0");
  return `${m}:${ss}`;
}

function mb(bytes) {
  const m = bytes / 1048576;
  if (m >= 1024) return `${(m / 1024).toFixed(1)} ГБ`;
  if (m >= 10) return `${Math.round(m)} МБ`;
  return `${m.toFixed(1)} МБ`;
}

// Буфер повтора живёт в памяти: оценка размера и предупреждение, если он займёт
// больше четверти памяти компьютера (игре самой нужна память). Звук — 160 кбит/с на дорожку.
const RAM_SHARE = 0.25;
// Кодировщик в сложных сценах поднимается до peak × средний битрейт — считаем по верхней границе.
function bufferMem(mbps, minutes, tracks, total, peak = 1.5) {
  const bytes = ((mbps * peak * 1e6 + tracks * 160000) / 8) * minutes * 60;
  const warn = !!total && bytes > total * RAM_SHARE;
  const text = warn
    ? `до ${mb(bytes)} памяти — много для этого ПК (${Math.round(total / 2 ** 30)} ГБ)`
    : `до ${mb(bytes)} памяти`;
  return { bytes, warn, text };
}

function plural(n, [one, few, many]) {
  const a = n % 10, b = n % 100;
  if (a === 1 && b !== 11) return one;
  if (a >= 2 && a <= 4 && (b < 12 || b > 14)) return few;
  return many;
}

const MONTHS = ["января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря"];

function dayLabel(ms) {
  const d = new Date(ms);
  const today = new Date();
  const start = new Date(today.getFullYear(), today.getMonth(), today.getDate()).getTime();
  if (ms >= start) return "Сегодня";
  if (ms >= start - 864e5) return "Вчера";
  const y = d.getFullYear() === today.getFullYear() ? "" : ` ${d.getFullYear()}`;
  return `${d.getDate()} ${MONTHS[d.getMonth()]}${y}`;
}

function hhmm(ms) {
  const d = new Date(ms);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/// «Battlefield 6 2026-10-15 21-48-03» -> { game: "Battlefield 6", when: ms }
function parseName(name) {
  // после даты могут идти приписки: « (2)», « (отрезок)», « (монтаж)», « (отрезок) (2)»
  const m = /^(.*?) ?(\d{4})-(\d{2})-(\d{2}) (\d{2})-(\d{2})-(\d{2})((?: \([^)]*\)| правка)*)$/.exec(name);
  if (!m) return { game: null, when: null, cut: cutKind(name) };
  const when = new Date(+m[2], +m[3] - 1, +m[4], +m[5], +m[6], +m[7]).getTime();
  const generic = ["Clipback", "Запись", "Скриншот", "Кадр"];
  return { game: m[1] && !generic.includes(m[1]) ? m[1] : null, when, cut: cutKind(m[8]) };
}

function cutKind(s) {
  return /\(монтаж\)/.test(s) ? "монтаж" : /\(отрезок\)/.test(s) ? "отрезок" : null;
}

function clipTitle(c) {
  const p = parseName(c.name);
  if (p.when === null) return c.name;
  const base = p.game || (c.kind === "shot" ? "Скриншот" : /^Запись /.test(c.name) ? "Запись" : "Повтор");
  return p.cut ? `${base} — ${p.cut}` : base;
}

const ICONS = {
  replay: `<path d="M3 12a9 9 0 1 0 3-6.7"/><path d="M3 4v5h5"/>`,
  camera: `<path d="M4 8h3l2-3h6l2 3h3v11H4z"/><circle cx="12" cy="13" r="3.5"/>`,
  scissors: `<circle cx="6" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M20 4L8.1 15.9M14.5 14.5L20 20M8.1 8.1L12 12"/>`,
  copy: `<rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V5a1 1 0 0 0-1-1H5a1 1 0 0 0-1 1v10a1 1 0 0 0 1 1h3"/>`,
  trash: `<path d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13"/>`,
  folder: `<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>`,
  info: `<circle cx="12" cy="12" r="9"/><path d="M12 8h.01M11 12h1v5h1"/>`,
  error: `<circle cx="12" cy="12" r="9"/><path d="M12 8v5M12 16h.01"/>`,
  rec: `<circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="4" fill="currentColor" stroke="none"/>`,
  check: `<path d="M5 12l4 4L19 6"/>`,
};
const svg = (name) => `<svg viewBox="0 0 24 24">${ICONS[name] || ICONS.info}</svg>`;

main();

function main() {
  // ---------- состояние ----------
  const S = {
    state: null,
    clips: [],
    clip: null,
    filter: "all",
    t: 0,
    inT: 0,
    outT: 0,
    playing: false,
    loopSel: false,
    speed: 1,
    saveMode: "copy",
    busy: false,
    monitors: [],
    // только что сохранённый повтор — выделим его при следующем обновлении списка
    pendingSelect: null,
    // выбранные клипы (Ctrl/Shift-щелчок)
    picked: new Set(),
    // включённые звуковые дорожки для сохранения отрезка: { номер: да/нет }
    trackOn: {},
    // громкость дорожек в сохранённом отрезке, %: { номер: 0…200 } (нет — 100)
    trackVol: {},
    mixdown: false,
    mics: null,
    apps: null,
    exportQuality: "original",
  };

  // Спрятанное окно (оверлей, главное в трее или свёрнутое) ничего не читает и не декодирует:
  // список перечитается и видео откроется, только когда окно покажут.
  // __CLIPBACK_HIDDEN__ — программа запустилась сразу в трей.
  let winHidden = MODE === "overlay" || !!window.__CLIPBACK_HIDDEN__;
  let clipsDirty = false;
  // видео отпущено, пока окно спрятано (см. parkMedia)
  let parked = false;

  // Незаконченные правки клипов (ui/edits.js) и место, где остановились. Главное окно
  // в трее могут и вовсе закрыть — при следующем открытии всё возвращается.
  const SESSION = "clipback.session";
  let session = null;
  try {
    session = MODE === "overlay" ? null : JSON.parse(localStorageGet(SESSION));
  } catch {} // запись испорчена — начинаем с чистого листа
  const edits = Edits.create((session && session.edits) || []);
  let opened = { inT: 0, outT: 0 }; // отрезок, с которым клип открылся
  const editState = () => ({ inT: S.inT, outT: S.outT, t: S.t, trackOn: { ...S.trackOn }, trackVol: { ...S.trackVol }, montage: mt.dump() });
  const editable = () => !!S.clip && S.clip.kind === "video" && !S.clip.broken;
  const hasEdits = () => editable() && Edits.changed(opened, editState());
  function keepEdits() {
    if (!editable()) return;
    if (hasEdits()) edits.put(S.clip, editState());
    else edits.drop(S.clip.path);
  }
  function saveSession() {
    if (MODE === "overlay") return;
    keepEdits();
    localStorageSet(SESSION, JSON.stringify({
      at: Date.now(), path: S.clip && S.clip.path, t: S.t, filter: S.filter, game: S.game || null, favOnly: !!S.favOnly, edits: edits.dump(),
    }));
  }
  addEventListener("pagehide", saveSession);

  // ---------- уведомления в окне ----------
  // action: { label, run, ms } — кнопка в уведомлении (например, «Вернуть»)
  function toast(title, sub = "", icon = "info", action = null) {
    const t = document.createElement("div");
    t.className = "toast" + (icon === "error" ? " is-error" : "");
    t.innerHTML = `<div class="ticon">${svg(icon)}</div><div class="toast-text"><b></b><small></small></div>`;
    t.querySelector("b").textContent = title;
    t.querySelector("small").textContent = sub;
    t.title = sub; // длинная причина ошибки — целиком
    const close = () => {
      t.classList.add("out");
      setTimeout(() => t.remove(), 200);
    };
    if (action) {
      const b = document.createElement("button");
      b.className = "toast-action";
      b.textContent = action.label;
      b.onclick = () => {
        close();
        action.run();
      };
      t.append(b);
    }
    // одно уведомление за раз: новое заменяет старое
    $("#toasts").replaceChildren(t);
    setTimeout(close, action ? action.ms || 9000 : icon === "error" ? Math.max(5000, 70 * sub.length) : 2800);
  }

  async function call(cmd, args, errTitle) {
    try {
      return await api.call(cmd, args);
    } catch (e) {
      if (errTitle) toast(errTitle, String(e), "error");
      throw e;
    }
  }

  // слой «идёт сохранение» поверх видео (ui/work.js): проценты приходят от ядра
  const work = Work.create($("#work"), { api, reveal: (path) => call("reveal_clip", { path }, "Не удалось открыть папку").catch(() => {}), copy: (path) => copyFile(path) });
  api.on("export-progress", (f) => work.progress(f));

  // ---------- подтверждение ----------
  let confirmResolve = null;
  window.confirmBox = confirmBox;
  // check — подпись галочки («Больше не спрашивать»); её состояние — в confirmBox.checked
  function confirmBox(title, text, yes = "Да", check = "") {
    $("#confirm-title").textContent = title;
    $("#confirm-text").textContent = text;
    $("#confirm-check-row").hidden = !check;
    $("#confirm-check-text").textContent = check;
    $("#confirm-check").checked = false;
    confirmBox.checked = false;
    $("#confirm-yes").textContent = yes;
    $("#confirm").classList.add("open");
    setTimeout(() => $("#confirm-yes").focus(), 0);
    return new Promise((r) => (confirmResolve = r));
  }
  function closeConfirm(v) {
    confirmBox.checked = $("#confirm-check").checked;
    $("#confirm").classList.remove("open");
    if (confirmResolve) confirmResolve(v);
    confirmResolve = null;
  }
  $("#confirm-yes").onclick = () => closeConfirm(true);
  $("#confirm-no").onclick = () => closeConfirm(false);
  $("#confirm").addEventListener("pointerdown", (e) => e.target.id === "confirm" && closeConfirm(false));

  // ---------- полноценная запись ----------
  let recTimer = null;
  function renderRecord() {
    const st = S.state;
    const on = !!(st && st.recordStarted);
    const btn = $("#btn-record");
    btn.classList.toggle("recording", on);
    const key = st ? st.settings.hotkeyRecord : "";
    btn.title = on ? `Остановить запись (${key})` : `Начать полноценную запись (${key})`;
    const tick = () => {
      const secs = Math.max(0, (Date.now() - S.state.recordStarted) / 1000);
      $("#record-label").textContent = fmtClock(secs);
    };
    if (on) {
      tick();
      if (!recTimer) recTimer = setInterval(() => (S.state && S.state.recordStarted ? tick() : renderRecord()), 500);
    } else {
      clearInterval(recTimer);
      recTimer = null;
      $("#record-label").textContent = "Запись";
    }
  }
  const fmtClock = (s) => {
    s = Math.floor(s);
    const h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60, sec = s % 60;
    return (h ? `${h}:${String(m).padStart(2, "0")}` : `${m}`) + `:${String(sec).padStart(2, "0")}`;
  };
  $("#btn-record").onclick = () => call("toggle_record_cmd");

  // ---------- статус записи ----------
  // tick: тик буфера раз в 2 с — открытые настройки не перестраиваем (списки закрывались, поля теряли фокус)
  function renderState(tick) {
    const st = S.state;
    if (!st || (tick && winHidden)) return;
    const s = st.settings;
    $("#rec-switch").checked = st.recording || st.starting;
    $("#set-recording").checked = st.recording || st.starting;

    let main;
    if (st.starting) main = "Запуск записи…";
    else if (!st.recording) main = "Запись выключена";
    else if (st.status) main = `В буфере <b>${fmt(st.status.bufferedSecs, 0)}</b> из ${fmt(s.bufferMinutes * 60, 0)}`;
    else main = "Запись идёт";
    $("#status-main").innerHTML = main;
    $("#status").classList.toggle("off", !st.recording && !st.starting);
    $("#source-label").textContent = st.capture ? `${st.capture.width}×${st.capture.height} · ${st.capture.fps} к/с` : "";
    $("#btn-save-replay").disabled = !st.recording;
    $("#btn-save-replay").title = `Сохранить последние ${fmt(s.bufferMinutes * 60, 0)} (${s.hotkeySave})` + (s.hotkeySaveShort ? `\nТолько последние 30 с — ${s.hotkeySaveShort}` : "");
    $("#btn-screenshot-live").title = `Скриншот экрана (${s.hotkeyScreenshot})`;
    renderRecord();
    $("#empty-hint").textContent = `Нажмите ${s.hotkeySave} в игре — сохранятся последние ${fmtMinutes(s.bufferMinutes)}. Открыть Clipback поверх игры — ${s.hotkeyOverlay}.`;

    // плашка с проблемой
    const banner = $("#banner");
    const action = $("#banner-action");
    if (st.folderProblem) {
      // диск с клипами отключён или нет прав — буфер работает, сохранять некуда
      banner.hidden = false;
      $("#banner-text").textContent = st.folderProblem;
      action.hidden = false;
      action.textContent = "Выбрать папку";
      action.onclick = pickOutDir;
    } else if (st.error) {
      banner.hidden = false;
      $("#banner-text").textContent = `Запись не работает: ${st.error}`;
      action.hidden = false;
      action.textContent = "Повторить";
      action.onclick = () => call("set_recording", { on: true });
    } else if (st.captureBlocked) {
      // игра на весь экран выводится мимо рабочего стола — Windows не отдаёт её кадры
      const b = st.captureBlocked;
      banner.hidden = false;
      const lead = `${b.game} не попадает в запись: видеодрайвер выводит игру прямо на монитор, мимо Windows. `;
      action.hidden = true;
      if (b.nvidia && b.driverOk) {
        $("#banner-text").textContent = lead + "Настройка NVIDIA для неё уже включена — перезапустите игру, и запись заработает.";
      } else if (b.nvidia && b.exe) {
        $("#banner-text").textContent =
          lead + `Clipback может включить для ${b.exe} настройку NVIDIA «Использовать цепочку буферов DXGI» — только для этой программы, другие игры не изменятся. Windows спросит права администратора.`;
        action.hidden = false;
        action.textContent = "Исправить";
        action.onclick = async () => {
          action.disabled = true;
          try {
            await call("fix_capture_blocked");
            toast("Готово", "Перезапустите игру — запись заработает", "check");
          } catch (e) {
            toast("Не удалось изменить настройку", String(e), "error");
          } finally {
            action.disabled = false;
          }
        };
      } else if (b.nvidia) {
        $("#banner-text").textContent =
          lead + "Панель управления NVIDIA → Управление параметрами 3D → «Метод представления Vulkan/OpenGL» → «Использовать цепочку буферов DXGI», затем перезапустите игру.";
      } else {
        $("#banner-text").textContent = lead + "Включите в игре оконный режим без рамки вместо полноэкранного и перезапустите игру.";
      }
    } else if (st.diskFree != null && st.diskFree < 2e9) {
      // мало места — повтор может не сохраниться
      banner.hidden = false;
      $("#banner-text").textContent = `На диске с клипами осталось ${mb(st.diskFree)} — новые клипы могут не сохраниться. Освободите место или включите автоочистку.`;
      action.hidden = false;
      action.textContent = "Настройки";
      action.onclick = () => openSettings("storage");
    } else if ((micTrouble() || {}).state === "missing") {
      banner.hidden = false;
      $("#banner-text").textContent = "Микрофон не отвечает — голос не попадает в клипы";
      action.hidden = false;
      action.textContent = "Выбрать";
      action.onclick = () => openSettings("audio");
    } else if (st.hotkeyErrors && st.hotkeyErrors.length) {
      banner.hidden = false;
      $("#banner-text").textContent = `Клавиша не работает: ${st.hotkeyErrors.join("; ")}`;
      action.hidden = false;
      action.textContent = "Изменить";
      action.onclick = () => openSettings("hotkeys");
    } else {
      banner.hidden = true;
    }
    if (!tick && $("#settings").classList.contains("open")) fillSettings();
  }

  function fmtMinutes(m) {
    if (m < 1) return `${Math.round(m * 60)} секунд`;
    const n = Math.round(m * 10) / 10;
    return Number.isInteger(n) ? `${n} ${plural(n, ["минута", "минуты", "минут"])}` : `${n} минуты`;
  }

  $("#rec-switch").addEventListener("change", (e) => call("set_recording", { on: e.target.checked }, "Не удалось"));
  $("#set-recording").addEventListener("change", (e) => call("set_recording", { on: e.target.checked }, "Не удалось"));
  $("#btn-save-replay").onclick = () => call("save_replay_cmd", {}, "Не удалось сохранить");
  $("#btn-screenshot-live").onclick = async () => {
    try {
      const e = await call("screenshot", {});
      toast("Скриншот сохранён", e.name, "camera");
    } catch (e) {
      toast("Скриншот не получился", String(e), "error");
    }
  };
  $("#btn-open-folder").onclick = () => call("open_clips_folder", {}, "Не удалось открыть папку");
  $("#btn-close").onclick = () => call("hide_overlay_cmd");
  $("#btn-to-window").onclick = () => call("show_main_cmd");

  // ---------- список клипов ----------
  const gameOf = (c) => parseName(c.name).game;
  const visible = () =>
    S.clips.filter(
      (c) => (S.filter === "all" || c.kind === S.filter) && (!S.game || gameOf(c) === S.game) && (!S.favOnly || c.favorite)
    );

  // список игр для фильтра — из названий клипов («Battlefield 6 2026-…»)
  function renderGameFilter() {
    const counts = new Map();
    for (const c of S.clips) {
      const g = gameOf(c);
      if (g) counts.set(g, (counts.get(g) || 0) + 1);
    }
    if (S.game && !counts.has(S.game)) S.game = null;
    const sel = $("#game-filter");
    const games = [...counts.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
    sel.innerHTML = `<option value="">Все игры</option>`;
    for (const [g, n] of games) {
      const o = document.createElement("option");
      o.value = g;
      o.textContent = `${g} · ${n}`;
      sel.append(o);
    }
    sel.value = S.game || "";
    sel.disabled = !games.length;
    $("#fav-filter").classList.toggle("active", !!S.favOnly);
  }
  $("#game-filter").addEventListener("change", (e) => {
    S.game = e.target.value || null;
    renderClipList();
  });
  $("#fav-filter").onclick = () => {
    S.favOnly = !S.favOnly;
    renderClipList();
  };

  /// Пометка клипа сменилась. Список, который читают прямо сейчас, её ещё не знает — пусть прочтут снова;
  /// а если он уже успел прийти, клип в нём — другой объект.
  function mark(c, patch) {
    if (listing) listing.again = true;
    for (const x of [c, S.clip, S.clips.find((y) => y.path === c.path)]) if (x && x.path === c.path) Object.assign(x, patch);
  }

  async function toggleFavorite(c) {
    if (!c) return;
    const on = !c.favorite;
    try {
      await api.call("set_favorite", { path: c.path, on });
      mark(c, { favorite: on });
      renderClipList();
      renderFav();
    } catch (e) {
      toast("Не получилось", String(e), "error");
    }
  }
  function renderFav() {
    const on = !!(S.clip && S.clip.favorite);
    $("#btn-fav").classList.toggle("on", on);
    $("#btn-fav").title = on ? "Убрать из избранного" : "В избранное — автоочистка не тронет";
  }
  $("#btn-fav").onclick = () => toggleFavorite(S.clip);

  // ---------- скрытые записи ----------
  // Превью скрытой записи размыто и в списке, и в плеере; показать её можно только
  // после подтверждения — и только до перехода к другому клипу или закрытия окна.
  const isVeiled = () => !!(S.clip && S.clip.hidden && S.unveiled !== S.clip.path);
  function renderVeil() {
    const c = S.clip;
    const veiled = isVeiled();
    $("#app").classList.toggle("veiled", veiled);
    if (veiled && S.playing) setPlaying(false);
    const on = !!(c && c.hidden);
    $("#btn-hide").classList.toggle("on", on);
    $("#btn-hide").title = on ? "Скрытая запись — снять метку" : "Скрыть запись — превью будет размыто";
  }
  async function revealClip() {
    const c = S.clip;
    if (!isVeiled()) return true;
    const ok = await confirmBox(
      "Показать скрытую запись?",
      "Убедитесь, что экран никто не видит и не идёт трансляция или демонстрация экрана.",
      "Показать"
    );
    if (!ok || S.clip !== c) return false;
    S.unveiled = c.path;
    renderVeil();
    return true;
  }
  async function setHidden(cs, on) {
    try {
      for (const c of cs) {
        await api.call("set_hidden", { path: c.path, on });
        mark(c, { hidden: on });
        const cv = listThumbs.get(thumbKey(c));
        if (on) savedThumbs.forbid(c);
        else if (savedThumbs.allow(c) && cv) savedThumbs.put(c, cv);
      }
      if (on) S.unveiled = null;
      renderClipList();
      renderVeil();
      if (on) toast(cs.length > 1 ? `Скрыто: ${cs.length}` : "Запись скрыта", "", "check");
    } catch (e) {
      toast("Не получилось", String(e), "error");
    }
  }
  $("#btn-hide").onclick = async () => {
    const c = S.clip;
    if (!c || c.demo && MODE !== "browser") return;
    if (!c.hidden) return setHidden([c], true);
    const ok = await confirmBox("Снять метку «скрытая»?", "Запись снова будет видна в списке и в плеере без размытия.", "Снять метку");
    if (ok) setHidden([c], false);
  };
  $("#veil-show").onclick = () => revealClip();
  $("#pick-hide").onclick = () => {
    const sel = S.clips.filter((c) => S.picked.has(c.path));
    const on = sel.some((c) => !c.hidden);
    setHidden(sel, on);
  };
  // окно спрятали или свернули — скрытая запись снова под «мылом»
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) setPlaying(false);
    if (document.hidden && S.unveiled) {
      S.unveiled = null;
      renderVeil();
    }
  });

  // Команда сама меняет файлы и сообщает об этом раньше, чем вернёт ответ. Список в этот миг
  // не трогаем: открытого клипа в нём уже нет, и на экране мелькнул бы чужой.
  let fileOps = 0;
  async function fileOp(cmd, args) {
    fileOps++;
    try {
      return await api.call(cmd, args);
    } finally {
      fileOps--;
      // обычно команда сама просит список с нужным клипом; не попросила (ошибка) — обновим здесь
      setTimeout(() => clipsDirty && !fileOps && !winHidden && loadClips().catch(() => {}));
    }
  }

  // Список читается по одному разу. Попросили ещё раз, пока он читается, — прочитаем заново, а на
  // экран попадёт только последний, с последним названным клипом. Ждут все одного и того же.
  let listing = null;
  function loadClips(selectPath) {
    if (winHidden) {
      clipsDirty = true;
      if (selectPath) S.pendingSelect = selectPath;
      return Promise.resolve();
    }
    clipsDirty = false;
    if (listing) {
      listing.again = true;
      if (selectPath) listing.select = selectPath;
      return listing.done;
    }
    const job = (listing = { again: false, select: selectPath });
    job.done = (async () => {
      try {
        let list;
        do {
          job.again = false;
          list = await call("list_clips", {}, "Не удалось прочитать папку клипов");
        } while (job.again && !winHidden);
        listing = null;
        if (winHidden) return loadClips(job.select); // спрятали, пока читали, — отложим до показа
        showClips(list, job.select);
      } finally {
        if (listing === job) listing = null;
      }
    })();
    return job.done;
  }

  function showClips(list, selectPath) {
    S.clips = list;
    const keys = new Set(list.map(thumbKey));
    for (const k of listThumbs.keys()) if (!keys.has(k)) listThumbs.delete(k);
    savedThumbs.sync(list);
    // список мог измениться (удалили, обрезали, сохранили) — перестраиваем его всегда;
    // готовые превью встают на место из памяти, без мигания
    renderClipList();
    // новый повтор выделяем, только если пользователь сейчас ничего не смотрит и не режет;
    // если окно было спрятано — выделяем всегда: правки прежнего клипа запомнены
    const editing = S.pendingSeen && hasEdits();
    if (!selectPath && S.pendingSelect && !S.playing && !S.busy && !editing && list.some((c) => samePath(c.path, S.pendingSelect))) {
      selectPath = S.pendingSelect;
    }
    // окно открыли заново: тот же клип на том же месте, если за это время не появилось новых
    const back = session;
    session = null;
    if (back && !selectPath && !S.clip && list.every((c) => c.modified <= back.at)) {
      const c = list.find((x) => samePath(x.path, back.path));
      if (c) {
        selectClip(c, true);
        if (c.kind === "video" && !c.broken) seek(back.t);
        return renderFooter();
      }
    }
    if (list.some((c) => samePath(c.path, S.pendingSelect))) S.pendingSelect = null;
    const keep = selectPath || (S.clip && S.clip.path);
    const next = list.find((c) => samePath(c.path, keep)) || visible()[0] || list[0] || null;
    if (next && S.clip && samePath(next.path, S.clip.path) && !selectPath) {
      // тот же клип: обновляем данные, не сбрасывая плеер (если файл не менялся)
      const changed = next.modified !== S.clip.modified || next.duration !== S.clip.duration;
      // файл изменился (обрезка «с заменой») — открываем его заново: длина и отрезок другие
      if (changed) selectClip(next, true);
      else {
        S.clip = next;
        markActiveClip();
        unparkMedia();
      }
    } else {
      selectClip(next, true);
    }
    renderFooter();
  }

  function renderFooter() {
    const n = S.clips.length;
    $(".storage").hidden = !n;
    $("#storage-count").textContent = `${n} ${plural(n, ["файл", "файла", "файлов"])}`;
    $("#storage-used").textContent = mb(S.clips.reduce((s, c) => s + c.size, 0));
  }

  const thumbObserver = new IntersectionObserver(
    (entries) => {
      for (const e of entries) {
        if (!e.isIntersecting) continue;
        thumbObserver.unobserve(e.target);
        fillListThumb(e.target);
      }
    },
    { root: $("#clip-list"), rootMargin: "200px" }
  );

  // готовые превью списка (canvas или img) по пути и времени изменения файла:
  // при перестройке списка они встают на место сразу, без мигания и повторной загрузки
  const listThumbs = new Map();
  const thumbKey = (c) => `${c.path}|${c.modified}`;
  const savedThumbs = window.ThumbStore.create(thumbKey);

  /// Выбор клипа: только подсветка, список не перестраивается.
  function markActiveClip() {
    let found = !S.clip;
    for (const el of $$("#clip-list .clip")) {
      const on = !!S.clip && el.dataset.path === S.clip.path;
      el.classList.toggle("active", on);
      el.tabIndex = on ? 0 : -1;
      if (on) {
        found = true;
        el.scrollIntoView({ block: "nearest" });
      }
    }
    if (!found) renderClipList();
  }

  function renderClipList() {
    renderGameFilter();
    renderPickBar();
    const box = $("#clip-list");
    // список перерисовывается целиком — фокус клавиатуры не должен потеряться
    const listHadFocus = box.contains(document.activeElement);
    box.innerHTML = "";
    const list = visible();
    if (!list.length) {
      const e = document.createElement("div");
      e.className = "list-empty";
      e.textContent = S.clips.length ? "Ничего не нашлось" : ""; // клипов нет совсем — об этом сказано посередине окна
      if (S.clips.length) {
        const all = document.createElement("button");
        all.className = "btn btn-ghost";
        all.textContent = "Показать все";
        all.onclick = () => {
          S.game = null;
          S.favOnly = false;
          $('#clip-filter [data-f="all"]').click();
        };
        e.append(all);
      }
      box.append(e);
      return;
    }
    let group = null;
    for (const c of list) {
      const g = dayLabel(parseName(c.name).when ?? c.modified);
      if (g !== group) {
        group = g;
        const h = document.createElement("div");
        h.className = "clip-group";
        h.textContent = g;
        box.append(h);
      }
      const el = document.createElement("button");
      el.className = "clip" + (c.kind === "shot" ? " is-shot" : "") + (S.clip && c.path === S.clip.path ? " active" : "") + (S.picked.has(c.path) ? " picked" : "") + (c.hidden ? " is-hidden" : "");
      el.dataset.path = c.path;
      const th = document.createElement("div");
      th.className = "thumb";
      const ready = listThumbs.get(thumbKey(c));
      if (ready) th.append(ready);
      // фото и видео различаются с первого взгляда: у фото — голубая рамка и фотоаппарат,
      // у видео — ▶ и длительность
      if (c.kind === "shot") th.insertAdjacentHTML("beforeend", `<span class="kind-shot" title="Скриншот">${svg("camera")}</span>`);
      else if (c.broken) th.insertAdjacentHTML("beforeend", `<span class="dur warn">ошибка</span>`);
      else th.insertAdjacentHTML("beforeend", `<span class="dur"><i class="play"></i>${fmt(c.duration, 0)}</span>`);
      if (/\((отрезок|монтаж)\)/.test(c.name)) th.insertAdjacentHTML("beforeend", `<span class="badge" title="Отрезок">${svg("scissors")}</span>`);
      if (c.hidden) th.insertAdjacentHTML("beforeend", `<span class="veiled-mark" title="Скрытая запись"><svg viewBox="0 0 24 24"><path d="M3 3l18 18"/><path d="M10.6 5.1A10 10 0 0 1 12 5c5 0 9 4.5 10 7a14 14 0 0 1-3.2 4.2M6.6 6.6A14 14 0 0 0 2 12c1 2.5 5 7 10 7a9.6 9.6 0 0 0 4.4-1.1"/><path d="M9.9 9.9a3 3 0 0 0 4.2 4.2"/></svg></span>`);
      const info = document.createElement("div");
      info.className = "clip-info";
      info.innerHTML = `<span class="clip-name"></span><span class="clip-sub"></span>`;
      info.children[0].textContent = clipTitle(c);
      const when = parseName(c.name).when ?? c.modified;
      info.children[1].textContent = `${hhmm(when)} · ${c.kind === "shot" ? `${c.width}×${c.height} · ${/\.png$/i.test(c.path) ? "PNG" : "JPG"}` : mb(c.size)}`;
      el.title = c.name;
      // в списке одна точка Tab — открытый клип, дальше стрелки ↑ ↓
      el.tabIndex = S.clip && c.path === S.clip.path ? 0 : -1;
      el.setAttribute("aria-label", `${clipTitle(c)}, ${info.children[1].textContent}${c.favorite ? ", в избранном" : ""}${c.hidden ? ", скрыта" : ""}`);
      const star = document.createElement("span");
      star.className = "star" + (c.favorite ? " on" : "");
      star.title = c.favorite ? "Убрать из избранного" : "В избранное";
      star.setAttribute("aria-hidden", "true");
      star.innerHTML = `<svg viewBox="0 0 24 24"><path d="M12 3.5l2.6 5.3 5.9.9-4.3 4.1 1 5.8-5.2-2.7-5.2 2.7 1-5.8-4.3-4.1 5.9-.9z"/></svg>`;
      star.onpointerdown = (e) => e.stopPropagation();
      star.onclick = (e) => {
        e.stopPropagation();
        toggleFavorite(c);
      };
      const bin = document.createElement("span");
      bin.className = "trash";
      bin.title = "В корзину";
      bin.setAttribute("aria-hidden", "true");
      bin.innerHTML = `<svg viewBox="0 0 24 24"><path d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13"/></svg>`;
      bin.onpointerdown = (e) => e.stopPropagation();
      bin.onclick = (e) => {
        e.stopPropagation();
        deleteClip(c);
      };
      el.append(th, info, star, bin);
      // выбор по нажатию: если список перерисуется до отпускания кнопки, щелчок не потеряется
      el.onpointerdown = (e) => {
        if (e.button !== 0) return;
        // Ctrl — добавить/убрать из выбранных, Shift — выбрать подряд, как в проводнике
        if (e.ctrlKey || e.metaKey) return pickToggle(c);
        if (e.shiftKey) return pickRange(c);
        if (S.picked.size) pickClear();
        pickAnchor = c.path; // от него считается выбор с Shift
        if (!(S.clip && S.clip.path === c.path)) selectClip(c);
        dragOut.arm(e, c, el.querySelector(".thumb canvas, .thumb img"));
      };
      el.onclick = (e) => { if (!e.ctrlKey && !e.shiftKey && !e.metaKey && !(S.clip && S.clip.path === c.path)) selectClip(c); };
      box.append(el);
      thumbObserver.observe(el);
    }
    const act = box.querySelector(".clip.active") || box.querySelector(".clip");
    if (act) {
      act.tabIndex = 0;
      if (act.classList.contains("active")) act.scrollIntoView({ block: "nearest" });
      if (listHadFocus) act.focus({ preventScroll: true });
    }
  }

  // ---------- выбор нескольких клипов ----------

  let pickAnchor = null;
  function pickToggle(c) {
    if (leaveEditor(() => pickToggle(c))) return;
    // первый Ctrl-щелчок берёт в выбор и открытый клип
    if (!S.picked.size && S.clip && S.clip.path !== c.path) S.picked.add(S.clip.path);
    if (S.picked.has(c.path)) S.picked.delete(c.path);
    else S.picked.add(c.path);
    pickAnchor = c.path;
    renderClipList();
  }
  function pickRange(c) {
    if (leaveEditor(() => pickRange(c))) return;
    const list = visible();
    const from = list.findIndex((x) => x.path === (pickAnchor || (S.clip && S.clip.path)));
    const to = list.findIndex((x) => x.path === c.path);
    if (from < 0) return pickToggle(c);
    S.picked = new Set(list.slice(Math.min(from, to), Math.max(from, to) + 1).map((x) => x.path));
    renderClipList();
  }
  function pickClear() {
    S.picked.clear();
    pickAnchor = null;
    renderClipList();
  }
  function renderPickBar() {
    // выбранные, которые скрыл фильтр, не считаем и не удаляем
    const shown = new Set(visible().map((c) => c.path));
    for (const p of [...S.picked]) if (!shown.has(p)) S.picked.delete(p);
    const sel = S.clips.filter((c) => S.picked.has(c.path));
    $("#pick-bar").hidden = sel.length < 1;
    $("#pick-info").textContent = `Выбрано: ${sel.length} · ${mb(sel.reduce((a, c) => a + c.size, 0))}`;
    const veiled = sel.length > 0 && sel.every((c) => c.hidden);
    const hide = $("#pick-hide");
    hide.classList.toggle("on", veiled);
    hide.title = veiled ? "Снять метку «скрытая»" : "Скрыть — превью будет размыто";
    hide.setAttribute("aria-label", hide.title);
    $("#pick-one").hidden = !sel.some(multiTrack);
  }
  $("#pick-clear").onclick = pickClear;
  $("#pick-delete").onclick = () => deleteClips(S.clips.filter((c) => S.picked.has(c.path)));

  // ---------- перетаскивание клипа в другие программы ----------
  // Если зажать клип и повести мышью — начинается системное перетаскивание файла:
  // его можно бросить в Discord, Telegram или папку.
  const dragOut = {
    pending: null,
    arm(e, c, thumbEl) {
      if (c.demo && MODE !== "browser") return;
      this.pending = { x: e.clientX, y: e.clientY, c, thumbEl };
    },
    icon(el, veil) {
      if (!el) return null;
      try {
        const cv = document.createElement("canvas");
        cv.width = 160;
        cv.height = 90;
        const g = cv.getContext("2d");
        if (veil) g.filter = "blur(10px) saturate(.5)"; // скрытая запись и в миниатюре перетаскивания размыта
        g.drawImage(el, 0, 0, cv.width, cv.height);
        return cv.toDataURL("image/png").split(",")[1];
      } catch {
        return null; // картинка с другого источника — перетащим без миниатюры
      }
    },
  };
  // кнопка мыши ещё зажата — пока готовится копия с одной дорожкой, клип можно «держать»
  let dragHeld = false;
  addEventListener("pointerdown", (e) => { if (e.button === 0) dragHeld = true; }, true);
  addEventListener("pointermove", (e) => {
    const p = dragOut.pending;
    if (!p) return;
    if (!(e.buttons & 1)) return (dragOut.pending = null), document.body.classList.remove("grabbing");
    const dist = Math.hypot(e.clientX - p.x, e.clientY - p.y);
    // клип «взяли» — рука сжимается, дальше её подхватит курсор Windows-перетаскивания
    if (dist >= 3) document.body.classList.add("grabbing");
    if (dist < 8) return;
    dragOut.pending = null;
    setTimeout(() => document.body.classList.remove("grabbing"), 300);
    if (p.c.demo) return toast("Перетаскивание", "В программе клип можно бросить в Discord или папку", "copy");
    dragClip(p.c, dragOut.icon(p.thumbEl, p.c.hidden));
  });
  addEventListener("pointerup", () => ((dragOut.pending = null), (dragHeld = false), document.body.classList.remove("grabbing")));

  /// В другие программы уходит то же, что и по «Копировать»: выделенное и с одной дорожкой.
  async function dragClip(c, icon) {
    let path = c.path;
    const pieces = selected(c);
    if (pieces || multiTrack(c) || (isOpen(c) && (audioKeep(c) || audioGains(c)))) {
      if (S.busy) return toast("Подождите", "Идёт сохранение", "info");
      S.busy = true;
      updateExport();
      work.start("Готовлю файл…");
      try {
        path = (await share("share", c, pieces)).path;
      } catch (e) {
        if (!cancelled(e)) toast("Не получилось подготовить файл", String(e), "error");
        return;
      } finally {
        work.fail();
        workDone();
      }
      // пока готовили, кнопку отпустили — второй раз копия уже готова, перетащится сразу
      if (!dragHeld) return toast("Файл готов", "Перетащите ещё раз", "check");
    }
    api.call("start_drag", { path, iconPngBase64: icon }).catch((err) => toast("Не получилось перетащить", String(err), "error"));
  }

  const LIST_W = 176, LIST_H = 99;
  const filling = new Set(); // превью уже готовится — второй раз не просим
  async function fillListThumb(el) {
    const c = S.clips.find((x) => x.path === el.dataset.path);
    if (!c || c.broken || el.querySelector(".thumb canvas")) return;
    const key = thumbKey(c);
    if (filling.has(key)) return;
    filling.add(key);
    try {
      let cv = listThumbs.get(key) || (c.demo ? demoThumb(c) : await savedThumbs.get(c, LIST_W, LIST_H));
      if (!cv) {
        cv = await (c.kind === "shot" ? shotThumb(c) : thumbs.get(c, Math.max(0, c.duration - 2), LIST_W, LIST_H, "list"));
        if (!cv) return;
        savedThumbs.put(c, cv);
      }
      listThumbs.set(key, cv);
      // список могли перестроить, пока кадр рисовался, — кладём в актуальную карточку
      const now = $$("#clip-list .clip").find((x) => x.dataset.path === c.path);
      const box = now && now.querySelector(".thumb");
      if (box && !box.querySelector("canvas")) box.prepend(cv);
    } finally {
      filling.delete(key);
    }
  }
  function demoThumb(c) {
    const cv = document.createElement("canvas");
    cv.width = LIST_W; cv.height = LIST_H;
    api.drawDemo(cv.getContext("2d"), LIST_W, LIST_H, c.kind === "shot" ? 10 : Math.max(0, c.duration - 3), c, false);
    return cv;
  }
  /// Превью скриншота — маленькая копия: сам снимок в памяти занимает 15 МБ. Читаем их по одному.
  let shotTurn = Promise.resolve();
  function shotThumb(c) {
    return (shotTurn = shotTurn.then(async () => {
      if (winHidden) return null;
      const im = new Image();
      im.crossOrigin = "anonymous";
      im.src = api.fileUrl(c.path);
      try {
        await im.decode();
      } catch {
        return null;
      }
      const cv = document.createElement("canvas");
      cv.width = LIST_W; cv.height = LIST_H;
      const k = Math.max(LIST_W / im.naturalWidth, LIST_H / im.naturalHeight);
      const w = im.naturalWidth * k, h = im.naturalHeight * k;
      cv.getContext("2d").drawImage(im, (LIST_W - w) / 2, (LIST_H - h) / 2, w, h);
      return cv;
    }));
  }

  $$("#clip-filter .seg-btn").forEach((b) =>
    b.addEventListener("click", () => {
      $$("#clip-filter .seg-btn").forEach((x) => x.classList.toggle("active", x === b));
      S.filter = b.dataset.f;
      renderClipList();
    })
  );

  // ---------- превью кадров ----------
  // Отдельный скрытый плеер: перематывает на нужные моменты и рисует кадры.
  const thumbs = (() => {
    const v = document.createElement("video");
    v.muted = true;
    v.preload = "auto";
    v.crossOrigin = "anonymous";
    const queue = [];
    // последние 200 кадров (Map помнит порядок: свежие в конце) — иначе память окна только растёт
    const cache = new Map();
    const CACHE_MAX = 200;
    let releaseTimer = null;
    let busy = false;
    let currentUrl = "";
    let currentPath = "";

    let abort = null; // обрывает ожидание кадра, когда окно прячут
    const once = (ev, ms) =>
      new Promise((res, rej) => {
        const stop = (why) => { clearTimeout(t); v.removeEventListener(ev, ok); abort = null; rej(new Error(why)); };
        const t = setTimeout(() => stop("timeout"), ms);
        const ok = () => { clearTimeout(t); abort = null; res(); };
        abort = () => stop("hidden");
        v.addEventListener(ev, ok, { once: true });
      });
    const release = () => {
      currentUrl = "";
      currentPath = "";
      v.removeAttribute("src");
      v.load();
    };

    async function pump() {
      if (busy) return;
      busy = true;
      clearTimeout(releaseTimer);
      while (queue.length) {
        const job = queue.shift();
        try {
          const url = mediaUrl(job.clip);
          if (currentUrl !== url) {
            currentUrl = url;
            currentPath = job.clip.path;
            v.src = url;
            await once("loadeddata", 8000);
          }
          const t = clamp(job.time, 0, Math.max(0, (v.duration || job.clip.duration) - 0.05));
          if (Math.abs(v.currentTime - t) > 0.01) {
            v.currentTime = t;
            await once("seeked", 5000);
          }
          const cv = document.createElement("canvas");
          cv.width = job.w; cv.height = job.h;
          cv.getContext("2d").drawImage(v, 0, 0, job.w, job.h);
          if (job.group === "list") {
            job.resolve(cv); // превью списка помнит сам список
            continue;
          }
          cache.set(job.key, cv);
          while (cache.size > CACHE_MAX) cache.delete(cache.keys().next().value);
          job.resolve(cloneCanvas(cv));
        } catch {
          currentUrl = "";
          job.resolve(null);
        }
      }
      busy = false;
      // очередь пуста — отпускаем файл, иначе его нельзя переименовать, заменить или удалить
      releaseTimer = setTimeout(() => {
        if (!busy && !queue.length) release();
      }, 3000);
    }

    return {
      get(clip, time, w, h, group) {
        const key = `${clip.path}|${clip.modified}|${time.toFixed(2)}|${w}`;
        const hit = cache.get(key);
        if (hit) {
          cache.delete(key);
          cache.set(key, hit);
          return Promise.resolve(cloneCanvas(hit));
        }
        return new Promise((resolve) => {
          const job = { clip, time, w, h, key, group, resolve };
          // кадры для таймлайна важнее превью в списке
          if (group === "timeline") queue.unshift(job);
          else queue.push(job);
          pump();
        });
      },
      cancel(group) {
        for (let i = queue.length - 1; i >= 0; i--) {
          if (queue[i].group === group) queue.splice(i, 1)[0].resolve(null);
        }
      },
      forget(path) {
        for (const k of cache.keys()) if (k.startsWith(path + "|")) cache.delete(k);
        if (currentPath === path) release();
      },
      /// Окно спрятали: очередь бросаем, файл отпускаем сразу.
      sleep() {
        for (const job of queue.splice(0)) job.resolve(null);
        clearTimeout(releaseTimer);
        if (abort) abort();
        release();
      },
    };
  })();

  function cloneCanvas(src) {
    const c = document.createElement("canvas");
    c.width = src.width; c.height = src.height;
    c.getContext("2d").drawImage(src, 0, 0);
    return c;
  }

  // ---------- плеер ----------
  const video = $("#video-el");
  const image = $("#image-el");
  const vc = $("#video-canvas");
  const vctx = vc.getContext("2d");
  const stage = $("#stage");
  video.crossOrigin = "anonymous";
  // звук по дорожкам: выключенные и приглушённые дорожки слышны и в плеере (ui/trackaudio.js)
  const trackAudio = TrackAudio.create(video, {
    api, fileUrl: api.fileUrl,
    onLoading: (loading) => { $("#audio-preparing").hidden = !loading; },
    onError: (message) => toast("Дорожки не загрузились", message, "error"),
  });

  function mediaUrl(c) {
    // ?v= — чтобы после обрезки «на месте» плеер не показал старую версию файла
    return `${api.fileUrl(c.path)}?v=${c.modified}`;
  }

  function releaseMedia() {
    setPlaying(false);
    trackAudio.set(null);
    video.removeAttribute("poster");
    video.removeAttribute("src");
    video.load();
  }

  // ---------- спрятанное окно ----------
  /// Окно спрятали: плеер отпускает файл и видеопамять. Клип, место и правки остаются,
  /// последний кадр — на месте видео, чтобы при возврате не мелькал чёрный экран.
  function parkMedia() {
    const c = S.clip;
    if (parked || !c || S.busy || (window.ImageEditor && window.ImageEditor.isOpen())) return;
    setPlaying(false);
    parked = true;
    let frame = "";
    try {
      if (c.kind === "video" && video.videoWidth && video.readyState >= 2) {
        const cv = document.createElement("canvas");
        const k = Math.min(1, 1280 / video.videoWidth);
        cv.width = Math.round(video.videoWidth * k);
        cv.height = Math.round(video.videoHeight * k);
        cv.getContext("2d").drawImage(video, 0, 0, cv.width, cv.height);
        frame = cv.toDataURL("image/jpeg", 0.85);
      }
    } catch {} // кадра нет — вернёмся без него
    releaseMedia();
    if (frame) video.poster = frame;
    trackAudio.sleep();
    image.removeAttribute("src");
    thumbs.sleep();
  }
  /// Окно показали: тот же клип на том же месте.
  function unparkMedia() {
    if (!parked || winHidden) return; // спрятали раньше, чем прочитался список, — вернёмся при показе
    parked = false;
    const c = S.clip;
    if (!c || c.broken) return;
    if (c.kind === "shot") {
      if (!c.demo) image.src = api.fileUrl(c.path);
      return;
    }
    openVideo(c);
    playTracks();
  }
  /// Кадры, которые не успели нарисоваться до того, как окно спрятали.
  function resumeThumbs() {
    if (S.clip && (tlBuiltW !== tlW() || $$("#thumbs .tslot").some((s) => !s.firstChild))) buildTimeline();
    for (const el of $$("#clip-list .clip")) if (!el.querySelector(".thumb canvas, .thumb img")) thumbObserver.observe(el);
  }
  function openVideo(c) {
    if (c.demo) return;
    const url = mediaUrl(c);
    if (video.getAttribute("src") !== url) {
      mediaRetries = 0;
      video.src = url;
    }
    video.playbackRate = S.speed;
    video.currentTime = S.t;
  }
  /// Долгое действие закончилось. Если окно за это время спрятали — теперь можно отпустить видео.
  function workDone() {
    S.busy = false;
    updateExport();
    mt.render(); // кнопки монтажа были выключены на время сохранения
    if (winHidden) parkMedia();
  }

  /// Выбрали другой файл, пока открыт редактор скриншота, — выходим из редактора.
  /// Правки без спроса не теряются: «Выйти без сохранения?». true — выбор ждёт ответа.
  function leaveEditor(then, force = false) {
    const ed = window.ImageEditor;
    if (!ed || !ed.isOpen()) return false;
    if (force || !ed.dirty()) return ed.close(true), false;
    ed.close().then((left) => (left ? then() : markActiveClip()));
    return true;
  }

  function selectClip(c, fromReload = false) {
    // файл, открытый в редакторе, удалили — правкам некуда сохраниться, выходим сразу
    const gone = fromReload && S.clip && !S.clips.some((x) => x.path === S.clip.path);
    if ((!c || !S.clip || c.path !== S.clip.path) && leaveEditor(() => selectClip(c, fromReload), gone)) return;
    const same = S.clip && c && S.clip.path === c.path && S.clip.modified === c.modified;
    if (!same) {
      keepEdits();
      video.removeAttribute("poster");
    }
    parked = false;
    S.clip = c;
    // открытая скрытая запись снова прячется, как только выбрали другой клип
    if (!c || S.unveiled !== c.path) S.unveiled = null;
    setPlaying(false);
    renderVeil();
    $("#app").classList.toggle("no-clip", !c);
    $("#app").classList.toggle("is-shot", !!c && c.kind === "shot");
    $("#stage-msg").hidden = true;
    markActiveClip();
    if (!c) {
      releaseMedia();
      $("#clip-title").textContent = "";
      $("#clip-meta").textContent = $("#clip-meta").title = "";
      return;
    }

    $("#clip-title").textContent = clipTitle(c);
    $("#clip-title").dataset.name = c.name;
    renderFav();
    const when = parseName(c.name).when ?? c.modified;
    const size = `${c.width}×${c.height}`, sound = visibleTracks(c).map((t) => t.name);
    const meta = [`${dayLabel(when)}, ${hhmm(when)}`, mb(c.size)];
    if (c.kind === "shot") meta.push(size);
    else if (c.height) meta.push(`${c.height}p`, `${Math.round(c.fps)} к/с`);
    if (c.kind !== "shot" && !trackNames(c).length) meta.push("без звука");
    $("#clip-meta").textContent = meta.join(" · ");
    $("#clip-meta").title = c.kind === "shot" ? "" : [size, sound.join(", ")].filter(Boolean).join(" · ");

    stage.classList.toggle("demo", !!c.demo);
    stage.classList.toggle("show-video", !c.demo && c.kind === "video");
    stage.classList.toggle("show-image", !c.demo && c.kind === "shot");

    if (c.kind === "shot") {
      releaseMedia();
      if (!c.demo) image.src = api.fileUrl(c.path);
      else api.drawDemo(vctx, vc.width, vc.height, 10, c);
      return;
    }
    if (c.broken) {
      releaseMedia();
      $("#stage-msg").hidden = false;
      $("#stage-msg").textContent = "Файл не читается: он повреждён или это не MP4 от Clipback.";
      return;
    }

    if (!same) {
      S.trackOn = {};
      S.trackVol = {};
      mt.reset();
    }
    renderQuality();
    // клип открывается с начала или с последних 30 секунд — как выбрано в настройках
    if (!same || !fromReload) {
      const last30 = !!(S.state && S.state.settings && S.state.settings.clipStart === "last30");
      S.outT = c.duration;
      S.inT = last30 ? Math.max(0, c.duration - 30) : 0;
      S.t = S.inT;
      opened = { inT: S.inT, outT: S.outT };
    }
    const edit = same ? null : edits.get(c);
    if (edit) {
      Object.assign(S, { inT: edit.inT, outT: edit.outT, t: edit.t, trackOn: { ...edit.trackOn }, trackVol: { ...edit.trackVol } });
      mt.load(edit.montage);
    }
    openVideo(c);
    $("#tc-dur").textContent = fmt(c.duration);
    buildTimeline();
    updateAll();
    playTracks();
  }

  // Загрузка видео может оборваться (код 2 — «сеть»): например, оверлей грузит клип, пока
  // окно спрятано. Файл при этом целый — пробуем ещё раз, а не показываем ошибку.
  let mediaRetries = 0;
  function reloadMedia() {
    if (!video.getAttribute("src")) return;
    const t = S.t;
    video.load();
    video.currentTime = t;
  }
  video.addEventListener("loadeddata", () => {
    mediaRetries = 0;
    if (S.clip && !S.clip.broken) $("#stage-msg").hidden = true;
  });
  video.addEventListener("error", () => {
    if (!video.getAttribute("src") || !S.clip || S.clip.demo) return;
    if (video.error && video.error.code === 2 && mediaRetries < 3) {
      mediaRetries++;
      setTimeout(reloadMedia, 300 * mediaRetries);
      return;
    }
    $("#stage-msg").hidden = false;
    $("#stage-msg").textContent = "Не удалось открыть видео.";
    api.call("frontend_log", { message: `video error ${video.error && video.error.code}: ${S.clip.path}` }).catch(() => {});
  });
  video.addEventListener("ended", () => setPlaying(false));
  // настоящий кадр на месте — картинка-заместитель больше не нужна
  video.addEventListener("seeked", () => video.removeAttribute("poster"));

  function setPlaying(p) {
    const c = S.clip;
    if (!c || c.kind !== "video" || c.broken) p = false;
    if (p && isVeiled()) {
      // скрытую запись сначала надо открыть
      revealClip().then((ok) => ok && setPlaying(true));
      return;
    }
    if (p && S.t >= S.outT - 0.05 && S.t <= S.outT + 0.05) seek(S.inT);
    if (p && S.t >= (c ? c.duration : 0) - 0.05) seek(S.inT);
    if (p && mt.active() && !mt.beforePlay()) p = false;
    S.playing = p;
    if (p) kickFrames();
    // на паузе во весь экран панель с перемоткой сразу видна
    if (!p) document.body.classList.remove("fv-idle");
    else if (document.body.classList.contains("fullview")) fvWake();
    if (p) S.loopSel = S.t >= S.inT - 0.05 && S.t < S.outT;
    if (c && !c.demo) {
      if (p) video.play().catch(() => { S.playing = false; renderPlay(); });
      else video.pause();
    }
    renderPlay();
  }

  function renderPlay() {
    stage.classList.toggle("playing", S.playing);
    $("#play-icon").innerHTML = S.playing ? `<path d="M7 5h4v14H7zM13 5h4v14h-4z"/>` : `<path d="M8 5v14l11-7z"/>`;
  }

  function seek(t, fromUser = false) {
    if (!S.clip) return;
    S.t = clamp(t, 0, S.clip.duration);
    if (fromUser && (S.t < S.inT || S.t > S.outT)) S.loopSel = false;
    if (!S.clip.demo && S.clip.kind === "video") video.currentTime = S.t;
    updateAll();
  }

  $("#btn-play").onclick = () => setPlaying(!S.playing);
  $("#big-play").onclick = () => setPlaying(true);
  // текущий клип тоже можно утащить прямо из плеера
  image.draggable = false;
  stage.addEventListener("pointerdown", (e) => {
    if (e.button === 0 && S.clip && (e.target === image || e.target === video)) dragOut.arm(e, S.clip, e.target);
  });
  stage.addEventListener("click", (e) => {
    if (e.target === video || e.target === vc) setPlaying(!S.playing);
  });
  // Во весь экран: плеер растягивается на всё окно; главное окно при этом уходит в полноэкранный режим
  // (оверлей и так закрывает весь экран).
  const fullIcon = {
    on: '<path d="M9 4v5H4M15 4v5h5M15 20v-5h5M9 20v-5H4"/>',
    off: '<path d="M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5"/>',
  };
  function setFullView(on) {
    if (on && document.querySelector(".app").classList.contains("no-clip")) return;
    document.body.classList.toggle("fullview", on);
    // фокус с кнопки снимаем, иначе пробел нажмёт её вместо паузы
    if (document.activeElement && document.activeElement.blur) document.activeElement.blur();
    if (on) {
      renderFvSeek();
      fvWake();
    } else document.body.classList.remove("fv-idle");
    $("#full-icon").innerHTML = on ? fullIcon.on : fullIcon.off;
    $("#btn-full").title = on ? "Выйти из полноэкранного (F, Esc)" : "Во весь экран (F)";
    if (MODE === "window" && window.__TAURI__) {
      window.__TAURI__.window.getCurrentWindow().setFullscreen(on).catch(() => {});
    }
  }
  const isFullView = () => document.body.classList.contains("fullview");

  // ---------- перемотка во весь экран ----------
  const fvSeek = $("#fv-seek");
  function renderFvSeek() {
    const d = S.clip && S.clip.duration;
    if (!d) return;
    const pct = (t) => `${(clamp(t / d, 0, 1) * 100).toFixed(3)}%`;
    $("#fv-fill").style.width = pct(S.t);
    $("#fv-knob").style.left = pct(S.t);
    // выделенный отрезок тоже виден — понятно, что попадёт в сохранение
    const whole = S.inT <= 0.01 && S.outT >= d - 0.01;
    $("#fv-sel").style.display = whole ? "none" : "";
    $("#fv-sel").style.left = pct(S.inT);
    $("#fv-sel").style.width = pct(S.outT - S.inT);
  }
  const fvTime = (e) => {
    const r = fvSeek.getBoundingClientRect();
    return clamp((e.clientX - r.left) / r.width, 0, 1) * (S.clip ? S.clip.duration : 0);
  };
  fvSeek.addEventListener("pointermove", (e) => {
    const t = fvTime(e);
    const tip = $("#fv-tip");
    tip.textContent = fmt(t, 0);
    tip.style.left = `${clamp(e.clientX - fvSeek.getBoundingClientRect().left, 24, fvSeek.clientWidth - 24)}px`;
    if (fvSeek.classList.contains("drag")) seek(t, true);
  });
  fvSeek.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    fvSeek.setPointerCapture(e.pointerId);
    fvSeek.classList.add("drag");
    seek(fvTime(e), true);
  });
  const fvEnd = () => fvSeek.classList.remove("drag");
  fvSeek.addEventListener("pointerup", fvEnd);
  fvSeek.addEventListener("pointercancel", fvEnd);

  // панель прячется через 2,5 с без движения мыши (только пока видео играет)
  let fvIdleTimer = null;
  function fvWake() {
    document.body.classList.remove("fv-idle");
    clearTimeout(fvIdleTimer);
    if (!isFullView()) return;
    fvIdleTimer = setTimeout(() => {
      if (isFullView() && S.playing && !fvSeek.classList.contains("drag")) document.body.classList.add("fv-idle");
    }, 2500);
  }
  addEventListener("pointermove", () => isFullView() && fvWake());
  $("#btn-full").onclick = () => setFullView(!isFullView());
  stage.addEventListener("dblclick", (e) => {
    if (e.target === video || e.target === vc) setFullView(!isFullView());
  });
  $("#btn-back").onclick = () => seek(S.t - 5, true);
  $("#btn-fwd").onclick = () => seek(S.t + 5, true);
  $$("#speed .seg-btn").forEach((b) =>
    b.addEventListener("click", () => {
      $$("#speed .seg-btn").forEach((x) => x.classList.toggle("active", x === b));
      S.speed = +b.dataset.s;
      video.playbackRate = S.speed;
    })
  );

  // громкость
  const savedVol = +(localStorageGet("clipback.volume") ?? 80);
  $("#vol").value = savedVol;
  video.volume = savedVol / 100;
  $("#vol").addEventListener("input", (e) => {
    video.volume = e.target.value / 100;
    trackAudio.setMuted(false);
    renderVolume();
    localStorageSet("clipback.volume", e.target.value);
  });
  $("#btn-mute").onclick = () => { trackAudio.setMuted(!trackAudio.muted()); renderVolume(); };
  function renderVolume() {
    const off = trackAudio.muted() || video.volume === 0;
    $("#vol-icon").innerHTML = off
      ? `<path d="M4 9h4l5-4v14l-5-4H4z"/><path d="M17 9l4 6M21 9l-4 6"/>`
      : `<path d="M4 9h4l5-4v14l-5-4H4z"/><path d="M16 9a4 4 0 0 1 0 6"/>`;
  }

  function localStorageGet(k) { try { return localStorage.getItem(k); } catch { return null; } }
  function localStorageSet(k, v) { try { localStorage.setItem(k, v); } catch {} }

  // ---------- таймлайн ----------
  const tl = $("#tl");
  const tlW = () => tl.clientWidth;
  const tToX = (t) => (t / (S.clip && S.clip.duration ? S.clip.duration : 1)) * tlW();
  const xToT = (x) => clamp((x / tlW()) * (S.clip ? S.clip.duration : 0), 0, S.clip ? S.clip.duration : 0);

  let tlToken = 0;
  let tlBuiltW = 0;
  function buildTimeline() {
    const c = S.clip;
    const w = tlW();
    if (!c || c.kind !== "video" || !w || winHidden) return;
    const token = ++tlToken;
    tlBuiltW = w;

    const ruler = $("#ruler");
    ruler.innerHTML = "";
    const steps = [1, 2, 5, 10, 15, 30, 60, 120, 300];
    const step = steps.find((s) => (c.duration / s) * 70 <= w) || 600;
    for (let t = 0; t <= c.duration - step / 2; t += step) {
      const d = document.createElement("div");
      d.className = "tick";
      d.style.left = `${tToX(t)}px`;
      d.textContent = fmt(t, 0);
      if (t === 0) d.style.transform = "translateX(8px)"; // иначе его закрывает ползунок
      ruler.append(d);
    }

    const box = $("#thumbs");
    box.innerHTML = "";
    thumbs.cancel("timeline");
    const n = clamp(Math.floor(w / 72), 4, 24);
    for (let i = 0; i < n; i++) {
      const slot = document.createElement("div");
      slot.className = "tslot";
      box.append(slot);
      const t = ((i + 0.5) / n) * c.duration;
      if (c.demo) {
        const cv = document.createElement("canvas");
        cv.width = 128; cv.height = 72;
        api.drawDemo(cv.getContext("2d"), 128, 72, t, c, false);
        slot.append(cv);
      } else {
        thumbs.get(c, t, 128, 72, "timeline").then((cv) => cv && token === tlToken && slot.append(cv));
      }
    }

    $$(".marker", tl).forEach((m) => m.remove());
    for (const m of c.markers || []) {
      const d = document.createElement("div");
      d.className = "marker";
      d.style.left = `${tToX(m)}px`;
      tl.append(d);
    }
    renderTracks();
  }

  new ResizeObserver(() => {
    resizeCanvas();
    buildTimeline();
    updateAll();
  }).observe(tl);

  function updateTimeline() {
    if (!S.clip || S.clip.kind !== "video") return;
    const w = tlW();
    const xi = tToX(S.inT), xo = tToX(S.outT);
    $("#dim-left").style.width = `${xi}px`;
    $("#dim-right").style.width = `${Math.max(0, w - xo)}px`;
    const sel = $("#sel");
    sel.style.left = `${xi}px`;
    sel.style.width = `${Math.max(0, xo - xi)}px`;
    tl.style.setProperty("--sel-l", `${xi}px`);
    tl.style.setProperty("--sel-r", `${Math.max(0, w - xo)}px`);
    $("#playhead").style.left = `${tToX(S.t)}px`;
    mt.render();
  }

  function drag(onMove, cursor) {
    return (e) => {
      if (!S.clip || S.clip.kind !== "video" || e.button !== 0) return;
      e.preventDefault();
      e.stopPropagation();
      const rect = tl.getBoundingClientRect();
      const wasPlaying = S.playing;
      if (wasPlaying) setPlaying(false);
      const move = (ev) => onMove(xToT(ev.clientX - rect.left));
      move(e);
      if (cursor) document.body.style.cursor = cursor;
      const up = () => {
        removeEventListener("pointermove", move);
        removeEventListener("pointerup", up);
        document.body.style.cursor = "";
      };
      addEventListener("pointermove", move);
      addEventListener("pointerup", up);
    };
  }
  const MIN_LEN = 0.5;
  $("#h-in").addEventListener("pointerdown", drag((t) => { S.inT = Math.min(t, S.outT - MIN_LEN); seek(S.inT); }, "ew-resize"));
  $("#h-out").addEventListener("pointerdown", drag((t) => { S.outT = Math.max(t, S.inT + MIN_LEN); seek(S.outT); }, "ew-resize"));
  $(".ph-knob").addEventListener("pointerdown", drag((t) => seek(t, true), "grabbing"));
  tl.addEventListener("pointerdown", drag((t) => seek(t, true)));

  // в монтаже границы отрезка — это его первый и последний куски
  function setIn() { if (!S.clip || mt.marking()) return; if (mt.active()) return mt.trimBefore(S.t); S.inT = clamp(S.t, 0, S.outT - MIN_LEN); updateAll(); }
  function setOut() { if (!S.clip || mt.marking()) return; if (mt.active()) return mt.trimAfter(S.t); S.outT = clamp(S.t, S.inT + MIN_LEN, S.clip.duration); updateAll(); }
  $("#btn-in").onclick = setIn;
  $("#btn-out").onclick = setOut;
  $("#btn-last30").onclick = () => {
    if (!S.clip || mt.marking()) return;
    const from = Math.max(0, S.clip.duration - 30);
    if (mt.active()) {
      mt.trimBefore(from);
      return seek(Math.max(from, mt.first()));
    }
    S.outT = S.clip.duration;
    S.inT = from;
    seek(from);
  };
  $("#btn-reset").onclick = () => { if (!S.clip) return; S.inT = 0; S.outT = S.clip.duration; updateAll(); };

  // монтаж: несколько кусков одним файлом (ui/montage.js)
  const mt = window.Montage.create({
    S, $, tl, tToX, xToT, seek, setPlaying, updateAll, updateExport, renderQuality, showProgress, work, workDone, toast, fmt, mb, api, loadClips, audioKeep, audioGains,
    quality: qualityArg, copyFile,
  });

  // ---------- звуковые дорожки ----------
  // Названия дорожек хранятся в файле. «Всё вместе» (система + микрофон) — для плееров и Discord,
  // в интерфейсе её не показываем: она остаётся в отрезке, только если оставлены и система, и микрофон.
  function trackNames(c) {
    if (!c || !c.audioTracks) return [];
    if (c.audioNames && c.audioNames.length === c.audioTracks) return c.audioNames;
    if (c.audioTracks === 3) return ["Всё вместе", "Звук системы", "Микрофон"];
    if (c.audioTracks === 1) return ["Звук"];
    return Array.from({ length: c.audioTracks }, (_, i) => `Дорожка ${i + 1}`);
  }

  const MIX = "Всё вместе";
  const hasMix = (names) => names[0] === MIX && names.includes("Звук системы") && names.includes("Микрофон");

  /// Дорожки, которые видит пользователь: [{ index, name }].
  function visibleTracks(c) {
    const names = trackNames(c);
    return names.map((name, index) => ({ index, name })).filter((t) => !(t.index === 0 && hasMix(names)));
  }

  const isOn = (i) => S.trackOn[i] !== false;
  const volOf = (i) => S.trackVol[i] ?? 100;

  /// Громкость каждой дорожки файла (1 — как есть). null — нигде не менялась.
  /// «Всё вместе» ядро сведёт заново из системы и микрофона с их громкостью.
  function audioGains(c) {
    const names = trackNames(c);
    const vis = visibleTracks(c).map((t) => t.index);
    if (!names.length || vis.every((i) => volOf(i) === 100)) return null;
    return names.map((_, i) => (vis.includes(i) ? volOf(i) : 100) / 100);
  }

  /// Какие дорожки оставить в отрезке (номера в файле). null — все.
  function audioKeep(c) {
    const names = trackNames(c);
    const vis = visibleTracks(c);
    if (!names.length || vis.every((t) => isOn(t.index))) return null;
    const keep = vis.filter((t) => isOn(t.index)).map((t) => t.index);
    if (hasMix(names)) {
      const sys = names.indexOf("Звук системы"), mic = names.indexOf("Микрофон");
      if (isOn(sys) && isOn(mic)) keep.unshift(0);
    }
    return keep;
  }

  // форма волны: грузится один раз на клип
  let peaksToken = 0;
  function renderTracks() {
    const c = S.clip;
    const box = $("#tracks");
    box.innerHTML = "";
    if (!c || c.kind !== "video") return;
    const vis = visibleTracks(c);
    const w = tlW();
    for (const t of vis) {
      const row = document.createElement("div");
      row.className = "track" + (isOn(t.index) ? "" : " off");
      row.dataset.index = t.index;
      for (const cls of ["", "hi"]) {
        const cv = document.createElement("canvas");
        cv.width = Math.max(1, Math.round(w * devicePixelRatio));
        cv.height = Math.round(24 * devicePixelRatio);
        if (cls) cv.className = cls;
        row.append(cv);
      }
      const name = document.createElement("label");
      name.className = "tname";
      name.title = trackNames(c).includes("Звук системы") && !["Звук системы", "Микрофон"].includes(t.name)
        ? "Отдельная дорожка приложения. В общем звуке приложение уже слышно через систему."
        : "Включить в просмотр и сохранение";
      name.innerHTML = `<span class="switch xs"><input type="checkbox"><span></span></span><span></span>`;
      name.lastChild.textContent = t.name;
      const cb = name.querySelector("input");
      cb.checked = isOn(t.index);
      cb.addEventListener("change", () => {
        S.trackOn = { ...S.trackOn, [t.index]: cb.checked };
        row.classList.toggle("off", !cb.checked);
        updateExport();
        playTracks();
      });
      name.addEventListener("pointerdown", (e) => e.stopPropagation());
      row.append(name);

      // громкость дорожки в отрезке: 0–200 %, двойной щелчок — 100 %
      const vol = document.createElement("label");
      vol.className = "tvol";
      vol.title = "Громкость дорожки в сохранённом отрезке: ползунок или колесо мыши. Двойной щелчок — 100 %";
      vol.innerHTML = `<input type="range" min="0" max="200" step="5"><span class="mono"></span>`;
      const range = vol.querySelector("input");
      const val = vol.querySelector("span");
      const show = () => {
        val.textContent = `${volOf(t.index)} %`;
        vol.classList.toggle("changed", volOf(t.index) !== 100);
      };
      range.setAttribute("aria-label", "Громкость: " + t.name);
      range.value = volOf(t.index);
      show();
      const set = (v) => {
        S.trackVol[t.index] = v;
        range.value = v;
        show();
        repaintTrack(row);
        updateExport();
        playTracks();
      };
      range.addEventListener("input", () => set(+range.value));
      vol.addEventListener("dblclick", () => set(100));
      vol.addEventListener("wheel", (e) => {
        e.preventDefault();
        set(clamp(volOf(t.index) + (e.deltaY < 0 ? 5 : -5), 0, 200));
      }, { passive: false });
      vol.addEventListener("pointerdown", (e) => e.stopPropagation());
      row.append(vol);
      box.append(row);
    }
    drawPeaks(c);
  }

  // пики дорожек текущего клипа — чтобы перерисовать волну при смене громкости
  let shownPeaks = null;
  function repaintTrack(row) {
    const p = shownPeaks && shownPeaks[+row.dataset.index];
    if (!p) return;
    const g = volOf(+row.dataset.index) / 100;
    const [base, hi] = row.querySelectorAll("canvas");
    paintWave(base, p, "#6d717a", g);
    paintWave(hi, p, "#4da8ff", g);
  }

  let peaksWait = ""; // для какого файла звук уже разбирается
  async function drawPeaks(c) {
    if (peaksWait === thumbKey(c)) return;
    const token = ++peaksToken;
    peaksWait = "";
    if (shownPeaks && shownPeaks.key === thumbKey(c)) {
      // тот же файл (например, изменился размер окна) — звук заново не разбираем
      for (const row of $$("#tracks .track")) repaintTrack(row);
      return;
    }
    shownPeaks = null;
    peaksWait = thumbKey(c);
    let peaks;
    try {
      peaks = c.demo ? demoPeaks(c) : await api.call("audio_peaks", { path: c.path, bins: 600 });
    } catch {
      return;
    } finally {
      if (token === peaksToken) peaksWait = "";
    }
    if (token !== peaksToken || !S.clip || thumbKey(S.clip) !== thumbKey(c)) return;
    shownPeaks = Object.assign(peaks, { key: thumbKey(c) });
    for (const row of $$("#tracks .track")) repaintTrack(row);
    playTracks();
  }

  /// Плеер звучит как сохранённый отрезок: какие дорожки и с какой громкостью играть.
  function playTracks() {
    const c = S.clip;
    if (!c || c.kind !== "video" || c.broken || c.demo) return trackAudio.set(null);
    const names = trackNames(c);
    const p = (i) => shownPeaks && shownPeaks[i];
    const lv = shownPeaks ? TrackAudio.level(p(names.indexOf("Звук системы")), p(names.indexOf("Микрофон"))) : null;
    trackAudio.set(c, TrackAudio.plan(names, isOn, volOf, lv));
  }

  function demoPeaks(c) {
    return trackNames(c).map((_, k) => {
      let s = c.seed + k * 977;
      const r = () => ((s = (s * 1664525 + 1013904223) >>> 0) / 4294967296);
      let talk = 1;
      return Array.from({ length: 600 }, () => {
        if (k > 1 && r() < 0.03) talk = r() < 0.5 ? 0 : 1;
        return (0.15 + r() * 0.6) * talk;
      });
    });
  }

  function paintWave(cv, peaks, color, gain = 1) {
    const ctx = cv.getContext("2d");
    const { width: w, height: h } = cv;
    ctx.clearRect(0, 0, w, h);
    ctx.fillStyle = color;
    const bar = 2 * devicePixelRatio;
    for (let x = 0; x < w; x += bar + devicePixelRatio) {
      const v = Math.min(1, (peaks[Math.min(peaks.length - 1, Math.floor((x / w) * peaks.length))] || 0) * gain);
      // громкость в дБ: тихое тоже видно
      const db = v > 0 ? 20 * Math.log10(v) : -90;
      const a = clamp((db + 54) / 54, 0, 1);
      const bh = Math.max(devicePixelRatio, a * h * 0.9);
      ctx.fillRect(x, (h - bh) / 2, bar, bh);
    }
  }

  // ---------- сохранение отрезка ----------
  $$("#save-mode .seg-btn").forEach((b) =>
    b.addEventListener("click", () => {
      $$("#save-mode .seg-btn").forEach((x) => x.classList.toggle("active", x === b));
      S.saveMode = b.dataset.m;
    })
  );

  // качество отрезка: original — без перекодирования; остальные — как в ядре (media::Quality)
  const QUALITY = {
    high: { maxH: 1440, bpp: 0.06, name: "Высокое" },
    medium: { maxH: 1080, bpp: 0.05, name: "Среднее" },
    low: { maxH: 720, bpp: 0.045, name: "Низкое" },
  };
  S.mixdown = localStorageGet("clipback.mixdown") === "1";
  S.exportQuality = localStorageGet("clipback.exportQuality") || "original";
  if (S.exportQuality !== "original" && S.exportQuality !== "discord" && !QUALITY[S.exportQuality]) S.exportQuality = "original";
  // лимит «под размер» — как в ядре (media::Quality::for_size)
  S.discordMb = +localStorageGet("clipback.discordMb") || 10;
  function sizeFit(len, mbLimit, tracks) {
    const video = (mbLimit * 8e6 * 0.92) / Math.max(len, 0.5) - 160000 * tracks;
    if (video < 250000) return { ok: false, maxSecs: Math.floor((mbLimit * 8e6 * 0.92) / (250000 + 160000 * tracks)) };
    const h = video >= 8e6 ? 1440 : video >= 4e6 ? 1080 : video >= 1.8e6 ? 720 : video >= 9e5 ? 540 : 480;
    return { ok: true, h, video };
  }
  const exportTracks = (c) => Math.min(1, audioKeep(c)?.length ?? c.audioTracks ?? 0);

  const ruPlural = new Intl.PluralRules("ru");
  const trackCountText = (n) => n + " " + ({ one: "дорожка", few: "дорожки", many: "дорожек" }[ruPlural.select(n)] || "дорожек");
  let soundDisplay;
  function renderExportSound(c) {
    if (soundDisplay && soundDisplay.clip === c && soundDisplay.on === S.trackOn && soundDisplay.quality === S.exportQuality &&
        soundDisplay.mixdown === S.mixdown && soundDisplay.busy === S.busy) return;
    soundDisplay = { clip: c, on: S.trackOn, quality: S.exportQuality, mixdown: S.mixdown, busy: S.busy };
    const selected = audioKeep(c);
    const names = trackNames(c).filter((_, index) => !selected || selected.includes(index));
    const discord = S.exportQuality === "discord";
    const single = discord || S.mixdown;
    for (const button of $$("#sound-export-mode button")) {
      const active = (button.dataset.mode === "mix") === single;
      button.classList.toggle("active", active);
      button.setAttribute("aria-pressed", String(active));
      button.disabled = S.busy || discord || !c.audioTracks;
    }
    const n = names.length;
    const summary = !n ? "Файл без звука" : single
      ? (discord ? "Для Discord · 1 звуковая дорожка" : "1 звуковая дорожка")
      : trackCountText(n);
    // The system track already contains application sound.
    const sources = names.includes("Звук системы")
      ? names.filter((name) => name === "Звук системы" || name === "Микрофон")
      : names;
    // какие дорожки попадут в файл, видно на таймлайне; перечень — в подсказке
    $("#sound-export-mode").title = !n ? "" : single
      ? summary + " · " + sources.join(" + ")
      : summary + " · " + names.join(", ");
    showHint($("#sound-export-result"), n ? "" : summary);
  }
  for (const button of $$("#sound-export-mode button")) {
    button.onclick = () => {
      S.mixdown = button.dataset.mode === "mix";
      localStorageSet("clipback.mixdown", S.mixdown ? "1" : "");
      updateExport();
    };
  }

  function qualityOut(c, q) {
    const p = QUALITY[q];
    let w = c.width, h = c.height;
    if (h > p.maxH) { w = Math.round((w * p.maxH) / h); h = p.maxH; }
    w -= w % 2; h -= h % 2;
    const fps = c.fps > 1 ? c.fps : 60;
    const bitrate = clamp(w * h * fps * p.bpp, 5e5, 8e7);
    return { w, h, bitrate };
  }

  /// Строка под полем нужна, только когда есть что сказать: значение, ошибка.
  function showHint(el, text) {
    el.textContent = text;
    el.hidden = !text;
  }

  function renderQuality() {
    $$("#export-quality .seg-btn").forEach((b) => b.classList.toggle("active", b.dataset.q === S.exportQuality));
    const c = S.clip;
    const hint = $("#quality-hint");
    const discord = S.exportQuality === "discord";
    $("#discord-sizes").hidden = !discord;
    hint.classList.remove("warn");
    if (discord) {
      $$("#discord-sizes .chip").forEach((b) => b.classList.toggle("active", +b.dataset.mb === S.discordMb));
      const own = $("#discord-own");
      if (document.activeElement !== own) own.value = [10, 20, 50, 500].includes(S.discordMb) ? "" : S.discordMb;
      own.placeholder = "своё";
      own.parentElement.classList.toggle("active", ![10, 20, 50, 500].includes(S.discordMb));
      if (!c) return showHint(hint, "");
      const f = sizeFit(mt.active() ? mt.total() : S.outT - S.inT, S.discordMb, exportTracks(c));
      if (!f.ok) {
        hint.classList.add("warn");
        showHint(hint, `Не влезет в ${S.discordMb} МБ — максимум ${f.maxSecs} с`);
      } else {
        showHint(hint, `${Math.min(f.h, c.height)}p, ≈ ${(f.video / 1e6).toFixed(1)} Мбит/с`);
      }
    } else if (S.exportQuality === "original" || !c) {
      showHint(hint, "");
    } else {
      const o = qualityOut(c, S.exportQuality);
      showHint(hint, `${o.h}p, ≈ ${(o.bitrate / 1e6).toFixed(1)} Мбит/с`);
    }
  }

  $$("#export-quality .seg-btn").forEach((b) =>
    b.addEventListener("click", () => {
      S.exportQuality = b.dataset.q;
      localStorageSet("clipback.exportQuality", S.exportQuality);
      renderQuality();
      updateExport();
    })
  );

  $$("#discord-sizes .chip").forEach((b) =>
    b.addEventListener("click", () => setDiscordMb(+b.dataset.mb))
  );
  $("#discord-own").addEventListener("change", (e) => {
    const v = Math.round(+e.target.value);
    if (v >= 1 && v <= 10000) setDiscordMb(v);
  });
  function setDiscordMb(v) {
    S.discordMb = v;
    localStorageSet("clipback.discordMb", String(v));
    renderQuality();
    updateExport();
  }

  function estimateSize(c, len) {
    if (S.exportQuality === "discord") {
      const f = sizeFit(len, S.discordMb, exportTracks(c));
      return f.ok ? Math.min(S.discordMb * 1e6 * 0.92, (f.video / 8 + 20000 * exportTracks(c)) * len) : S.discordMb * 1e6;
    }
    if (S.exportQuality === "original" || !QUALITY[S.exportQuality]) return c.duration > 0 ? (c.size / c.duration) * len : 0;
    const tracks = S.mixdown ? exportTracks(c) : audioKeep(c)?.length ?? (c.audioTracks || 0);
    return (qualityOut(c, S.exportQuality).bitrate / 8 + tracks * 20000) * len;
  }

  function updateExport() {
    const c = S.clip;
    if (!c || c.kind !== "video") return;
    renderExportSound(c);
    const len = mt.active() ? mt.total() : S.outT - S.inT;
    $("#est-len").textContent = fmt(len, 1);
    $("#est-size").textContent = c.duration > 0 ? mb(estimateSize(c, len)) : "—";
    // клип целиком и без изменений: сохранять рядом его копию незачем, а копировать — можно
    const whole = !(S.mixdown && multiTrack(c)) && !selected(c) && audioKeep(c) === null && audioGains(c) === null;
    const tooLong = S.exportQuality === "discord" && !sizeFit(len, S.discordMb, exportTracks(c)).ok;
    const no = S.busy || tooLong || mt.marking() || (mt.active() && len < 0.1);
    $("#btn-copy").disabled = no;
    for (const id of ["#btn-in", "#btn-out", "#btn-last30"]) $(id).disabled = mt.marking();
    $("#btn-export").disabled = no || whole;
    if (S.exportQuality === "discord") renderQuality(); // подсказка зависит от длины отрезка
    mt.qualityHint();
    $("#export-wrap").title = whole ? "Выделите отрезок на таймлайне, выключите дорожку или выберите качество" : "Ctrl+S";
  }

  function showProgress(f) {
    if (f !== null) work.progress(f);
  }
  const cancelled = (e) => /отменено/.test(String(e));

  /// Что делает «Сохранить отрезок» — для слоя прогресса.
  function exportAction(replace) {
    if (S.exportQuality === "discord") return `Сжимаю под ${S.discordMb} МБ…`;
    return replace ? "Обрезаю клип…" : "Сохраняю отрезок…";
  }

  async function exportClip() {
    const c = S.clip;
    if (!c || c.kind !== "video" || S.busy || $("#btn-export").disabled) return;
    if (mt.active()) return mt.save();
    // клип целиком, только в одну дорожку — ядро не режет его, а сводит звук
    if (S.saveMode === "copy" && S.mixdown && multiTrack(c) && !selected(c)) return oneTrack([c]);
    const len = S.outT - S.inT;
    const replace = S.saveMode === "replace";
    if (replace && !(await confirmBox("Оставить только отрезок?", `В файле останется ${fmt(len, 1)}, остальное видео удалится.`, "Заменить"))) return;
    S.busy = true;
    updateExport();
    work.start(exportAction(replace));
    if (replace) {
      releaseMedia();
      thumbs.forget(c.path);
    }
    try {
      const r = await api.call("trim_clip", {
        path: c.path,
        start: S.inT,
        end: S.outT,
        replace,
        mixdown: S.mixdown || S.exportQuality === "discord",
        audioKeep: audioKeep(c),
        audioGains: audioGains(c),
        quality: qualityArg(),
      });
      const shift = S.inT - r.start;
      const note = shift > 0.05 ? `Начало на ${shift.toFixed(1)} с раньше: без потерь режется только по ключевому кадру` : "";
      const sub = `${fmt(r.end - r.start, 1)} · ${mb(r.clip.size)}${S.exportQuality === "discord" ? ` из ${S.discordMb} МБ` : ""}`;
      if (!work.done(sub, r.clip.path, note)) toast(replace ? "Клип обрезан" : "Отрезок сохранён", sub, "scissors", copyAction(r.clip.path));
      await loadClips(r.clip.path);
    } catch (e) {
      work.fail();
      if (cancelled(e)) toast("Сохранение отменено", replace ? "Клип остался как был" : "", "info");
      else toast("Не удалось сохранить отрезок", String(e), "error");
      if (replace) selectClip(c, true); // отрезок остаётся выделенным
    } finally {
      workDone();
    }
  }
  $("#btn-export").onclick = exportClip;

  async function saveFrame() {
    if (isVeiled()) return revealClip();
    const c = S.clip;
    if (!c || c.kind !== "video" || c.broken) return;
    const label = clipTitle(c);
    try {
      let png = "";
      if (!c.demo) {
        if (!video.videoWidth) throw "кадр ещё не загрузился";
        const cv = document.createElement("canvas");
        cv.width = video.videoWidth;
        cv.height = video.videoHeight;
        cv.getContext("2d").drawImage(video, 0, 0);
        const jpeg = S.state && S.state.settings.screenshotFormat !== "png";
        png = cv.toDataURL(jpeg ? "image/jpeg" : "image/png", 0.92).split(",")[1];
      }
      const e = await api.call("save_frame", { pngBase64: png, label, from: S.clip && !S.clip.demo ? S.clip.path : null });
      toast("Кадр сохранён", `${fmt(S.t, 2)} · ${e.name}`, "camera");
    } catch (e) {
      toast("Не удалось сохранить кадр", String(e), "error");
    }
  }
  $("#btn-frame").onclick = saveFrame;

  // ---------- редактор скриншота ----------
  async function editShot() {
    const c = S.clip;
    if (!c || c.kind !== "shot" || !window.ImageEditor) return;
    if (!(await revealClip())) return;
    let src;
    try {
      if (c.demo) {
        src = document.createElement("canvas");
        src.width = 1920;
        src.height = 1080;
        api.drawDemo(src.getContext("2d"), src.width, src.height, 10, c);
      } else {
        src = await new Promise((res, rej) => {
          const im = new Image();
          im.crossOrigin = "anonymous";
          im.onload = () => res(im);
          im.onerror = () => rej("картинка не загрузилась");
          im.src = api.fileUrl(c.path) + (api.fileUrl(c.path).includes("?") ? "&" : "?") + "edit=" + c.modified;
        });
      }
    } catch (e) {
      return toast("Не удалось открыть редактор", String(e), "error");
    }
    window.ImageEditor.open(src, {
      title: clipTitle(c),
      jpeg: /\.jpe?g$/i.test(c.path),
      onCopy: copyShotImage,
      onSave: async (png, replace) => {
        try {
          const e = await api.call("save_edited_image", { path: c.path, pngBase64: png, replace });
          toast(replace ? "Скриншот изменён" : "Копия сохранена", e.name, "check");
          S.pendingSelect = e.path;
          await loadClips(e.path);
        } catch (err) {
          toast("Не удалось сохранить", String(err), "error");
          throw err;
        }
      },
    });
  }
  $("#btn-edit").onclick = editShot;
  // «Копировать» у скриншота — сама картинка, чтобы Ctrl+V вставил её в любой чат
  async function copyShotImage(b64) {
    try {
      await api.call("copy_image", { pngBase64: b64 });
      toast("Скопировано", "Ctrl+V", "copy");
    } catch (e) {
      toast("Не получилось скопировать", String(e), "error");
    }
  }
  async function copyShot() {
    const c = S.clip;
    if (!c || c.kind !== "shot") return;
    try {
      const im = await new Promise((res, rej) => {
        const i = new Image();
        i.crossOrigin = "anonymous";
        i.onload = () => res(i);
        i.onerror = () => rej("картинка не загрузилась");
        i.src = c.demo ? "" : api.fileUrl(c.path) + "?copy=" + c.modified;
      });
      const cv = document.createElement("canvas");
      cv.width = im.naturalWidth;
      cv.height = im.naturalHeight;
      cv.getContext("2d").drawImage(im, 0, 0);
      await copyShotImage(cv.toDataURL("image/png").split(",")[1]);
    } catch (e) {
      // не вышло картинкой — копируем файл, его тоже можно вставить в Discord
      copyFile(c.path);
    }
  }
  $("#btn-shot-copy").onclick = copyShot;

  // ---------- копирование: выделенное — одним файлом в буфер обмена ----------
  const isOpen = (c) => !!S.clip && samePath(c.path, S.clip.path);
  function qualityArg() {
    return S.exportQuality === "discord" ? `discord:${S.discordMb}` : S.exportQuality;
  }

  /// Что выделено в открытом клипе: куски [[начало, конец], …]. null — клип целиком, как есть.
  function selected(c) {
    if (c.kind !== "video" || !isOpen(c)) return null;
    if (mt.active()) return mt.pairs();
    const all = S.inT <= 0.01 && S.outT >= c.duration - 0.01;
    return all && S.exportQuality === "original" ? null : [[S.inT, S.outT]];
  }

  /// Файл для отправки. Звук — одной дорожкой: Discord и плееры играют только первую.
  /// how: "copy" — в буфер обмена, "share" — только путь (для перетаскивания).
  async function share(how, c, pieces) {
    const args = { path: c.path, audioKeep: isOpen(c) ? audioKeep(c) : null, audioGains: isOpen(c) ? audioGains(c) : null };
    if (pieces) {
      try {
        return { path: await api.call(`${how}_trim`, { ...args, pieces, quality: qualityArg() }), cut: true };
      } catch (e) {
        // ядро старше интерфейса и отрезков не отдаёт — остаётся клип целиком
        if (!/^Command \S+ not found|^нет команды/.test(String(e))) throw e;
      }
    }
    return { path: await api.call(how === "copy" ? "copy_clip" : "share_copy", args), cut: false };
  }

  async function copying(run, name) {
    if (S.busy) return;
    S.busy = true;
    updateExport();
    work.start("Копирую…");
    try {
      toast(name(await run()), "Ctrl+V", "copy");
    } catch (e) {
      if (cancelled(e)) toast("Копирование отменено", "", "info");
      else toast("Не удалось скопировать", String(e), "error");
    } finally {
      work.fail(); // «Готово» здесь не нужно — скажет уведомление
      workDone();
    }
  }
  /// «Копировать» и Ctrl+C.
  function copySelection() {
    const c = S.clip;
    if (!c || c.broken) return;
    if (c.kind === "shot") return copyShot();
    if ($("#btn-copy").disabled) return;
    const pieces = selected(c), montage = mt.active();
    return copying(() => share("copy", c, pieces), (r) => (!r.cut ? "Клип скопирован" : montage ? "Монтаж скопирован" : "Отрезок скопирован"));
  }
  /// Готовый файл целиком (только что сохранённый).
  function copyFile(path) {
    return copying(() => api.call("copy_clip", { path, audioKeep: null, audioGains: null }), () => "Скопировано");
  }
  const copyAction = (path) => ({ label: "Копировать", run: () => copyFile(path) });
  $("#btn-copy").onclick = copySelection;

  // ---------- «В одну дорожку»: копия рядом с клипом для отправки из папки ----------
  /// В клипе несколько звуковых дорожек — плееры и мессенджеры сыграют только первую.
  function multiTrack(c) {
    return !!c && c.kind === "video" && !c.broken && (c.audioTracks || 0) > 1;
  }

  async function oneTrack(list) {
    list = list.filter(multiTrack);
    if (!list.length || S.busy) return;
    S.busy = true;
    updateExport();
    work.start(list.length === 1 ? "Сохраняю копию…" : `Сохраняю копии (${list.length})…`);
    try {
      const single = list.length === 1 && list[0] === S.clip;
      const r = await api.call("one_track_clips", { paths: list.map((c) => c.path), audioKeep: single ? audioKeep(list[0]) : null, audioGains: single ? audioGains(list[0]) : null });
      const one = r.length === 1;
      const sub = one ? `${clipTitle(r[0])} · ${mb(r[0].size)}` : `${r.length} шт. рядом с оригиналами`;
      if (!work.done(sub, r[0].path)) toast(one ? "Копия сохранена" : "Копии сохранены", sub, "check", one ? copyAction(r[0].path) : null);
      S.picked.clear();
      await loadClips(list.length === 1 ? r[0].path : undefined);
    } catch (e) {
      work.fail();
      if (cancelled(e)) toast("Отменено", "", "info");
      else toast("Не удалось сохранить копию", String(e), "error");
    } finally {
      workDone();
    }
  }
  $("#pick-one").onclick = () => oneTrack(S.clips.filter((c) => S.picked.has(c.path)));
  $("#btn-reveal").onclick = () => S.clip && call("reveal_clip", { path: S.clip.path }, "Не удалось открыть папку");

  // в корзину: по умолчанию спрашиваем, галочка «Больше не спрашивать» выключает вопрос
  // (вернуть его можно в настройках → Программа)
  async function deleteClip(c = S.clip) {
    if (c) return deleteClips([c]);
  }

  async function deleteClips(list) {
    list = (list || []).filter(Boolean);
    if (!list.length || S.busy) return;
    const total = list.reduce((a, c) => a + c.size, 0);
    const s = S.state && S.state.settings;
    if (s && s.confirmDelete) {
      const what = list.length === 1 ? `«${clipTitle(list[0])}»` : `${list.length} шт., ${mb(total)}`;
      const ok = await confirmBox("Отправить в корзину?", `${what} можно будет вернуть.`, "В корзину", "Больше не спрашивать");
      if (!ok) return;
      if (confirmBox.checked) saveSettings({ confirmDelete: false });
    }
    const paths = new Set(list.map((c) => c.path));
    const current = S.clip && paths.has(S.clip.path);
    const shown = visible();
    const idx = current ? shown.findIndex((x) => x.path === S.clip.path) : -1;
    const next = current ? shown.slice(idx + 1).find((x) => !paths.has(x.path)) || shown.slice(0, idx).reverse().find((x) => !paths.has(x.path)) : null;
    if (current) releaseMedia();
    list.forEach((c) => thumbs.forget(c.path));
    try {
      const r = await fileOp("delete_clips", { paths: [...paths] });
      S.picked.clear();
      if (current) {
        keepEdits(); // клип могут вернуть из корзины
        S.clip = null;
      }
      const title = r.count === 1 ? "В корзине" : `В корзине: ${r.count} шт.`;
      const sub = r.count === 1 ? clipTitle(list[0]) : mb(r.bytes);
      toast(title, sub, "trash", {
        label: "Вернуть",
        ms: 9000,
        run: async () => {
          try {
            const back = await fileOp("undo_delete", { batch: r.batch });
            toast("Возвращено", back.length === 1 ? "Клип снова в списке" : `${back.length} шт. снова в списке`, "check");
            await loadClips(back[0]);
          } catch (e) {
            toast("Не получилось вернуть", String(e), "error");
          }
        },
      });
      if (r.errors && r.errors.length) toast("Не всё удалилось", r.errors[0], "error");
      await loadClips(current ? next && next.path : S.clip && S.clip.path);
    } catch (e) {
      toast("Не удалось удалить", String(e), "error");
      if (current && S.clip) selectClip(S.clip, true);
    }
  }
  $("#btn-delete").onclick = () => deleteClip();

  // переименование: щелчок по названию
  const title = $("#clip-title");
  title.addEventListener("click", () => {
    if (!S.clip || title.isContentEditable) return;
    title.contentEditable = "true";
    title.textContent = S.clip.name;
    title.focus();
    document.getSelection().selectAllChildren(title);
  });
  title.addEventListener("keydown", (e) => {
    e.stopPropagation();
    if (e.key === "Enter") { e.preventDefault(); title.blur(); }
    if (e.key === "Escape") { title.textContent = S.clip ? S.clip.name : ""; title.blur(); }
  });
  title.addEventListener("blur", async () => {
    if (!title.isContentEditable) return;
    title.contentEditable = "false";
    const c = S.clip;
    const name = title.textContent.trim();
    if (!c || !name || name === c.name) {
      if (c) title.textContent = clipTitle(c);
      return;
    }
    try {
      const e = await fileOp("rename_clip", { path: c.path, name });
      thumbs.forget(c.path);
      edits.move(c.path, e);
      const cv = listThumbs.get(thumbKey(c));
      if (cv) listThumbs.set(thumbKey(e), cv);
      if (cv && !c.hidden && savedThumbs.allow(e)) savedThumbs.put(e, cv);
      // тот же клип под новым именем: отрезок, монтаж и место остаются
      if (S.clip === c) {
        if (S.unveiled === c.path) S.unveiled = e.path;
        S.clip = { ...c, path: e.path, name: e.name, modified: e.modified };
        await loadClips(e.path);
      } else await loadClips();
    } catch (err) {
      toast("Не удалось переименовать", String(err), "error");
      title.textContent = clipTitle(c);
    }
  });

  // ---------- главный цикл ----------
  function resizeCanvas() {
    const r = stage.getBoundingClientRect();
    const w = Math.min(r.width, (r.height * 16) / 9);
    vc.width = Math.max(320, Math.round(w * devicePixelRatio));
    vc.height = Math.round((vc.width * 9) / 16);
  }

  function updateAll() {
    const c = S.clip;
    $("#tc-cur").textContent = fmt(S.t);
    if (c && c.kind === "video" && isFullView()) renderFvSeek();
    if (c && c.kind === "video") {
      $("#sel-len").textContent = fmt(S.outT - S.inT, 1);
      $("#sel-range").textContent = `${fmt(S.inT, 1)} — ${fmt(S.outT, 1)}`;
      updateTimeline();
      updateExport();
    }
  }

  let last = performance.now();
  // цикл кадров крутится, только пока играет видео (в браузере — всегда, там демо-фон):
  // спрятанные окна иначе просыпались бы 60 раз в секунду
  let frameOn = false;
  function kickFrames() {
    if (frameOn) return;
    frameOn = true;
    last = performance.now();
    requestAnimationFrame(frame);
  }
  function frame(now) {
    const dt = Math.min(0.1, (now - last) / 1000);
    last = now;
    const c = S.clip;
    if (c && c.kind === "video" && S.playing) {
      if (c.demo) S.t += dt * S.speed;
      else S.t = video.currentTime;
      if (mt.active()) mt.tick();
      else if (S.loopSel && S.t >= S.outT) seek(S.inT);
      else if (S.t >= c.duration) { S.t = c.duration; setPlaying(false); }
      updateAll();
    }
    if (c && c.demo) api.drawDemo(vctx, vc.width, vc.height, c.kind === "video" ? S.t : 10, c);
    if (MODE === "browser") drawGameBg(now);
    if (MODE === "browser" || S.playing) requestAnimationFrame(frame);
    else frameOn = false;
  }

  // ---------- настройки ----------
  function openSettings(tab) {
    fillSettings();
    if (tab) switchTab(tab);
    $("#settings").classList.add("open");
    if (!S.monitors.length) {
      api.call("list_monitors").then((m) => { S.monitors = m; fillSettings(); }).catch(() => {});
    }
    refreshMics();
    refreshApps();
    syncMeter();
    // клавиатура — сразу в окно настроек
    $("#settings .nav-item.active").focus({ preventScroll: true });
  }
  function closeSettings() {
    const hadFocus = $("#settings").contains(document.activeElement);
    $("#settings").classList.remove("open");
    stopKeyCapture();
    syncMeter();
    if (hadFocus) $("#btn-settings").focus({ preventScroll: true });
  }
  function switchTab(tab) {
    $$(".nav-item").forEach((x) => x.setAttribute("aria-current", x.classList.toggle("active", x.dataset.tab === tab) ? "page" : "false"));
    $$(".tab").forEach((t) => t.classList.toggle("active", t.dataset.tab === tab));
    syncMeter();
  }
  $("#btn-settings").onclick = () => openSettings();
  $("#settings-close").onclick = closeSettings;
  $("#settings").addEventListener("pointerdown", (e) => e.target.id === "settings" && closeSettings());
  // переключатели и ползунки в настройках называются по подписи своей строки (для экранного диктора)
  $$("#settings .opt").forEach((o) => {
    const name = o.querySelector("b");
    if (name) o.querySelectorAll("input, select").forEach((i) => i.hasAttribute("aria-label") || i.setAttribute("aria-label", name.textContent));
  });
  $$(".nav-item").forEach((b) => b.addEventListener("click", () => switchTab(b.dataset.tab)));

  /// Битрейт записи, Мбит/с — как в настройках приложения (settings.rs).
  function bitrate(s) {
    if (s.quality === "custom") return s.customBitrate;
    const capH = S.state && S.state.capture ? S.state.capture.height : 1080;
    const h = s.maxHeight ? Math.min(s.maxHeight, capH) : capH;
    const base = { low: 5, medium: 8, high: 14 }[s.quality] || 8;
    return clamp(Math.round(base * (h / 1080) ** 2 * Math.sqrt(s.fps / 60)), 2, 120);
  }

  const perMinute = (mbps) => mb((mbps * 1e6 / 8) * 60);

  function showBufMem(s, minutes) {
    const tracks = (S.state.capture && S.state.capture.audio && S.state.capture.audio.length) || 1;
    const m = bufferMem(bitrate(s), minutes, tracks, S.state.memTotal, S.state.peakRatio || undefined);
    const el = $("#buf-mem");
    el.textContent = m.text;
    el.title = m.warn ? "Игре может не хватить памяти. Уменьшите длину или качество" : "";
    el.classList.toggle("warn-text", m.warn);
  }

  function fillSettings() {
    const st = S.state;
    if (!st) return;
    const s = st.settings;
    $("#set-buffer").value = Math.round(s.bufferMinutes * 2);
    $("#set-buffer-val").textContent = `${s.bufferMinutes} мин`;
    showBufMem(s, s.bufferMinutes);
    $("#set-record-on-start").checked = s.recordOnStart;
    $("#set-autostart").checked = s.autostart;
    $("#set-close-to-tray").checked = s.closeToTray;
    $("#set-height").value = s.maxHeight ? String(s.maxHeight) : "";
    $$("#set-fps .seg-btn").forEach((b) => b.classList.toggle("active", +b.dataset.v === s.fps));
    $$("#set-quality .seg-btn").forEach((b) => b.classList.toggle("active", b.dataset.v === s.quality));
    $("#set-bitrate").textContent = `≈ ${bitrate(s)} Мбит/с — около ${perMinute(bitrate(s))} за минуту видео`;
    $("#custom-bitrate-row").hidden = s.quality !== "custom";
    $("#set-custom-bitrate").value = s.customBitrate;
    $("#set-custom-bitrate-val").textContent = `${s.customBitrate} Мбит/с`;
    $("#set-encoder").textContent = st.capture ? st.capture.encoder : "—";
    $("#set-outdir").textContent = s.outDir;
    $("#set-fast-replay").checked = s.fastReplay;
    $("#set-replay-stage").textContent = s.replayStageDir;

    // звук
    $$("#set-audio-mode .seg-btn").forEach((b) => b.classList.toggle("active", b.dataset.v === s.audioMode));
    const recorded = [];
    if (s.systemAudio && s.mic) recorded.push("Всё вместе");
    if (s.systemAudio) recorded.push("Звук системы");
    if (s.mic) recorded.push("Микрофон");
    if (s.audioMode === "advanced") recorded.push(...(s.appTracks || []).filter((t) => t.enabled && t.exe).map((t) => t.name || t.exe));
    $("#audio-mode-hint").textContent = recorded.length ? trackCountText(recorded.length) + " · " + recorded.join(", ") : "Запись без звука";
    $("#apps-section").hidden = s.audioMode !== "advanced";
    $("#set-system-audio").checked = s.systemAudio;
    $("#set-mic").checked = s.mic;
    $$(".mic-row").forEach((r) => r.classList.toggle("disabled", !s.mic));
    const micSel = $("#set-mic-device");
    const mics = S.mics || [];
    micSel.innerHTML = `<option value="">Как в Windows</option>` + mics.map(() => `<option></option>`).join("");
    [...micSel.options].slice(1).forEach((o, i) => {
      o.value = mics[i].id;
      o.textContent = mics[i].name + (mics[i].isDefault ? " — основной в Windows" : "");
    });
    const mine = currentMic();
    if (s.micDevice && !mine) {
      // выбранного микрофона сейчас нет — показываем, какой это был, а не пустую строку
      const name = micShort(s.micName || "Выбранный микрофон");
      micSel.append(new Option(S.mics ? `${name} — не найден` : name, s.micDevice));
    }
    micSel.value = s.micDevice ? (mine || { id: s.micDevice }).id : "";
    micSel.disabled = !s.mic;
    $("#set-mic-gain").value = Math.round(s.micGain * 100);
    $("#set-mic-gain-val").textContent = `×${s.micGain.toFixed(2).replace(/\.?0+$/, "")}`;
    renderMicHint();
    renderAppTracks();
    const aerr = st.capture && st.capture.audioError;
    $("#audio-error").hidden = !aerr;
    $("#audio-error").textContent = aerr ? `Звук не пишется: ${aerr}` : "";

    $("#set-check-updates").checked = s.checkUpdates;
    $("#set-save-sound").checked = s.saveSound;
    $("#set-rec-indicator").checked = s.recordIndicator;
    $("#set-mic-agc").checked = s.micAgc;
    $("#set-confirm-delete").checked = s.confirmDelete;
    $("#set-game-folders").checked = s.gameFolders;
    $("#set-clip-start").value = s.clipStart;
    $("#set-shot-clipboard").checked = s.screenshotClipboard;
    $("#set-rec-cursor").checked = s.recordCursor;
    $("#set-auto-clean").checked = s.autoClean;
    $("#set-clean-gb").value = String(s.cleanMaxGb);
    $("#set-clean-days").value = String(s.cleanMaxDays);
    $$(".clean-row").forEach((r) => r.classList.toggle("disabled", !s.autoClean));
    $$("#set-shot-format .seg-btn").forEach((b) => b.classList.toggle("active", b.dataset.v === s.screenshotFormat));
    $("#about-kind").textContent = st.portable ? "portable-версия" : "установленная версия";
    renderUpdate();
    $$(".keybind").forEach((k) => { if (!k.classList.contains("listening")) k.textContent = s[k.dataset.key] || "Выключено"; });
    // настройки может ещё не быть: ядро старше интерфейса
    $("#row-save-short").hidden = s.hotkeySaveShort === undefined;
    $("#save-short-off").hidden = !s.hotkeySaveShort;
    const sel = $("#set-monitor");
    const mons = S.monitors.length ? S.monitors : [{ index: s.monitor, name: `Монитор ${s.monitor + 1}`, width: 0, height: 0 }];
    sel.innerHTML = mons.map((m) => `<option value="${m.index}">${m.index + 1}: ${m.name}${m.width ? ` · ${m.width}×${m.height}` : ""}</option>`).join("");
    sel.value = String(s.monitor);
  }

  async function saveSettings(patch) {
    const s = { ...S.state.settings, ...patch };
    try {
      S.state.settings = await api.call("set_settings", { settings: s });
    } catch (e) {
      toast("Не удалось сохранить настройки", String(e), "error");
    }
    renderState();
  }

  $("#set-buffer").addEventListener("input", (e) => {
    const m = e.target.value / 2;
    $("#set-buffer-val").textContent = `${m} мин`;
    showBufMem(S.state.settings, m);
  });
  $("#set-buffer").addEventListener("change", (e) => saveSettings({ bufferMinutes: e.target.value / 2 }));
  $("#set-record-on-start").addEventListener("change", (e) => saveSettings({ recordOnStart: e.target.checked }));
  $("#set-autostart").addEventListener("change", (e) => saveSettings({ autostart: e.target.checked }));
  $("#set-close-to-tray").addEventListener("change", (e) => saveSettings({ closeToTray: e.target.checked }));
  $("#set-check-updates").addEventListener("change", (e) => saveSettings({ checkUpdates: e.target.checked }));
  $("#set-save-sound").addEventListener("change", (e) => saveSettings({ saveSound: e.target.checked }));
  $("#set-rec-indicator").addEventListener("change", (e) => saveSettings({ recordIndicator: e.target.checked }));
  $("#set-mic-agc").addEventListener("change", (e) => saveSettings({ micAgc: e.target.checked }));
  $("#set-confirm-delete").addEventListener("change", (e) => saveSettings({ confirmDelete: e.target.checked }));
  $("#set-game-folders").addEventListener("change", (e) => saveSettings({ gameFolders: e.target.checked }));
  $("#set-clip-start").addEventListener("change", (e) => saveSettings({ clipStart: e.target.value }));
  $("#set-shot-clipboard").addEventListener("change", (e) => saveSettings({ screenshotClipboard: e.target.checked }));
  $("#set-rec-cursor").addEventListener("change", (e) => saveSettings({ recordCursor: e.target.checked }));

  // автоочистка: перед включением или ужесточением лимита — показать, что уйдёт в корзину
  async function setClean(patch, input) {
    const s = { ...S.state.settings, ...patch };
    if (s.autoClean && (s.cleanMaxGb || s.cleanMaxDays)) {
      try {
        const p = await api.call("clean_preview", { maxGb: s.cleanMaxGb, maxDays: s.cleanMaxDays });
        if (p.count && !(await confirmBox("Включить автоочистку?", `Сейчас в корзину уйдут ${p.count} шт. (${mb(p.bytes)}) — самые старые клипы. Избранное останется.`, "Включить"))) {
          fillSettings();
          return;
        }
      } catch {}
    }
    saveSettings(patch);
  }
  $("#set-auto-clean").addEventListener("change", (e) => setClean({ autoClean: e.target.checked }));
  $("#set-clean-gb").addEventListener("change", (e) => setClean({ cleanMaxGb: +e.target.value }));
  $("#set-clean-days").addEventListener("change", (e) => setClean({ cleanMaxDays: +e.target.value }));
  $$("#set-shot-format .seg-btn").forEach((b) => b.addEventListener("click", () => saveSettings({ screenshotFormat: b.dataset.v })));

  // Небольшой разбор Markdown со страницы релиза: заголовки, списки, **жирный**, `код`.
  // Сначала всё экранируется — HTML из текста не выполняется.
  function notesHtml(md) {
    const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    const inline = (s) => esc(s).replace(/\*\*(.+?)\*\*/g, "<b>$1</b>").replace(/`([^`]+)`/g, "<code>$1</code>");
    let html = "", depth = 0;
    const setDepth = (d) => {
      while (depth < d) (html += "<ul>"), depth++;
      while (depth > d) (html += "</ul>"), depth--;
    };
    for (const raw of String(md || "").replace(/\r/g, "").split("\n")) {
      const line = raw.replace(/\s+$/, "");
      const li = line.match(/^(\s*)[-*] (.*)$/);
      if (li) {
        setDepth(Math.min(3, Math.floor(li[1].length / 2) + 1));
        html += `<li>${inline(li[2])}</li>`;
        continue;
      }
      if (!line.trim()) continue;
      setDepth(0);
      const h = line.match(/^#{1,4} (.*)$/) || line.match(/^\*\*([^*]+)\*\*:?$/);
      html += h ? `<h4>${inline(h[1])}</h4>` : `<p>${inline(line.trim())}</p>`;
    }
    setDepth(0);
    return html;
  }
  window.notesHtml = notesHtml;

  function showWhatsNew(version, notes) {
    $("#whatsnew-title").textContent = `Что нового в Clipback ${version}`;
    $("#whatsnew-notes").innerHTML = notesHtml(notes);
    $("#whatsnew").classList.add("open");
  }
  $("#whatsnew-ok").onclick = () => $("#whatsnew").classList.remove("open");
  $("#whatsnew").addEventListener("pointerdown", (e) => e.target.id === "whatsnew" && $("#whatsnew").classList.remove("open"));
  if (MODE === "window" || MODE === "browser") {
    api.call("take_whats_new").then((w) => w && showWhatsNew(w.version, w.notes)).catch(() => {});
  }

  // ---------- обновления ----------
  // upd.state: idle | checking | none | available | loading | error
  // var: fillSettings может вызвать renderUpdate раньше, чем дойдёт до этой строки
  var upd = { state: "idle", info: null, error: "" };
  function renderUpdate() {
    if (!upd) return;
    const v = S.state ? S.state.version : "";
    const foot = $("#nav-foot");
    foot.textContent = `Clipback ${v}`;
    foot.classList.toggle("has-update", upd.state === "available");
    $("#btn-settings").classList.toggle("has-update", upd.state === "available");
    if (upd.state === "available") foot.textContent += ` · есть ${upd.info.version}`;
    $("#upd-title").textContent =
      upd.state === "available" ? `Доступна версия ${upd.info.version}` : upd.state === "loading" ? `Обновление до ${upd.info.version}` : `Версия ${v}`;
    const notes = {
      idle: "Проверка ещё не выполнялась",
      checking: "Проверяю…",
      none: "Установлена последняя версия",
      available: upd.info && upd.info.portable ? "Программа заменит себя и перезапустится" : "Откроется установщик, программа перезапустится",
      loading: "Загрузка обновления…",
      error: upd.error,
    };
    $("#upd-note").textContent = notes[upd.state];
    $("#upd-check").disabled = upd.state === "checking" || upd.state === "loading";
    $("#upd-manual").hidden = upd.state !== "error";
    $("#upd-install").hidden = !(upd.state === "available" || upd.state === "loading");
    $("#upd-install").disabled = upd.state === "loading";
    if (upd.state !== "loading") $("#upd-progress").hidden = true;
    const relNotes = (upd.state === "available" || upd.state === "loading") && upd.info && upd.info.notes;
    $("#upd-notes").hidden = !relNotes;
    if (relNotes && $("#upd-notes").dataset.v !== upd.info.version) {
      $("#upd-notes").innerHTML = notesHtml(upd.info.notes);
      $("#upd-notes").dataset.v = upd.info.version;
    }
  }
  async function checkUpdate() {
    upd.state = "checking";
    renderUpdate();
    try {
      upd.info = await api.call("check_update");
      upd.state = upd.info ? "available" : "none";
    } catch (e) {
      upd.state = "error";
      upd.error = String(e);
    }
    renderUpdate();
  }
  $("#upd-check").onclick = checkUpdate;
  $("#upd-manual").onclick = () => api.call("open_releases_page").catch(() => {});
  $("#btn-report").onclick = async () => {
    try {
      const path = await api.call("save_report");
      if (path) toast("Отчёт сохранён", "", "check", { label: "Показать в папке", run: () => call("reveal_report", { path }, "Не удалось открыть папку") });
    } catch (e) {
      toast("Не удалось сохранить отчёт", String(e), "error");
    }
  };
  $("#upd-install").onclick = async () => {
    upd.state = "loading";
    renderUpdate();
    $("#upd-progress").hidden = false;
    try {
      await api.call("install_update");
    } catch (e) {
      upd.state = "error";
      upd.error = String(e);
      renderUpdate();
    }
  };
  api.on("update-progress", (p) => {
    if (p.total) $("#upd-progress").firstElementChild.style.width = `${Math.round((p.done / p.total) * 100)}%`;
  });
  function updateFound(info) {
    if (!info || upd.state === "loading") return;
    upd.info = info;
    upd.state = "available";
    renderUpdate();
    // проверка идёт каждые 6 часов, а окно открывают заново: об одной версии — не чаще раза в сутки
    const told = (localStorageGet("clipback.updateTold") || "").split(" ");
    if (MODE !== "window" || winHidden || info.announced || (told[0] === info.version && Date.now() - told[1] < 864e5)) return;
    localStorageSet("clipback.updateTold", `${info.version} ${Date.now()}`);
    toast(`Доступна версия ${info.version}`, "", "info", { label: "Обновить", run: () => openSettings("app") });
  }
  api.on("update-available", updateFound);
  // окна могло не быть, когда нашлось обновление; старая оболочка такой команды не знает
  api.call("pending_update").then(updateFound).catch(() => {});
  $("#nav-foot").addEventListener("click", () => { if (upd.state === "available") openSettings("app"); });
  $("#set-monitor").addEventListener("change", (e) => saveSettings({ monitor: +e.target.value }));
  $("#set-height").addEventListener("change", (e) => saveSettings({ maxHeight: e.target.value ? +e.target.value : null }));
  $$("#set-fps .seg-btn").forEach((b) => b.addEventListener("click", () => saveSettings({ fps: +b.dataset.v })));
  $$("#set-quality .seg-btn").forEach((b) => b.addEventListener("click", () => saveSettings({ quality: b.dataset.v })));
  $("#set-custom-bitrate").addEventListener("input", (e) => {
    $("#set-custom-bitrate-val").textContent = `${e.target.value} Мбит/с`;
    $("#set-bitrate").textContent = `≈ ${e.target.value} Мбит/с — около ${perMinute(+e.target.value)} за минуту видео`;
  });
  $("#set-custom-bitrate").addEventListener("change", (e) => saveSettings({ customBitrate: +e.target.value }));

  // звук
  $$("#set-audio-mode .seg-btn").forEach((b) => b.addEventListener("click", () => saveSettings({ audioMode: b.dataset.v })));
  $("#set-system-audio").addEventListener("change", (e) => saveSettings({ systemAudio: e.target.checked }));
  $("#set-mic").addEventListener("change", (e) => saveSettings({ mic: e.target.checked }));
  $("#set-mic-device").addEventListener("change", (e) => {
    const m = (S.mics || []).find((x) => x.id === e.target.value);
    S.state.micState = null; // о новом микрофоне ядро скажет само
    saveSettings({ micDevice: e.target.value || null, micName: m ? m.name : null });
  });
  $("#set-mic-gain").addEventListener("input", (e) => ($("#set-mic-gain-val").textContent = `×${(e.target.value / 100).toFixed(2).replace(/\.?0+$/, "")}`));
  $("#set-mic-gain").addEventListener("change", (e) => saveSettings({ micGain: e.target.value / 100 }));

  function refreshMics() {
    api.call("mic_blocked").then((b) => { S.micBlocked = !!b; renderMicHint(); }).catch(() => {});
    return api.call("list_mics").then((list) => {
      S.mics = list;
      fillSettings();
      // имя нужно ядру, чтобы узнать микрофон под новым номером; в старых настройках его ещё нет
      const s = S.state.settings;
      const m = s.micName === null && list.find((x) => x.id === s.micDevice);
      if (m) saveSettings({ micName: m.name });
    }).catch(() => {});
  }

  /// Беда с микрофоном: выбранного нет и пишется другой (substitute) или не пишется никакой (missing).
  const micShort = (name) => name.replace(/^(?:Микрофон|Microphone) \((.+)\)$/, "$1"); // «Микрофон (fifine)» → «fifine»
  function micTrouble() {
    const m = S.state.micState;
    return m && m.state !== "ok" && S.state.settings.mic ? m : null;
  }
  let micTold = "";
  function tellMic() {
    if (!S.state.micState) return; // захват не идёт — что с микрофоном, неизвестно
    const m = micTrouble();
    const now = m ? `${m.state}|${m.name || ""}` : "";
    if (winHidden || now === micTold) return;
    const before = micTold;
    micTold = now;
    // когда голоса нет совсем, об этом говорит плашка — она не уходит сама
    if (m && m.state === "substitute") {
      toast("Микрофон не найден", m.name ? `Пишется «${micShort(m.name)}»` : "Пишется другой", "error", { label: "Выбрать", run: () => openSettings("audio") });
    } else if (!m && before) toast("Микрофон снова пишется", "", "check");
  }
  api.on("mic-state", (m) => {
    if (!S.state) return; // придёт вместе с состоянием
    S.state.micState = m;
    renderState();
    tellMic();
  });

  function currentMic() {
    const s = S.state && S.state.settings;
    const mics = S.mics || [];
    if (!s) return null;
    if (!s.micDevice) return mics.find((m) => m.isDefault) || null;
    // Windows могла дать микрофону новый номер и дописать к имени «2- » — узнаём его, как и ядро
    const now = S.state.micState;
    const plain = (n) => n.trim().replace(/^([^(]*\()\d+- /, "$1");
    return mics.find((m) => m.id === s.micDevice)
      || (now && now.state === "ok" && mics.find((m) => m.name === now.name))
      || (s.micName && mics.find((m) => plain(m.name) === plain(s.micName)))
      || null;
  }

  function renderMicHint() {
    const s = S.state.settings;
    const m = currentMic();
    let hint = "", tip = ""; // tip — что делать, подробно
    let warn = false;
    const trouble = micTrouble();
    const lost = S.micLost >= 3; // Windows слышит, а в запись идут нули
    let fix = false;
    if (!s.mic) hint = "";
    else if (S.micBlocked)
      (hint = "Windows не даёт доступ к микрофону, пишется тишина. Открыть параметры"),
        (tip = "Включите «Разрешить классическим приложениям доступ к микрофону»"),
        (warn = true), (fix = true);
    else if (!S.state.recording) hint = "Запись буфера выключена";
    else if (trouble && trouble.state === "missing") (hint = "Микрофон не отвечает, голос не пишется"), (warn = true);
    else if (trouble) (hint = `Пишется «${micShort(trouble.name || "другой микрофон")}»`), (tip = "Выбранный микрофон не найден"), (warn = true);
    else if (m && m.muted) (hint = "Микрофон выключен в Windows"), (tip = "Параметры → Звук → Ввод"), (warn = true);
    else if (lost)
      (hint = "В запись идёт тишина. Выберите микрофон заново"),
        (tip = "Windows микрофон слышит. Если выбор не поможет, проверьте шумоподавление: fifine Genie, NVIDIA Broadcast"),
        (warn = true);
    else if (m && m.volume < 0.5 && !s.micAgc)
      (hint = `Громкость микрофона в Windows всего ${Math.round(m.volume * 100)} %`), (tip = "Если вас тихо слышно, поднимите её или усиление ниже"), (warn = true);
    showHint($("#mic-hint"), hint);
    $("#mic-hint").title = tip;
    $("#mic-hint").classList.toggle("warn-text", warn && s.mic);
    $("#mic-hint").classList.toggle("link-text", fix && s.mic);
    $("#mic-hint").onclick = fix && s.mic ? () => api.call("open_mic_privacy").catch(() => {}) : null;
  }

  // индикатор уровня: опрашиваем, пока открыта вкладка «Звук»
  let meterTimer = null;
  function syncMeter() {
    const on = !winHidden && $("#settings").classList.contains("open") && $(".tab.active") && $(".tab.active").dataset.tab === "audio";
    if (on && !meterTimer) {
      meterTimer = setInterval(async () => {
        let levels = [];
        try {
          [S.mics, levels] = await Promise.all([api.call("list_mics"), api.call("audio_levels")]);
        } catch {
          return;
        }
        const m = currentMic();
        const s = S.state.settings;
        const live = s.mic && S.state.recording;
        const show = (el, peak) => {
          const db = peak > 0 ? 20 * Math.log10(peak) : -90;
          el.style.width = `${clamp(((db + 60) / 60) * 100, 0, 100)}%`;
          el.classList.toggle("hot", db > -3);
        };
        const win = m && live ? Math.min(1, m.peak * s.micGain) : 0;
        const recMic = (levels || []).find((l) => l.kind === "mic");
        const rec = recMic && live ? Math.min(1, recMic.peak) : 0;
        show($("#mic-meter"), win);
        show($("#mic-meter-rec"), rec);
        // расхождение копим, чтобы не мигать подсказкой от одного кадра
        if (live && win > 0.05 && recMic && recMic.zeroSecs > 1) S.micLost = (S.micLost || 0) + 1;
        else if (rec > 0) S.micLost = 0;
        renderMicHint();
      }, 120);
    } else if (!on && meterTimer) {
      clearInterval(meterTimer);
      meterTimer = null;
      $("#mic-meter").style.width = "0%";
    }
  }

  // дорожки приложений (расширенный режим)
  function refreshApps() {
    return api.call("list_audio_apps").then((a) => { S.apps = a; renderAppTracks(); }).catch(() => {});
  }

  function renderAppTracks() {
    const s = S.state && S.state.settings;
    if (!s) return;
    const box = $("#app-list");
    box.innerHTML = "";
    if (!s.appTracks.length) {
      const e = document.createElement("div");
      e.className = "muted small-note";
      e.textContent = "Пока нет — выберите приложение ниже. Оно должно быть запущено и хоть раз воспроизвести звук.";
      box.append(e);
    }
    s.appTracks.forEach((a, i) => {
      const row = document.createElement("div");
      row.className = "app-row";
      row.innerHTML = `<label class="switch sm"><input type="checkbox"><span></span></label><input class="app-name" maxlength="40"><span class="mono muted app-exe"></span><button class="icon-btn sm danger" title="Убрать дорожку"><svg viewBox="0 0 24 24"><path d="M6 6l12 12M18 6L6 18"/></svg></button>`;
      const [cb, name] = row.querySelectorAll("input");
      cb.checked = a.enabled;
      name.value = a.name;
      row.querySelector(".app-exe").textContent = a.exe;
      const update = (patch) => saveSettings({ appTracks: s.appTracks.map((x, k) => (k === i ? { ...x, ...patch } : x)) });
      cb.addEventListener("change", () => update({ enabled: cb.checked }));
      name.addEventListener("change", () => update({ name: name.value.trim() || a.exe.replace(/\.exe$/i, "") }));
      name.addEventListener("keydown", (e) => { e.stopPropagation(); if (e.key === "Enter") name.blur(); });
      row.querySelector("button").onclick = () => saveSettings({ appTracks: s.appTracks.filter((_, k) => k !== i) });
      box.append(row);
    });
    const sel = $("#add-app-select");
    const used = new Set(s.appTracks.map((a) => a.exe.toLowerCase()));
    const apps = (S.apps || []).filter((a) => !used.has(a.exe.toLowerCase()));
    sel.innerHTML = apps.length ? apps.map(() => "<option></option>").join("") : `<option value="">Нет приложений со звуком</option>`;
    apps.forEach((a, i) => {
      sel.options[i].value = a.exe;
      sel.options[i].textContent = `${a.name} (${a.exe})`;
    });
    $("#add-app-btn").disabled = !apps.length || s.appTracks.length >= 8;
  }

  $("#add-app-btn").onclick = () => {
    const exe = $("#add-app-select").value;
    const app = (S.apps || []).find((a) => a.exe === exe);
    if (!app) return;
    saveSettings({ appTracks: [...S.state.settings.appTracks, { name: app.name, exe: app.exe, enabled: true }] });
  };
  $("#refresh-apps").onclick = refreshApps;

  $("#set-outdir-open").onclick = () => call("open_clips_folder", {}, "Не удалось открыть папку");
  $("#set-fast-replay").onchange = (e) => saveSettings({ fastReplay: e.target.checked });
  $("#set-replay-stage-open").onclick = () => call("open_clips_folder", { staging: true }, "Не удалось открыть папку");
  $("#set-replay-stage-pick").onclick = () => pickSettingsFolder("replayStageDir");
  function pickOutDir() { return pickSettingsFolder("outDir"); }
  async function pickSettingsFolder(field) {
    const p = await call("pick_folder", {}, "Не удалось выбрать папку");
    if (p) await saveSettings({ [field]: p });
  }
  $("#set-outdir-pick").onclick = pickOutDir;
  $("#btn-quit").onclick = async () => {
    if (await confirmBox("Выйти из Clipback?", "Запись буфера остановится. Уже сохранённые клипы останутся.", "Выйти")) call("quit_app");
  };

  // назначение горячих клавиш
  let capturing = null;
  function keyName(e) {
    const c = e.code;
    if (/^Key[A-Z]$/.test(c)) return c.slice(3);
    if (/^Digit\d$/.test(c)) return c.slice(5);
    if (/^F\d{1,2}$/.test(c)) return c;
    if (["ControlLeft", "ControlRight", "AltLeft", "AltRight", "ShiftLeft", "ShiftRight", "MetaLeft", "MetaRight"].includes(c)) return null;
    return c; // Space, Backquote, Numpad1, Insert, PageUp…
  }
  function onCaptureKey(e) {
    e.preventDefault();
    // нажатие уходит только сюда: Esc не должен заодно закрыть настройки или оверлей
    e.stopImmediatePropagation();
    if (e.code === "Escape") return stopKeyCapture();
    const key = keyName(e);
    if (!key) return;
    const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super"].filter(Boolean);
    if (!mods.length && !/^F\d{1,2}$/.test(key)) {
      capturing.textContent = "Нужен Ctrl, Alt или Shift";
      return;
    }
    const combo = [...mods, key].join("+");
    const field = capturing.dataset.key;
    const s = S.state.settings;
    const clash = $$(".keybind").find((k) => k.dataset.key !== field && (s[k.dataset.key] || "").toLowerCase() === combo.toLowerCase());
    stopKeyCapture();
    if (clash) return toast("Сочетание уже занято", `${combo} — «${clash.closest(".opt").querySelector("b").textContent}»`, "error");
    saveSettings({ [field]: combo });
  }
  $("#save-short-off").onclick = () => saveSettings({ hotkeySaveShort: "" });
  function stopKeyCapture() {
    if (!capturing) return;
    capturing.classList.remove("listening");
    capturing = null;
    removeEventListener("keydown", onCaptureKey, true);
    fillSettings();
  }
  $$(".keybind").forEach((k) =>
    k.addEventListener("click", () => {
      stopKeyCapture();
      capturing = k;
      k.classList.add("listening");
      k.textContent = "Нажмите сочетание…";
      addEventListener("keydown", onCaptureKey, true);
    })
  );

  // ---------- клавиатура ----------
  // фокус в списке клипов идёт вместе с выбором (↑ ↓)
  function focusActiveClip() {
    if (!$("#clip-list").contains(document.activeElement)) return;
    const el = $("#clip-list .clip.active");
    if (el) el.focus({ preventScroll: true });
  }
  /// Клавиша нужна самому полю. После щелчка по переключателю или ползунку фокус остаётся на нём,
  /// но забирать у плеера все клавиши он не должен — только свои.
  function ownKey(e) {
    const f = e.target.closest && e.target.closest("input, textarea, select, [contenteditable=true]");
    if (!f) return false;
    if (f.type === "checkbox") return e.code === "Space";
    if (f.type === "range") return /^(Arrow|Page|Home|End)/.test(e.code);
    return true;
  }
  addEventListener("keydown", (e) => {
    if (MODE === "browser" && e.altKey && e.code === "KeyZ") {
      e.preventDefault();
      const open = document.body.classList.toggle("closed");
      document.documentElement.classList.toggle("overlay-open", !open);
      return;
    }
    if (document.body.classList.contains("closed")) return;
    if (ownKey(e)) return;
    if ($("#confirm").classList.contains("open")) {
      if (e.key === "Escape") closeConfirm(false);
      return;
    }
    if (mt.key(e)) return;
    if (e.key === "Escape") {
      if (work.dismiss()) return;
      if ($("#settings").classList.contains("open")) return closeSettings();
      if (S.picked.size) return pickClear();
      if (isFullView()) return setFullView(false);
      if (MODE === "overlay" || MODE === "browser") return call("hide_overlay_cmd");
      return;
    }
    if ($("#settings").classList.contains("open")) return;
    const fps = (S.clip && S.clip.fps) || 60;
    const list = visible();
    const idx = S.clip ? list.findIndex((c) => c.path === S.clip.path) : -1;
    switch (e.code) {
      case "Space": e.preventDefault(); setPlaying(!S.playing); break;
      case "KeyI": setIn(); break;
      case "KeyO": setOut(); break;
      case "ArrowLeft": e.preventDefault(); seek(S.t - (e.shiftKey ? 1 : 5), true); break;
      case "ArrowRight": e.preventDefault(); seek(S.t + (e.shiftKey ? 1 : 5), true); break;
      case "Comma": setPlaying(false); seek(S.t - 1 / fps, true); break;
      case "Period": setPlaying(false); seek(S.t + 1 / fps, true); break;
      case "Home": seek(S.inT); break;
      case "End": seek(S.outT); break;
      case "ArrowUp": e.preventDefault(); if (idx > 0) selectClip(list[idx - 1]); focusActiveClip(); break;
      case "ArrowDown": e.preventDefault(); if (idx >= 0 && idx < list.length - 1) selectClip(list[idx + 1]); focusActiveClip(); break;
      case "KeyM": trackAudio.setMuted(!trackAudio.muted()); renderVolume(); break;
      case "KeyF": setFullView(!isFullView()); break;
      case "KeyE": editShot(); break;
      case "F2": e.preventDefault(); title.click(); break;
      case "Delete": S.picked.size ? deleteClips(S.clips.filter((c) => S.picked.has(c.path))) : deleteClip(); break;
      case "KeyA":
        if (e.ctrlKey) {
          e.preventDefault();
          S.picked = new Set(visible().map((c) => c.path));
          renderClipList();
        }
        break;
      case "KeyC":
        if (e.ctrlKey && !e.repeat) { e.preventDefault(); copySelection(); }
        break;
      case "KeyS":
        if (e.ctrlKey) { e.preventDefault(); exportClip(); }
        else saveFrame();
        break;
    }
  });

  // ---------- демо-фон в браузере ----------
  const bg = $("#game-bg");
  const bgCtx = bg.getContext("2d");
  const bgClip = { hue: 28, seed: 42, markers: [] };
  function drawGameBg(now) {
    if (bg.width !== Math.round(innerWidth / 2)) { bg.width = Math.round(innerWidth / 2); bg.height = Math.round(innerHeight / 2); }
    if (document.body.classList.contains("closed") || Math.floor(now / 50) % 2 === 0) api.drawDemo(bgCtx, bg.width, bg.height, now / 1000, bgClip);
  }

  // ---------- события от ядра ----------
  api.on("state", (st) => { S.state = st; renderState(); });
  api.on("status", (x) => {
    if (!S.state) return;
    S.state.status = x.status;
    S.state.diskFree = x.diskFree;
    renderState(true);
  });
  const clipsChanged = () => {
    if (fileOps) clipsDirty = true;
    else loadClips().catch(() => {});
  };
  function winShown() {
    if (!winHidden) return;
    winHidden = false;
    renderState(true);
    syncMeter();
    if (upd.state === "available") updateFound(upd.info); // нашлось, пока окно было спрятано
    tellMic();
    if (clipsDirty) loadClips().catch(() => {}).finally(unparkMedia);
    else unparkMedia();
    resumeThumbs();
  }
  function winGone() {
    winHidden = true;
    setPlaying(false);
    syncMeter();
    // скрытая запись снова под «мылом»
    if (S.unveiled) {
      S.unveiled = null;
      renderVeil();
    }
    parkMedia();
    saveSession();
  }
  api.on("clips-changed", clipsChanged);
  api.on("main-shown", winShown);
  // Свёрнутое окно развернули — об этом говорит только фокус. Но фокус приходит и в окно,
  // созданное спрятанным, поэтому сначала спрашиваем у самого окна, видно ли его.
  async function checkShown() {
    if (!winHidden || MODE !== "window") return;
    const visible = await window.__TAURI__.window.getCurrentWindow().isVisible().catch(() => false);
    if (visible) winShown();
  }
  window.addEventListener("focus", checkShown);
  // Окно в трее закроется совсем, если ответить «нет». Границы и монтаж страница помнит сама,
  // а вот правки скриншота и начатое сохранение пропали бы.
  window.__CLIPBACK_BUSY__ = () => S.busy || upd.state === "loading" || $("#app").classList.contains("busy-work") || window.ImageEditor.dirty();
  api.on("clip-saved", (path) => {
    if (MODE === "browser") toast("Повтор сохранён", "", "replay");
    S.pendingSelect = path;
    S.pendingSeen = !winHidden;
    clipsChanged();
  });
  api.on("overlay-will-show", () => document.documentElement.classList.remove("overlay-open"));
  api.on("overlay-shown", () => {
    // видео не загрузилось, пока оверлей был спрятан, — сейчас окно видно, грузим заново
    if (video.error && S.clip && S.clip.kind === "video") {
      mediaRetries = 0;
      reloadMedia();
    }
    // два кадра: окно успевает показаться прозрачным, потом интерфейс плавно проявляется;
    // window_painted снимает «плащ» с окна — до первого кадра оно мелькало белым
    requestAnimationFrame(() => requestAnimationFrame(() => {
      document.documentElement.classList.add("overlay-open");
      api.call("window_painted").catch(() => {});
    }));
    winHidden = false;
    renderState(true);
    syncMeter();
    loadClips().catch(() => {}).finally(unparkMedia);
    resumeThumbs();
  });
  api.on("overlay-hide", () => {
    document.documentElement.classList.remove("overlay-open");
    setPlaying(false);
  });
  api.on("overlay-hidden", winGone);
  // главное окно закрыли в трей или свернули
  api.on("main-hidden", winGone);
  // щелчок мимо окна Clipback закрывает оверлей
  $("#backdrop").addEventListener("pointerdown", () => call("hide_overlay_cmd"));

  // ---------- старт ----------
  if (session) {
    S.filter = ["video", "shot"].includes(session.filter) ? session.filter : "all";
    S.game = session.game || null;
    S.favOnly = !!session.favOnly;
    $$("#clip-filter .seg-btn").forEach((x) => x.classList.toggle("active", x.dataset.f === S.filter));
  }
  (async () => {
    renderVolume();
    resizeCanvas();
    try {
      S.state = await api.call("get_state");
      renderState();
    } catch (e) {
      toast("Нет связи с ядром", String(e), "error");
    }
    await loadClips().catch(() => {});
    checkShown(); // страницу могли перезагрузить, когда окно уже открыто
    kickFrames();
  })();
}
