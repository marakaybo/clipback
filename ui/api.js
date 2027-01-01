// Связь интерфейса с ядром.
// В приложении (Tauri) — настоящие команды Rust; в обычном браузере — демо-данные,
// чтобы интерфейс можно было смотреть и проверять без сборки.

(function () {
  const T = window.__TAURI__;

  if (T) {
    window.api = {
      real: true,
      call: (cmd, args) => T.core.invoke(cmd, args),
      on: (event, fn) => T.event.listen(event, (e) => fn(e.payload)),
      fileUrl: (path) => T.core.convertFileSrc(path),
    };
    // ошибки интерфейса — в журнал программы
    const report = (msg) => T.core.invoke("frontend_log", { message: String(msg) }).catch(() => {});
    window.addEventListener("error", (e) => report(`${e.message} @ ${e.filename}:${e.lineno}`));
    window.addEventListener("unhandledrejection", (e) => report(`promise: ${e.reason && (e.reason.stack || e.reason)}`));
    return;
  }

  // ---------------- демо ----------------
  const listeners = {};
  const emit = (event, payload) => (listeners[event] || []).forEach((fn) => fn(payload));
  const rnd = () => Math.floor(Math.random() * 1e6);
  const now = Date.now();
  const H = 3600e3;

  let montageCancel = false;
  // демо долгой работы: ход 0…1 событиями, «Отмена» обрывает
  async function fakeWork(steps, ms) {
    montageCancel = false;
    for (let i = 1; i <= steps; i++) {
      await new Promise((r) => setTimeout(r, ms));
      if (montageCancel) throw "отменено";
      emit("export-progress", i / steps);
    }
  }
  let seq = 1;
  const mk = (name, ageMs, duration, hue, kind = "video", extra = {}) => ({
    path: `demo://${seq++}`,
    name,
    kind,
    size: kind === "video" ? Math.round(duration * 2.6e6) : 3.4e6,
    modified: now - ageMs,
    duration,
    width: 2560,
    height: 1440,
    fps: kind === "video" ? 60 : 0,
    broken: false,
    audioTracks: kind === "video" ? 4 : 0,
    audioNames: kind === "video" ? ["Всё вместе", "Звук системы", "Микрофон", "Discord"] : [],
    demo: true,
    hue,
    seed: rnd(),
    markers: [],
    ...extra,
  });

  const stamp = (ms) => {
    const d = new Date(ms);
    const p = (n) => String(n).padStart(2, "0");
    return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}-${p(d.getMinutes())}-${p(d.getSeconds())}`;
  };

  const clips = [
    mk(`Battlefield 6 ${stamp(now - 0.2 * H)}`, 0.2 * H, 300, 28, "video", { markers: [254] }),
    mk("Танк с двух выстрелов", 0.5 * H, 32, 28),
    mk(`Battlefield 6 ${stamp(now - 0.6 * H)}`, 0.6 * H, 300, 200),
    mk(`Minecraft 1.21.1 ${stamp(now - 2.5 * H)}`, 2.5 * H, 180, 110, "video", { hidden: true }),
    mk(`Minecraft 1.21.1 ${stamp(now - 26 * H)}`, 26 * H, 300, 140),
    mk(`Battlefield 6 ${stamp(now - 27 * H)}`, 27 * H, 0, 35, "shot"),
  ];

  const settings = {
    bufferMinutes: 5, fps: 60, quality: "medium", maxHeight: null, monitor: 0,
    fastReplay: false, replayStageDir: "C:\\Users\\you\\AppData\\Local\\io.github.clipback\\replay-stage",
    outDir: "C:\\Users\\you\\Videos\\Clipback",
    hotkeyOverlay: "Alt+Z", hotkeySave: "Alt+F10", hotkeySaveShort: "Alt+F8", hotkeyScreenshot: "Alt+F1", hotkeyRecord: "Alt+F9",
    systemAudio: true, mic: true, micDevice: null, micName: null, micGain: 1, audioMode: "advanced", customBitrate: 12,
    appTracks: [{ name: "Discord", exe: "Discord.exe", enabled: true }],
    recordOnStart: true, closeToTray: true, gameFolders: true, clipStart: "start", autostart: false, checkUpdates: true, screenshotFormat: "jpg", saveSound: true, recordIndicator: true, recordCursor: true, micAgc: true, confirmDelete: true, screenshotClipboard: true, autoClean: false, cleanMaxGb: 50, cleanMaxDays: 0,
  };
  const state = {
    recording: true, starting: false,
    capture: { encoder: "NVIDIA H.264 Encoder MFT", gpu: "NVIDIA GeForce RTX 5060 Ti", monitor: "DISPLAY1", width: 2560, height: 1440, fps: 60, audio: ["Всё вместе", "Звук системы", "Микрофон"], audioError: null },
    status: { bufferedSecs: 0, bufferBytes: 0, fps: 60, dropped: 0 },
    error: null, lastGame: "Battlefield 6", hotkeyErrors: [], settings, version: "0.1.0", portable: true,
    // ?blocked — показать плашку «игра не попадает в запись»
    captureBlocked: location.search.includes("blocked") ? { game: "Minecraft 26.1.2", exe: "javaw.exe", nvidia: true, driverOk: false } : null,
    // ?nodrive — диск с клипами отключён, ?lowdisk — мало места, ?lowmem — 8 ГБ памяти и буфер 20 мин
    folderProblem: location.search.includes("nodrive")
      ? "Диск G: не найден — клипы некуда сохранять (G:\\MEDIA+\\клипы ClipBack). Подключите диск или выберите другую папку. Буфер записи продолжает работать."
      : null,
    diskFree: location.search.includes("lowdisk") ? 1.2e9 : 412e9,
    peakRatio: 1.5,
    memTotal: location.search.includes("lowmem") ? 8 * 2 ** 30 : 32 * 2 ** 30,
  };
  // ?micsub — выбранного микрофона нет, пишется другой; ?micgone — не пишется никакой
  const micCase = /[?&]mic(sub|gone)/.exec(location.search);
  if (micCase) {
    Object.assign(settings, { micDevice: "mic-9", micName: "Микрофон (fifine Microphone)" });
    setTimeout(() => {
      state.micState = micCase[1] === "sub" ? { state: "substitute", name: "Микрофон (USB Audio)" } : { state: "missing", name: null };
      emit("mic-state", state.micState);
    }, 1200);
  }
  if (location.search.includes("nodrive")) settings.outDir = "G:\\MEDIA+\\клипы ClipBack";
  if (location.search.includes("lowmem")) settings.bufferMinutes = 20;
  const started = Date.now();
  setInterval(() => {
    if (!state.recording) return;
    const s = Math.min(settings.bufferMinutes * 60, (Date.now() - started) / 1000 + 200);
    state.status = { bufferedSecs: s, bufferBytes: s * 2.6e6, fps: 60, dropped: 0 };
    emit("status", { status: state.status, diskFree: state.diskFree });
  }, 2000);

  const find = (path) => clips.find((c) => c.path === path);

  // микшер оверлея: Discord сам возвращает себе 100 % каждые 6 с — замок это держит
  const mixer = {
    device: "Динамики (Logitech PRO X Gaming Headset)", master: 0.64, masterMuted: false,
    apps: [
      { key: "bf6.exe", name: "Battlefield™ 6", volume: 0.8, muted: false, active: true, locked: false },
      { key: "discord.exe", name: "Discord", volume: 0.35, muted: false, active: true, locked: true },
      { key: "spotify.exe", name: "Spotify", volume: 0.5, muted: true, active: false, locked: false },
      { key: "whatsapp.root.exe", name: "WhatsApp", volume: 0.6, muted: false, active: true, locked: false },
      { key: "flow.launcher.exe", name: "Flow Launcher", volume: 1, muted: false, active: false, locked: false },
      { key: "@system", name: "Системные звуки", volume: 1, muted: false, active: false, locked: false },
    ],
    outputs: [
      { id: "out1", name: "Динамики (Logitech PRO X Gaming Headset)", isDefault: true },
      { id: "out2", name: "Динамики (Realtek(R) Audio)", isDefault: false },
    ],
    mic: { name: "Микрофон (fifine Microphone)", volume: 0.27, muted: false },
    mics: [
      { id: "mic1", name: "Микрофон (fifine Microphone)", isDefault: true },
      { id: "mic2", name: "Микрофон (Logitech PRO X)", isDefault: false },
    ],
  };
  const app = (key) => mixer.apps.find((a) => a.key === key);
  // значки приложений (у Flow Launcher нет — общий значок)
  const appIcon = (bg, letter) => "data:image/svg+xml," + encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect width="32" height="32" rx="7" fill="${bg}"/>` +
    `<text x="16" y="22" font-family="Segoe UI,Arial" font-size="17" font-weight="700" fill="#fff" text-anchor="middle">${letter}</text></svg>`);
  const icons = { "bf6.exe": appIcon("#1b2733", "6"), "discord.exe": appIcon("#5865f2", "D"), "spotify.exe": appIcon("#1db954", "S"), "whatsapp.root.exe": appIcon("#25d366", "W") };
  setInterval(() => {
    const d = app("discord.exe");
    if (!d.locked) d.volume = 1;
  }, 6000);
  // нагрузка: плавное случайное блуждание
  const load = { cpu: 34, gpu: 88, vram: 7.1 * 1024 ** 3 };
  const walk = (v, lo, hi, step) => Math.min(hi, Math.max(lo, v + (Math.random() - 0.5) * step));
  const trashBin = {};
  let trashSeq = 0;

  function savedAudio(c, keep, mix) {
    const names = keep ? keep.map((i) => c.audioNames[i]) : c.audioNames || [];
    const audioNames = mix && names.length > 1 ? ["Всё вместе"] : names;
    return { audioNames, audioTracks: audioNames.length };
  }
  const handlers = {
    get_state: () => state,
    fix_capture_blocked: async () => {
      await new Promise((r) => setTimeout(r, 600));
      if (state.captureBlocked) state.captureBlocked.driverOk = true;
      emit("state", state);
    },
    save_edited_image: ({ path, replace }) => {
      const c = find(path);
      if (replace) { c.modified = Date.now(); return { ...c }; }
      const copy = { ...c, path: `demo://${seq++}`, name: `${c.name} — правка`, modified: Date.now() };
      clips.push(copy);
      emit("clips-changed");
      return copy;
    },
    toggle_record_cmd: () => {
      state.recordStarted = state.recordStarted ? null : Date.now();
      emit("state", state);
    },
    check_update: () => new Promise((r, j) => setTimeout(() => location.search.includes("updfail") ? j("не удалось проверить обновления: нет связи с GitHub — проверьте интернет") : r({ version: "0.4.0", notes: "**Новое**\n- **Перетаскивание** клипа в Discord\n- Сжатие под лимит `Discord`\n  - 10, 20, 50 или 500 МБ\n\n**Исправлено**\n- Папка открывается поверх оверлея", portable: true }), 600)),
    take_whats_new: () => null,
    copy_image: () => {},
    mic_blocked: () => false,
    open_mic_privacy: () => {},
    delete_clips: ({ paths }) => {
      const gone = clips.filter((c) => paths.includes(c.path));
      const bytes = gone.reduce((a, c) => a + c.size, 0);
      for (const c of gone) clips.splice(clips.indexOf(c), 1);
      trashBin[++trashSeq] = gone;
      emit("clips-changed");
      return { batch: trashSeq, count: gone.length, bytes, errors: [] };
    },
    undo_delete: ({ batch }) => {
      const back = trashBin[batch] || [];
      delete trashBin[batch];
      clips.push(...back);
      emit("clips-changed");
      return back.map((c) => c.path);
    },
    audio_levels: () => [{ kind: "system", peak: Math.random() * 0.4, zeroSecs: 0, runningSecs: 100 }, { kind: "mic", peak: Math.random() * 0.25, zeroSecs: 0, runningSecs: 100 }],
    set_favorite: ({ path, on }) => { find(path).favorite = on; },
    set_hidden: ({ path, on }) => { find(path).hidden = on; },
    clean_preview: ({ maxGb }) => ({ count: maxGb && maxGb < 5 ? 3 : 0, bytes: 2.1e9 }),
    open_releases_page: () => { window.open("https://github.com/marakaybo/clipback/releases/latest", "_blank"); },
    save_report: () => new Promise((r) => setTimeout(() => r("C:\Users\Player\Desktop\clipback-report-2026-10-18_12-00-00.zip"), 500)),
    reveal_report: () => {},
    // ?newver — обновление нашлось, пока окна не было
    pending_update: () => (location.search.includes("newver") ? { version: "0.4.0", notes: "- Перетаскивание клипа в Discord", portable: true } : null),
    install_update: () => new Promise((r) => {
      let done = 0;
      const t = setInterval(() => {
        done += 1.5e6;
        emit("update-progress", { done: Math.min(done, 11e6), total: 11e6 });
        if (done >= 11e6) { clearInterval(t); r(); }
      }, 120);
    }),
    list_clips: () => clips.slice().sort((a, b) => b.modified - a.modified),
    list_monitors: () => [{ index: 0, name: "DISPLAY1", width: 2560, height: 1440 }],
    list_mics: () => [
      { id: "mic-1", name: "Микрофон (USB Audio)", isDefault: true, muted: false, volume: 0.27, peak: Math.random() * 0.3 },
      { id: "mic-2", name: "Микрофон (Realtek)", isDefault: false, muted: false, volume: 1, peak: 0 },
    ],
    list_audio_apps: () => [{ exe: "Discord.exe", name: "Discord" }, { exe: "bf6.exe", name: "Battlefield 6" }, { exe: "Spotify.exe", name: "Spotify" }],
    set_recording: ({ on }) => { state.recording = on; if (!on) state.status = state.micState = null; emit("state", state); },
    save_replay_cmd: () => {
      if (!state.recording) return;
      const c = mk(`${state.lastGame} ${stamp(Date.now())}`, 0, settings.bufferMinutes * 60, Math.random() * 300);
      c.modified = Date.now();
      clips.push(c);
      emit("clips-changed");
      emit("clip-saved", c.path);
    },
    screenshot: () => {
      const c = mk(`${state.lastGame} ${stamp(Date.now())}`, 0, 0, 30, "shot");
      clips.push(c);
      emit("clips-changed");
      return c;
    },
    trim_clip: async ({ path, start, end, replace, audioKeep, quality, mixdown }) => {
      // без перекодирования быстро, с ним — дольше
      await (quality && quality !== "original" ? fakeWork(40, 100) : fakeWork(12, 60));
      const c = find(path);
      if (!c) throw "файл не найден";
      const audio = savedAudio(c, audioKeep, mixdown || quality?.startsWith("discord:"));
      const s = Math.floor(start);
      const markers = c.markers.filter((m) => m >= s && m <= end).map((m) => m - s);
      if (replace) {
        Object.assign(c, { duration: end - s, size: Math.round((end - s) * 2.6e6), markers, modified: Date.now(), ...audio });
        emit("clips-changed");
        return { clip: c, start: s, end };
      }
      const n = mk(`${c.name} (отрезок)`, 0, end - s, c.hue, "video", { seed: c.seed, markers, ...audio });
      clips.push(n);
      emit("clips-changed");
      return { clip: n, start: s, end };
    },
    // монтаж: куски подряд одним файлом; «Отмена» обрывает сохранение
    montage_clip: async ({ path, pieces, audioKeep, quality, mixdown }) => {
      await fakeWork(30, 120);
      const c = find(path);
      if (!c) throw "файл не найден";
      const dur = pieces.reduce((a, [s, e]) => a + (e - s), 0);
      const n = mk(`${c.name} (монтаж)`, 0, dur, c.hue, "video", { seed: c.seed, markers: [], ...savedAudio(c, audioKeep, mixdown || quality?.startsWith("discord:")) });
      clips.push(n);
      emit("clips-changed");
      return { clip: n, duration: dur, pieces: pieces.length };
    },
    cancel_montage: () => { montageCancel = true; },
    cancel_export: () => { montageCancel = true; },
    // копия с одной дорожкой: в буфер обмена, для перетаскивания и рядом с оригиналом
    copy_clip: async ({ path }) => {
      if (find(path).audioTracks > 1) await fakeWork(10, 60);
    },
    // то же для выделенного: куски одним файлом
    copy_trim: async ({ path, quality }) => {
      await fakeWork(quality && quality !== "original" ? 40 : 10, 60);
      return `${path}#share`;
    },
    share_trim: async ({ path, quality }) => {
      await fakeWork(quality && quality !== "original" ? 40 : 10, 60);
      return `${path}#share`;
    },
    share_copy: async ({ path }) => {
      await fakeWork(10, 60);
      return path;
    },
    one_track_clips: async ({ paths, audioKeep }) => {
      await fakeWork(25 * paths.length, 70);
      const out = paths.map((p) => {
        const c = find(p);
        const n = mk(`${c.name} (одна дорожка)`, 0, c.duration, c.hue, "video", { seed: c.seed, markers: c.markers, ...savedAudio(c, paths.length === 1 ? audioKeep : null, true) });
        n.size = Math.round(c.size * 0.97);
        clips.push(n);
        return n;
      });
      emit("clips-changed");
      return out;
    },
    rename_clip: ({ path, name }) => {
      const c = find(path);
      if (clips.some((x) => x !== c && x.name === name)) throw "файл с таким именем уже есть";
      c.name = name;
      emit("clips-changed");
      return c;
    },
    delete_clip: ({ path }) => { clips.splice(clips.indexOf(find(path)), 1); emit("clips-changed"); },
    save_frame: ({ label }) => {
      const c = mk(`${label || "Кадр"} ${stamp(Date.now())}`, 0, 0, 30, "shot");
      clips.push(c);
      emit("clips-changed");
      return c;
    },
    mixer_state: () => JSON.parse(JSON.stringify(mixer)),
    mixer_icon: ({ key }) => icons[key] || null,
    set_app_volume: ({ key, volume }) => { app(key).volume = volume; },
    set_app_mute: ({ key, muted }) => { app(key).muted = muted; },
    set_volume_lock: ({ key, volume, on }) => { Object.assign(app(key), { locked: on, volume }); },
    set_master_volume: ({ volume }) => { mixer.master = volume; },
    set_master_mute: ({ muted }) => { mixer.masterMuted = muted; },
    set_default_device: ({ id }) => {
      for (const list of [mixer.outputs, mixer.mics]) {
        const d = list.find((x) => x.id === id);
        if (!d) continue;
        list.forEach((x) => (x.isDefault = x === d));
        if (list === mixer.outputs) mixer.device = d.name;
        else mixer.mic.name = d.name;
      }
    },
    set_mic_volume: ({ volume }) => { mixer.mic.volume = volume; },
    set_mic_mute: ({ muted }) => { mixer.mic.muted = muted; },
    system_load: () => {
      load.cpu = walk(load.cpu, 8, 95, 14);
      load.gpu = walk(load.gpu, 40, 99, 12);
      load.vram = walk(load.vram, 5.5 * 1024 ** 3, 9 * 1024 ** 3, 0.3 * 1024 ** 3);
      // как в приложении: история за последние 2 минуты
      (load.hc = load.hc || []).push(load.cpu);
      (load.hg = load.hg || []).push(load.gpu);
      if (load.hc.length > 120) (load.hc.shift(), load.hg.shift());
      return { cpuHistory: load.hc, gpuHistory: load.hg, cpu: load.cpu, gpu: load.gpu, vramUsed: load.vram, vramTotal: 15.7 * 1024 ** 3, ramUsed: 16.3 * 1024 ** 3, ramTotal: 31.8 * 1024 ** 3, gpuName: "NVIDIA GeForce RTX 5060 Ti", gpuTemp: Math.round(60 + load.gpu / 12) };
    },
    set_settings: ({ settings: s }) => {
      if (s.outDir && s.outDir !== settings.outDir) state.folderProblem = null;
      Object.assign(settings, s);
      emit("state", state);
      return settings;
    },
    pick_folder: () => (state.folderProblem ? "D:\\Клипы" : null),
    hide_overlay_cmd: () => { document.body.classList.add("closed"); document.documentElement.classList.remove("overlay-open"); },
    show_main_cmd: () => {}, window_painted: () => {},
    reveal_clip: () => {}, open_clips_folder: () => {}, frontend_log: () => {}, quit_app: () => {},
  };

  window.api = {
    real: false,
    call: async (cmd, args = {}) => {
      const h = handlers[cmd];
      if (!h) throw `нет команды ${cmd}`;
      await new Promise((r) => setTimeout(r, 30));
      return h(args);
    },
    on: async (event, fn) => { (listeners[event] = listeners[event] || []).push(fn); },
    fileUrl: () => "",
    emit,
  };

  // ---------- нарисованная «игра» для демо ----------
  function lcg(seed) {
    let s = seed >>> 0;
    return () => ((s = (s * 1664525 + 1013904223) >>> 0) / 4294967296);
  }

  window.api.drawDemo = function (ctx, w, h, t, clip, hud = true) {
    const hue = clip.hue;
    const sky = ctx.createLinearGradient(0, 0, 0, h);
    sky.addColorStop(0, `hsl(${hue + 180}, 30%, ${18 + 6 * Math.sin(t / 40)}%)`);
    sky.addColorStop(1, `hsl(${hue}, 35%, 42%)`);
    ctx.fillStyle = sky;
    ctx.fillRect(0, 0, w, h);
    ctx.fillStyle = `hsl(${hue + 160}, 18%, 22%)`;
    ctx.beginPath();
    ctx.moveTo(0, h);
    for (let x = 0; x <= w; x += w / 24) {
      ctx.lineTo(x, h * 0.55 + Math.sin((x / w) * 7 + clip.seed + t * 0.02) * h * 0.06 + Math.sin((x / w) * 17 + clip.seed) * h * 0.03);
    }
    ctx.lineTo(w, h);
    ctx.fill();
    ctx.fillStyle = `hsl(${hue}, 25%, 16%)`;
    ctx.fillRect(0, h * 0.72, w, h * 0.28);
    const pan = (t * 18) % (w * 2);
    const r = lcg(clip.seed);
    for (let i = 0; i < 9; i++) {
      const bw = w * (0.05 + r() * 0.08), bh = h * (0.1 + r() * 0.25);
      const bx = ((r() * w * 2 - pan) % (w * 2) + w * 2) % (w * 2) - w * 0.3;
      ctx.fillStyle = `hsl(${hue + 190}, 10%, ${10 + r() * 10}%)`;
      ctx.fillRect(bx, h * 0.72 - bh, bw, bh);
    }
    if (Math.sin(t * 1.7 + clip.seed) > 0.6) {
      ctx.strokeStyle = "rgba(255,220,140,.85)";
      ctx.lineWidth = Math.max(1, w / 500);
      for (let i = 0; i < 3; i++) {
        const y = h * (0.35 + 0.1 * Math.sin(t * 3 + i));
        const x = ((t * 400 + i * 120) % (w * 1.2)) - w * 0.1;
        ctx.beginPath(); ctx.moveTo(x, y); ctx.lineTo(x + w * 0.06, y - h * 0.01); ctx.stroke();
      }
    }
    const m = (clip.markers || []).find((m) => Math.abs(m - t) < 1.2);
    if (m !== undefined) {
      const k = 1 - Math.abs(m - t) / 1.2;
      const g = ctx.createRadialGradient(w * 0.6, h * 0.55, 0, w * 0.6, h * 0.55, w * 0.25 * k + 1);
      g.addColorStop(0, `rgba(255,200,120,${0.9 * k})`);
      g.addColorStop(1, "rgba(255,120,40,0)");
      ctx.fillStyle = g;
      ctx.fillRect(0, 0, w, h);
    }
    if (!hud) return;
    const u = w / 100;
    ctx.strokeStyle = "rgba(255,255,255,.85)";
    ctx.lineWidth = Math.max(1, u * 0.15);
    ctx.beginPath();
    ctx.moveTo(w / 2 - u * 1.4, h / 2); ctx.lineTo(w / 2 - u * 0.5, h / 2);
    ctx.moveTo(w / 2 + u * 0.5, h / 2); ctx.lineTo(w / 2 + u * 1.4, h / 2);
    ctx.moveTo(w / 2, h / 2 - u * 1.4); ctx.lineTo(w / 2, h / 2 - u * 0.5);
    ctx.moveTo(w / 2, h / 2 + u * 0.5); ctx.lineTo(w / 2, h / 2 + u * 1.4);
    ctx.stroke();
  };
})();
