//! Рекордер: поток захвата + кодирования, кольцевой буфер и сохранение клипов.
//! Наружу — только команды (`Command`) и события (`Event`), чтобы потом
//! подключить интерфейс (Tauri) без изменений в ядре.

use crate::capture::{texture_desc, Duplicator, Frame};
use crate::convert::{create_frame_texture, Converter};
use crate::encoder::{frame_pts, Encoder, EncoderSettings};
use crate::freeze_watch::FreezeWatch;
use crate::gpu::{self, Gpu};
use crate::audio_watch::AudioWatch;
use crate::audio::{MicLink, MicState};
use crate::mixer::{self, AudioConfig};
use crate::live::{LiveRec, Msg};
use crate::redraw::{Redraw, Source};
use crate::ring::Ring;
use std::sync::Arc;
use anyhow::{Context, Result};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct3D11::{ID3D11RenderTargetView, ID3D11Texture2D, ID3D11VideoProcessorInputView, ID3D11VideoProcessorOutputView};
use windows::Win32::Media::MediaFoundation::{MFShutdown, MFStartup, MFSTARTUP_FULL, MF_VERSION};
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

#[derive(Clone, Debug)]
pub struct Config {
    pub monitor: usize,
    pub fps: u32,
    /// Мбит/с
    pub bitrate_mbps: u32,
    pub buffer_secs: u32,
    pub out_dir: PathBuf,
    /// Уменьшить картинку, если она выше этого значения (например, 1080).
    pub max_height: Option<u32>,
    pub audio: AudioConfig,
    /// Имя выбранного микрофона (`audio.mic_device`) — по нему он найдётся, если его id пропал.
    pub mic_name: Option<String>,
    /// Рисовать курсор мыши в записи.
    pub cursor: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            monitor: 0,
            fps: 60,
            bitrate_mbps: 20,
            buffer_secs: 300,
            out_dir: crate::util::videos_dir().join("Clipback"),
            max_height: None,
            audio: AudioConfig::default(),
            mic_name: None,
            cursor: true,
        }
    }
}

/// Проверка места и папки перед сохранением. Работает в потоке сохранения, когда повтор уже
/// взят из буфера: спящий диск не сдвинет конец клипа и не задержит окна программы.
/// Возвращает папку; ошибка приходит в `Event::SaveFailed`, повтор остаётся в буфере.
pub type Prepare = Box<dyn FnOnce() -> anyhow::Result<PathBuf> + Send>;

pub enum Command {
    /// Сохранить последние `seconds` секунд (None — весь буфер).
    /// `label` — начало имени файла (обычно название игры).
    /// `dir` — куда сохранить (None — папка клипов из настроек); `prepare` важнее.
    Save { seconds: Option<u32>, label: Option<String>, dir: Option<PathBuf>, prepare: Option<Prepare> },
    /// То же, но сначала на быстрый диск: `Event::Saved` придёт с `staged`.
    StageReplay { seconds: Option<u32>, label: Option<String>, prepare: Prepare },
    SetBufferLength(u32),
    /// Усиление микрофона и автоусиление — сразу, без перезапуска: буфер остаётся.
    SetMicGain { gain: f32, agc: bool },
    /// PNG текущего кадра экрана.
    Screenshot { reply: Sender<Result<crate::shot::RawImage, String>> },
    /// Начать полноценную запись в файл (с последнего ключевого кадра буфера).
    StartRecord { label: Option<String>, dir: Option<PathBuf> },
    StopRecord,
    Stop,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Event {
    #[serde(rename_all = "camelCase")]
    Started { encoder: String, gpu: String, monitor: String, width: u32, height: u32, fps: u32, audio: Vec<String>, audio_error: Option<String> },
    #[serde(rename_all = "camelCase")]
    Status { buffered_secs: f64, buffer_bytes: usize, fps: f64, dropped: u64 },
    #[serde(rename_all = "camelCase")]
    Saved { path: PathBuf, seconds: f64, bytes: u64, staged: bool },
    SaveFailed { message: String },
    RecordStarted { path: PathBuf },
    #[serde(rename_all = "camelCase")]
    Recorded { path: PathBuf, seconds: f64, bytes: u64 },
    RecordFailed { message: String },
    /// Игра на весь экран не попадает в захват (см. `Duplicator::keeps_losing`):
    /// в запись идёт кадр раз в несколько секунд. Исправляется настройкой игры или драйвера.
    CaptureBlocked { game: String, exe: Option<String> },
    /// Кадры экрана снова идут.
    CaptureOk,
    /// Сменилось состояние микрофона (приходит и первый раз — после запуска записи).
    /// `name` — микрофон, который пишется.
    MicState { state: MicState, name: Option<String> },
    Error { message: String },
}

pub struct Recorder {
    tx: Sender<Command>,
    pub events: Receiver<Event>,
    thread: Option<JoinHandle<()>>,
}

impl Recorder {
    /// Запустить захват. Возвращается, когда всё готово (или с ошибкой).
    pub fn start(cfg: Config) -> Result<(Self, Event)> {
        let (tx, rx) = mpsc::channel();
        let (etx, erx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("clipback-capture".into())
            .spawn(move || {
                let etx2 = etx.clone();
                if let Err(e) = run(cfg, rx, etx) {
                    let _ = etx2.send(Event::Error { message: format!("{e:#}") });
                }
            })?;
        let first = erx.recv().context("поток захвата завершился")?;
        if let Event::Error { message } = &first {
            anyhow::bail!("{message}");
        }
        Ok((Self { tx, events: erx, thread: Some(thread) }, first))
    }

    pub fn sender(&self) -> Sender<Command> {
        self.tx.clone()
    }

    pub fn save(&self, seconds: Option<u32>, label: Option<String>) {
        let _ = self.tx.send(Command::Save { seconds, label, dir: None, prepare: None });
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Всё, что зависит от размера захватываемой картинки.
struct Pipeline {
    /// Чистая копия экрана (из неё же — скриншоты).
    frame: ID3D11Texture2D,
    frame_in: ID3D11VideoProcessorInputView,
    /// Копия экрана с курсором — её и кодируем, пока курсор виден.
    composed: Option<Composed>,
    conv: Converter,
    pool: Vec<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)>,
    /// Последняя картинка, переведённая в NV12 (номер в `pool`).
    last: usize,
    redraw: Redraw,
}

struct Composed {
    tex: ID3D11Texture2D,
    target: ID3D11RenderTargetView,
    input: ID3D11VideoProcessorInputView,
}

const POOL: usize = 8;

fn build_pipeline(g: &Gpu, in_w: u32, in_h: u32, out_w: u32, out_h: u32, fps: u32, cursor: bool) -> Result<Pipeline> {
    let conv = Converter::new(&g.device, &g.context, in_w, in_h, out_w, out_h, fps)?;
    let frame = create_frame_texture(&g.device, in_w, in_h)?;
    let composed = if cursor {
        let tex = create_frame_texture(&g.device, in_w, in_h)?;
        let mut rtv = None;
        unsafe { g.device.CreateRenderTargetView(&tex, None, Some(&mut rtv))? };
        Some(Composed { target: rtv.context("вид кадра для курсора")?, input: conv.input(&tex)?, tex })
    } else {
        None
    };
    let pool = (0..POOL).map(|_| conv.make_target(&g.device)).collect::<Result<_>>()?;
    Ok(Pipeline { frame_in: conv.input(&frame)?, frame, composed, conv, pool, last: 0, redraw: Redraw::new() })
}

fn output_size(w: u32, h: u32, max_h: Option<u32>) -> (u32, u32) {
    let (w, h) = match max_h {
        Some(m) if h > m => ((w as u64 * m as u64 / h as u64) as u32, m),
        _ => (w, h),
    };
    (w & !1, h & !1) // кодировщику нужны чётные размеры
}

fn run(cfg: Config, rx: Receiver<Command>, events: Sender<Event>) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        // точные таймеры Windows (по умолчанию шаг ~15 мс)
        timeBeginPeriod(1);
    }
    let r = capture_loop(&cfg, &rx, &events);
    unsafe {
        timeEndPeriod(1);
        let _ = MFShutdown();
        CoUninitialize();
    }
    r
}

/// Last frame boundary at or before this time. Inverts frame_pts even at a
/// fractional boundary truncated to 100 ns.
fn frame_slot(elapsed: i64, fps: u32) -> i64 {
    (((i128::from(elapsed.max(0)) + 1) * i128::from(fps) - 1) / 10_000_000) as i64
}

/// Keep the existing half-second catch-up window. Only a larger stall causes
/// a jump. A fresh desktop image from after that stall cannot fill the gap.
fn after_stall(scheduled: i64, current: i64, fps: u32) -> bool {
    current - (scheduled + 1) > i64::from(fps) / 2
}

fn picture_slot(scheduled: i64, presented: i64, fps: u32) -> i64 {
    if after_stall(scheduled, presented, fps) { presented } else { scheduled }
}

fn capture_loop(cfg: &Config, rx: &Receiver<Command>, events: &Sender<Event>) -> Result<()> {
    let g = gpu::open(cfg.monitor)?;
    let mut dup = Duplicator::new(&g.device, &g.output)?;
    let (in_w, in_h) = dup.size().unwrap_or((g.width, g.height));
    let (out_w, out_h) = output_size(in_w, in_h, cfg.max_height);
    let fps = cfg.fps.clamp(10, 240);

    // курсор рисуется на видеокарте; если шейдер не собрался — пишем без курсора
    let mut painter = if cfg.cursor {
        match crate::cursor::CursorPainter::new(&g.device) {
            Ok(p) => Some(p),
            Err(e) => {
                crate::util::log(format!("курсор не будет записываться: {e:#}"));
                None
            }
        }
    } else {
        None
    };
    let mut pipe = build_pipeline(&g, in_w, in_h, out_w, out_h, fps, painter.is_some())?;
    let mut enc = Encoder::new(
        &g.device,
        &EncoderSettings { width: out_w, height: out_h, fps, bitrate: cfg.bitrate_mbps.clamp(1, 200) * 1_000_000 },
    )?;
    let mut ring = Ring::new(cfg.buffer_secs);

    // One QPC epoch for WASAPI packets, DXGI presents and output deadlines.
    let t0 = crate::audio::qpc_now();
    let (atx, arx) = mpsc::channel();
    // состояние микрофона ждёт в своём канале, пока не ушло `Started`: звук запускается раньше,
    // а `Recorder::start` считает ответом первое же событие
    let (mic_tx, mic_rx) = mpsc::channel();
    let mic = MicLink { name: cfg.mic_name.clone(), notify: Some(mic_events(mic_tx)) };
    let mut audio_cfg = cfg.audio.clone();
    let (mut hub, audio_error) = match mixer::start(&audio_cfg, mic.clone(), t0, atx.clone()) {
        Ok(h) => (h, None),
        Err(e) => (None, Some(format!("{e:#}"))),
    };
    let mut audio_watch = AudioWatch::new();
    let tracks = hub.as_ref().map(|h| h.tracks.clone()).unwrap_or_default();
    let track_list = tracks.clone();
    ring.set_audio_tracks(tracks.len());
    // кадр тишины для пропусков в звуке
    let silence: Arc<Vec<u8>> = Arc::new(if tracks.is_empty() { Vec::new() } else { crate::aac::silent_frame().unwrap_or_default() });

    let _ = events.send(Event::Started {
        encoder: enc.name.clone(),
        gpu: g.adapter_name.clone(),
        monitor: g.monitor_name.clone(),
        width: out_w,
        height: out_h,
        fps,
        audio: tracks,
        audio_error,
    });

    // Сторож захвата: Desktop Duplication иногда «замирает» (полноэкранная игра, смена режима
    // экрана) — ошибок нет, а новых кадров тоже нет, и в повтор шла одна и та же картинка.
    // Если экран давно не обновлялся, а на мониторе игра во весь экран, — перезапускаем захват
    // (когда именно — см. `FreezeWatch`).
    // Раз в 10 минут проверяем, что происходило с захватом; сводка в журнал — по `LogPace`.
    let mon_rect = unsafe { g.output.GetDesc() }.map(|d| d.DesktopCoordinates).unwrap_or_default();
    let mut freeze = FreezeWatch::new(Instant::now());
    let mut last_watch = Instant::now();
    let mut stale_note: Option<Instant> = None; // когда писали «экран не обновляется»
    let mut stale_logged = false;
    // игра, которая сейчас не попадает в захват (о ней уже сообщили)
    let mut blocked: Option<String> = None;
    let mut health = Health::new();
    let mut health_checked = Instant::now();
    let mut health_pace = crate::util::LogPace::default();

    let frame_ns = 1_000_000_000u64 / fps as u64;
    let mut idx = 0i64;
    let mut image_slot = 0;
    let mut have_frame = false;
    let (mut encoded, mut dropped) = (0u64, 0u64);
    let mut last_status = Instant::now();
    let mut encoded_at_status = 0u64;
    // CLIPBACK_DEBUG=1 — каждые 2 с писать в журнал, на что уходит время захвата
    let debug = std::env::var_os("CLIPBACK_DEBUG").is_some();
    let mut dbg = Dbg::default();
    // кадр экрана в этом интервале уже скопирован
    let mut copied = false;
    // полноценная запись; дописывающиеся файлы ждём при выходе
    // (объявлены в таком порядке, чтобы при выходе сначала закрылась текущая запись)
    let mut finishing = Finishing::default();
    let mut live: Option<LiveRec> = None;
    let mut file_names = crate::util::FileNames::default();

    loop {
        while let Ok(e) = mic_rx.try_recv() {
            let _ = events.send(e);
        }
        // команды
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                Command::Stop => {
                    if let Some(l) = live.take() {
                        drop(l); // ждём, пока файл допишется
                    }
                    return Ok(());
                }
                Command::StartRecord { label, dir } => {
                    if live.is_none() {
                        let base = file_names.next(label.as_deref().unwrap_or("Запись"));
                        let dir = dir.unwrap_or_else(|| cfg.out_dir.clone());
                        let _ = std::fs::create_dir_all(&dir);
                        let path = crate::util::unique_path(&dir, &base, "mp4");
                        let snap = ring.since_last_key();
                        let ev = events.clone();
                        let done: crate::live::Done = Box::new(move |r| {
                            let _ = match r {
                                Ok((path, seconds, bytes)) => ev.send(Event::Recorded { path, seconds, bytes }),
                                Err(e) => ev.send(Event::RecordFailed { message: format!("{e:#}") }),
                            };
                        });
                        let l = LiveRec::start(path.clone(), track_list.clone(), silence.clone(), out_w, out_h, (snap.video, snap.audio), done);
                        live = Some(l);
                        let _ = events.send(Event::RecordStarted { path });
                    }
                }
                Command::StopRecord => {
                    if let Some(t) = live.take().and_then(|l| l.stop()) {
                        finishing.0.push(t);
                    }
                }
                Command::SetBufferLength(s) => ring.set_length(s),
                Command::SetMicGain { gain, agc } => {
                    // и в настройки: с ними звук перезапустится, если его поток упадёт
                    audio_cfg.mic_gain = gain;
                    audio_cfg.mic_agc = agc;
                    if let Some(h) = &hub {
                        h.set_mic_gain(gain, agc);
                    }
                }
                Command::Screenshot { reply } => {
                    let r = if have_frame {
                        crate::shot::grab(&g, &pipe.frame).map_err(|e| format!("{e:#}"))
                    } else {
                        Err("экран ещё не захвачен".into())
                    };
                    let _ = reply.send(r);
                }
                save @ (Command::Save { .. } | Command::StageReplay { .. }) => {
                    let (seconds, label, dir, prepare, staged) = match save {
                        Command::Save { seconds, label, dir, prepare } => (seconds, label, dir, prepare, false),
                        Command::StageReplay { seconds, label, prepare } => (seconds, label, None, Some(prepare), true),
                        _ => unreachable!(),
                    };
                    let snap = ring.snapshot_all(seconds);
                    let silence = silence.clone();
                    let names = track_list.clone();
                    let base = file_names.next(label.as_deref().unwrap_or("Clipback"));
                    let dir = dir.unwrap_or_else(|| cfg.out_dir.clone());
                    let frame_secs = 1.0 / fps as f64;
                    let ev = events.clone();
                    // запись идёт в отдельном потоке — захват не прерывается; при остановке
                    // (выход из программы) поток дожидаемся, иначе клип остался бы `.part`
                    finishing.0.retain(|t| !t.is_finished());
                    let failed = events.clone();
                    let t = std::thread::Builder::new().name("clipback-save".into()).spawn(move || {
                        lower_priority();
                        let dir = match prepare {
                            Some(prepare) => match prepare() {
                                Ok(dir) => dir,
                                Err(e) => {
                                    let _ = ev.send(Event::SaveFailed { message: format!("{e:#}") });
                                    return;
                                }
                            },
                            None => dir,
                        };
                        let path = crate::util::unique_path(&dir, &base, "mp4");
                        let packets = &snap.video;
                        let inputs: Vec<crate::mux::AudioInput> =
                            snap.audio.iter().map(|a| crate::mux::AudioInput { packets: a, silence: &silence }).collect();
                        let secs = match (packets.first(), packets.last()) {
                            (Some(a), Some(b)) => (b.pts - a.pts) as f64 / 1e7 + frame_secs,
                            _ => 0.0,
                        };
                        // паника при записи файла не должна пройти молча — иначе нет ни клипа, ни сообщения
                        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            if silence.is_empty() && !inputs.is_empty() {
                                // кадра тишины нет (не должно случаться) — сохраняем хотя бы видео
                                crate::mux::write_mp4(&path, packets, out_w, out_h)
                            } else {
                                crate::mux::write_av_named(&path, packets, &inputs, &names, out_w, out_h)
                            }
                        }))
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("внутренняя ошибка при записи файла (подробности в журнале)")));
                        let _ = match r {
                            Ok(()) => {
                                let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                                ev.send(Event::Saved { path, seconds: secs, bytes, staged })
                            }
                            Err(e) => ev.send(Event::SaveFailed { message: format!("{e:#}") }),
                        };
                    });
                    match t {
                        Ok(t) => finishing.0.push(t),
                        Err(e) => {
                            let _ = failed.send(Event::SaveFailed { message: format!("поток сохранения не запустился: {e}") });
                        }
                    }
                }
            }
        }

        // готовые пакеты от кодировщиков — в буфер (и в файл, если идёт запись)
        enc.poll(&mut |p| push_video(&mut ring, &live, p))?;
        while let Ok((k, p)) = arx.try_recv() {
            let p = Arc::new(p);
            if let Some(l) = &live {
                l.send(Msg::Audio(k, p.clone()));
            }
            ring.push_audio_arc(k, p);
        }

        let due = t0 + frame_pts(idx, fps);
        let remaining = due - crate::audio::qpc_now();
        // Игра может рисовать сотни кадров в секунду, а видео нужно 30–60. Поэтому за интервал
        // копируем один кадр экрана — первый новый — и сразу его отпускаем: кадр, который
        // держит Clipback, Windows не может обновлять, а копировать каждый — лишняя работа видеокарте.
        if !copied && remaining > 8_000 {
            let wait_ms = ((remaining + 9_999) / 10_000).clamp(1, 100) as u32;
            let t_acq = Instant::now();
            let got = dup.acquire(wait_ms)?;
            dbg.acquire_ms += t_acq.elapsed().as_secs_f64() * 1000.0;
            match got {
                Frame::New { tex, image } => {
                    dbg.new_frames += 1;
                    if !image && have_frame {
                        // сдвинулась только мышь: картинка та же, курсор перерисуется сам
                        // (`pointer_changed`). Копировать нечего, ждём кадр с картинкой дальше.
                        health.pointer_frames += 1;
                        dup.release();
                        continue;
                    }
                    health.image_frames += 1;
                    let now = Instant::now();
                    health.longest_gap = health.longest_gap.max(freeze.still(now));
                    if let Some(r) = freeze.image(now) {
                        if std::mem::take(&mut stale_logged) {
                            crate::util::log(format!(
                                "захват: кадры снова идут (не было {:.0} с, перезапусков захвата: {})",
                                r.gap.as_secs_f64(),
                                r.restarts
                            ));
                        }
                    }
                    let d = texture_desc(&tex);
                    let fd = texture_desc(&pipe.frame);
                    if (d.Width, d.Height) != (fd.Width, fd.Height) {
                        // разрешение экрана изменилось — картинка масштабируется в прежний размер видео
                        dup.release();
                        pipe = build_pipeline(&g, d.Width, d.Height, out_w, out_h, fps, painter.is_some())?;
                        continue;
                    }
                    unsafe { g.context.CopyResource(&pipe.frame, &tex) };
                    dup.release();
                    image_slot = frame_slot(crate::audio::qpc_to_100ns(dup.present_qpc) - t0, fps);
                    copied = true;
                    have_frame = true;
                    pipe.redraw.image();
                    dbg.copies += 1;
                }
                Frame::Timeout => dbg.timeouts += 1,
                Frame::Lost => dbg.lost += 1,
            }
            continue;
        }
        if last_watch.elapsed() >= Duration::from_secs(1) {
            last_watch = Instant::now();
            if freeze.should_restart(last_watch) && !dup.waiting() {
                if let Some(title) = crate::util::fullscreen_window_on(mon_rect) {
                    let stale = freeze.still(last_watch);
                    let n = freeze.restarted(last_watch);
                    health.kicks += 1;
                    dup.restart();
                    // в журнал — первый перезапуск подряд и не чаще раза в 5 минут
                    if n == 1 && stale_note.is_none_or(|t| t.elapsed() > Duration::from_secs(300)) {
                        stale_note = Some(Instant::now());
                        stale_logged = true;
                        crate::util::log(format!(
                            "захват: экран не обновляется {:.0} с, а во весь экран открыто «{title}» — перезапускаю захват",
                            stale.as_secs_f64(),
                        ));
                    }
                }
            }
            // поток звука упал — перезапускаем звук с тем же отсчётом времени (дорожки те же,
            // пропуск в буфере и в записи заполнится тишиной); захват экрана не трогаем
            if hub.as_ref().is_some_and(|h| !h.alive()) && audio_watch.dead(Instant::now()) {
                hub = None;
                match mixer::start(&audio_cfg, mic.clone(), t0, atx.clone()) {
                    Ok(h) => {
                        crate::util::log(format!("звук: поток звука остановился — перезапустил (раз подряд: {})", audio_watch.restarts()));
                        hub = h;
                    }
                    Err(e) => crate::util::log(format!("звук: поток звука остановился, перезапуск не удался: {e:#}")),
                }
            }
            if dup.keeps_losing() {
                if blocked.is_none() {
                    if let Some(title) = crate::util::fullscreen_window_on(mon_rect) {
                        let game = crate::util::clip_label(&title).unwrap_or_else(|| title.clone());
                        crate::util::log(format!(
                            "захват: «{title}» не попадает в захват — видеодрайвер выводит игру мимо рабочего стола ({})",
                            dup.stats.last_error
                        ));
                        let exe = crate::util::foreground_window().and_then(|(_, pid)| crate::util::exe_name(pid));
                        let _ = events.send(Event::CaptureBlocked { game: game.clone(), exe });
                        blocked = Some(game);
                    }
                }
            } else if let Some(game) = blocked.take() {
                crate::util::log(format!("захват: кадры снова идут (игра «{game}»)"));
                let _ = events.send(Event::CaptureOk);
            }
            if health_checked.elapsed() >= crate::audio::Diag::every() * 2 {
                health_checked = Instant::now();
                if health_pace.due(dup.stats.bad(), health_checked, crate::util::log_remind()) {
                    health.report(&mut dup.stats, dropped);
                    health = Health::new();
                }
            }
        }
        let remaining = due - crate::audio::qpc_now();
        if remaining > 0 {
            // кадр уже скопирован (или осталась доля миллисекунды) — дожидаемся момента выдачи
            std::thread::sleep(Duration::from_nanos(remaining as u64 * 100));
            continue;
        }
        copied = false;
        let mut output_slot = idx;

        // пора выдать очередной кадр (если экран не менялся — повторяем последний).
        // Запрос кадра от кодировщика мог прийти, пока ждали экран, — проверяем ещё раз
        // и даём ему до трети кадра, прежде чем считать кадр пропущенным.
        if have_frame && !enc.wants_input() {
            let deadline = Instant::now() + Duration::from_nanos(frame_ns / 3);
            loop {
                enc.poll(&mut |p| push_video(&mut ring, &live, p))?;
                if enc.wants_input() || Instant::now() >= deadline {
                    break;
                }
                std::thread::sleep(Duration::from_micros(300));
            }
        }
        if have_frame && enc.wants_input() {
            // курсор виден — кодируем копию экрана с ним, иначе сразу чистый кадр;
            // ничего не поменялось — подаём прошлую картинку ещё раз
            let with_cursor = match (painter.as_mut(), pipe.composed.as_ref()) {
                (Some(p), Some(c)) if dup.pointer.visible && dup.pointer.shape.is_some() => Some((p, c)),
                _ => None,
            };
            let plan = pipe.redraw.plan(with_cursor.is_some(), dup.pointer_changed);
            if let (true, Some((painter, c))) = (plan.compose, with_cursor) {
                unsafe { g.context.CopyResource(&c.tex, &pipe.frame) };
                let d = texture_desc(&c.tex);
                if let Err(e) = painter.draw(&g.device, &g.context, &c.target, d.Width, d.Height, &dup.pointer) {
                    crate::util::log(format!("курсор: {e:#}"));
                }
                dup.pointer_changed = false;
                dbg.composed += 1;
            }
            if plan.convert {
                let input = match (plan.source, &pipe.composed) {
                    (Source::Composed, Some(c)) => &c.input,
                    _ => &pipe.frame_in,
                };
                // следующая текстура — только для новой картинки: прошлые ещё может читать кодировщик
                let next = (pipe.last + 1) % POOL;
                pipe.conv.convert(input, &pipe.pool[next].1)?;
                pipe.last = next;
                dbg.converted += 1;
            }
            pipe.redraw.done(&plan);
            let (tex, _) = &pipe.pool[pipe.last];
            // If acquisition crossed a long stall, date the new surface by
            // its DXGI present. An old or repeated surface keeps its slot.
            output_slot = picture_slot(idx, image_slot, fps);
            enc.push(tex, output_slot)?;
            encoded += 1;
        } else if have_frame {
            dropped += 1;
            dbg.enc_busy += 1;
        }
        let now = crate::audio::qpc_now();
        let late = (now - due).max(0) as f64 / 10_000.0;
        dbg.late_ms = dbg.late_ms.max(late);
        let current = frame_slot(now - t0, fps);
        if after_stall(idx, current, fps) {
            let next = current.max(output_slot + 1);
            let skipped = (next - idx - 1) as u64;
            dbg.skipped += skipped;
            dropped += skipped;
            idx = next;
        } else {
            idx += 1;
        }

        if last_status.elapsed() >= Duration::from_secs(2) {
            let secs = last_status.elapsed().as_secs_f64();
            let _ = events.send(Event::Status {
                buffered_secs: ring.duration(),
                buffer_bytes: ring.bytes(),
                fps: (encoded - encoded_at_status) as f64 / secs,
                dropped,
            });
            if debug {
                crate::util::log(format!("отладка захвата: {dbg:?}"));
                dbg = Dbg::default();
            }
            encoded_at_status = encoded;
            last_status = Instant::now();
        }
    }
}

/// Сохранение повтора уступает процессор игре: клип допишется на доли секунды позже,
/// зато нажатие клавиши посреди боя не отнимет у неё время. Фоновый режим не нужен —
/// он замедлил бы и диск.
fn lower_priority() {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    if let Err(e) = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) } {
        crate::util::log(format!("приоритет сохранения не понизился: {e}"));
    }
}

fn mic_events(events: Sender<Event>) -> crate::audio::MicNotify {
    Arc::new(move |state, name| {
        let _ = events.send(Event::MicState { state, name });
    })
}

fn push_video(ring: &mut Ring, live: &Option<LiveRec>, p: crate::encoder::Packet) {
    let p = Arc::new(p);
    if let Some(l) = live {
        l.send(Msg::Video(p.clone()));
    }
    ring.push_arc(p);
}

/// Файлы записи, которые ещё дописываются: при выходе из захвата их нужно дождаться.
#[derive(Default)]
struct Finishing(Vec<std::thread::JoinHandle<()>>);

impl Drop for Finishing {
    fn drop(&mut self) {
        for t in self.0.drain(..) {
            let _ = t.join();
        }
    }
}

/// Сводка о захвате с прошлой такой строки — в журнал.
struct Health {
    since: Instant,
    /// Кадров с новой картинкой и кадров, где сдвинулась только мышь.
    image_frames: u64,
    pointer_frames: u64,
    kicks: u32,
    longest_gap: Duration,
}

impl Health {
    fn new() -> Self {
        Self { since: Instant::now(), image_frames: 0, pointer_frames: 0, kicks: 0, longest_gap: Duration::ZERO }
    }

    fn report(&self, cap: &mut crate::capture::CapStats, dropped_total: u64) {
        let mins = self.since.elapsed().as_secs_f64() / 60.0;
        let err = if cap.last_error.is_empty() { String::new() } else { format!(", последняя ошибка: {}", cap.last_error) };
        crate::util::log(format!(
            "захват за {mins:.0} мин: кадров с новой картинкой {} (обновлений экрана в них {}, по {:.1} на кадр), только движений мыши {}, самая долгая пауза картинки {:.0} с, потерь захвата {}, ошибок {}, пересозданий {} (неудачных {}), перезапусков сторожем {}, пропущено кадров видео всего {dropped_total}{err}",
            self.image_frames,
            cap.updates,
            cap.updates as f64 / self.image_frames.max(1) as f64,
            self.pointer_frames,
            self.longest_gap.as_secs_f64(),
            cap.losses,
            cap.errors,
            cap.resets,
            cap.reset_fails,
            self.kicks,
        ));
        *cap = crate::capture::CapStats::default();
    }
}

#[derive(Debug, Default)]
struct Dbg {
    new_frames: u32,
    copies: u32,
    /// Копий с курсором и переводов в NV12.
    composed: u32,
    converted: u32,
    timeouts: u32,
    lost: u32,
    enc_busy: u32,
    skipped: u64,
    acquire_ms: f64,
    late_ms: f64,
}

#[cfg(test)]
#[path = "tests/recording_sync.rs"]
mod recording_sync;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_size_is_even_and_scaled() {
        assert_eq!(output_size(2560, 1440, None), (2560, 1440));
        assert_eq!(output_size(2560, 1440, Some(1080)), (1920, 1080));
        assert_eq!(output_size(1366, 768, None), (1366, 768));
        assert_eq!(output_size(1365, 767, None), (1364, 766));
        assert_eq!(output_size(1920, 1080, Some(1440)), (1920, 1080));
    }
}
