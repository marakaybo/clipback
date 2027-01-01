//! Главное окно: создаётся, когда его впервые открыли, и уничтожается, если долго лежит в трее.
//! Страница WebView2 занимает около 90 МБ — во время игры она ни к чему. Закрытие в трей
//! по-прежнему только прячет окно: повторное открытие в первые минуты мгновенное.

use crate::{emit_state, init_script, lock, log, show_toast};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

pub const LABEL: &str = "main";

/// Сколько окно лежит в трее, прежде чем его уничтожат.
const KEEP_HIDDEN: Duration = Duration::from_secs(5 * 60);
/// Было занято (экспорт, открытый редактор) — смотрим снова через минуту.
const RECHECK: Duration = Duration::from_secs(60);

/// Меняется при каждом показе и скрытии: отложенное уничтожение относится только к своему скрытию.
static SEQ: AtomicU64 = AtomicU64::new(0);
/// Окно уже уничтожается, но метка «main» ещё занята: показывать его нельзя, нужно новое.
static CLOSING: AtomicBool = AtomicBool::new(false);
/// Окно строит один поток за раз (двойной щелчок по трею, пока страница загружается).
static BUILD: Mutex<()> = Mutex::new(());
static JOBS: AtomicUsize = AtomicUsize::new(0);
/// Программа запускается и уже строит видимое окно. Вторая копия (двойной щелчок по ярлыку) просит
/// показать его прямо посреди постройки — без этого флага построилось бы второе.
pub static STARTING: AtomicBool = AtomicBool::new(false);

/// Долгая работа из окна (экспорт, монтаж, диалог, загрузка обновления): пока она идёт,
/// окно не уничтожают — в нём ход работы и её результат.
pub struct Job;

impl Job {
    pub fn start() -> Job {
        JOBS.fetch_add(1, Ordering::SeqCst);
        Job
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        JOBS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Что известно о спрятанном окне.
#[derive(Clone, Copy, Debug)]
struct Idle {
    /// Столько окно уже спрятано и столько его держат «на всякий случай».
    hidden_for: Duration,
    keep: Duration,
    visible: bool,
    jobs: usize,
    /// Ответ страницы «есть несохранённое» (`BUSY_JS`); None — не ответила.
    page_busy: Option<bool>,
}

/// Можно ли уничтожить окно. Сомнения — в пользу окна: лишние мегабайты лучше потерянного монтажа.
fn may_destroy(i: Idle) -> bool {
    !i.visible && i.hidden_for >= i.keep && i.jobs == 0 && i.page_busy == Some(false)
}

/// Спросить страницу, есть ли в ней несохранённое. Страница может ответить сама
/// (`__CLIPBACK_BUSY__`); иначе смотрим на редактор скриншота и режим монтажа.
const BUSY_JS: &str = r#"(() => {
  try {
    if (typeof window.__CLIPBACK_BUSY__ === "function") return !!window.__CLIPBACK_BUSY__();
    const ed = window.ImageEditor;
    return !!(ed && ed.isOpen()) || document.body.classList.contains("montage-on");
  } catch (e) { return true; }
})()"#;

fn page_busy(w: &WebviewWindow) -> Option<bool> {
    let (tx, rx) = mpsc::channel();
    w.eval_with_callback(BUSY_JS, move |r| {
        let _ = tx.send(r);
    })
    .ok()?;
    parse_busy(&rx.recv_timeout(Duration::from_secs(5)).ok()?)
}

fn parse_busy(json: &str) -> Option<bool> {
    serde_json::from_str(json).ok()
}

/// Открыть окно. Вызывать из главного потока (трей, вторая копия, команда страницы) —
/// там же решается и уничтожение, поэтому разминуться они не могут.
pub fn show(app: &AppHandle) {
    SEQ.fetch_add(1, Ordering::SeqCst);
    if !CLOSING.load(Ordering::SeqCst) && show_existing(app) {
        return;
    }
    if STARTING.load(Ordering::SeqCst) {
        return;
    }
    // строить окно из обработчика события нельзя: WebView2 ждёт главный поток, а он — нас
    let app = app.clone();
    std::thread::spawn(move || {
        let _guard = BUILD.lock().unwrap_or_else(|e| e.into_inner());
        wait_closed(&app);
        if show_existing(&app) {
            return;
        }
        let t = Instant::now();
        match create(&app, false) {
            Ok(_) => {
                log(format!("главное окно создано за {} мс", t.elapsed().as_millis()));
                show_existing(&app);
            }
            Err(e) => {
                log(format!("главное окно не открылось: {e}"));
                show_toast(&app, "Окно не открылось", "Попробуйте ещё раз из значка в трее", "error");
            }
        }
    });
}

fn show_existing(app: &AppHandle) -> bool {
    let Some(w) = app.get_webview_window(LABEL) else { return false };
    let _ = w.unminimize();
    let _ = w.show();
    let _ = w.set_focus();
    // пока окно было спрятано, тики буфера и список клипов ему не обновлялись
    let _ = app.emit_to(LABEL, "main-shown", ());
    emit_state(app);
    true
}

/// Прошлое окно ещё закрывается — дождаться, пока освободится его метка.
fn wait_closed(app: &AppHandle) {
    if !CLOSING.load(Ordering::SeqCst) {
        return;
    }
    let t = Instant::now();
    while app.get_webview_window(LABEL).is_some() && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    CLOSING.store(false, Ordering::SeqCst);
}

/// Создать окно. Из `setup` — в главном потоке, дальше — только из отдельного.
pub fn create(app: &AppHandle, hidden: bool) -> tauri::Result<WebviewWindow> {
    let w = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .title("Clipback")
        .inner_size(1320.0, 820.0)
        .min_inner_size(980.0, 620.0)
        .theme(Some(tauri::Theme::Dark))
        .background_color(tauri::window::Color(17, 18, 20, 255))
        .initialization_script(init_script("window", hidden))
        .visible(!hidden)
        // wry при создании переводит фокус в страницу: у спрятанного окна это отняло бы его
        // у игры, а страница по событию focus решила бы, что её показали
        .focused(!hidden)
        .center()
        .build()?;
    let handle = app.clone();
    w.on_window_event(move |e| match e {
        WindowEvent::CloseRequested { api, .. } => {
            if lock(&handle).settings.close_to_tray {
                api.prevent_close();
                hide(&handle);
            } else {
                handle.exit(0);
            }
        }
        WindowEvent::Resized(_) if handle.get_webview_window(LABEL).is_some_and(|w| w.is_minimized().unwrap_or(false)) => {
            let _ = handle.emit_to(LABEL, "main-hidden", ());
        }
        _ => {}
    });
    Ok(w)
}

/// Закрыли в трей: спрятать, а через `KEEP_HIDDEN` — уничтожить, если окно ничем не занято.
fn hide(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.hide();
    }
    // спрятанное окно WebView2 не считает скрытым — видео продолжало бы играть
    let _ = app.emit_to(LABEL, "main-hidden", ());
    let seq = SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    std::thread::spawn(move || destroy_later(&app, seq, KEEP_HIDDEN, RECHECK));
}

fn destroy_later(app: &AppHandle, seq: u64, keep: Duration, recheck: Duration) {
    let since = Instant::now();
    std::thread::sleep(keep);
    // окно снова открывали — им займётся следующее скрытие
    while SEQ.load(Ordering::SeqCst) == seq {
        let Some(w) = app.get_webview_window(LABEL) else { return };
        let idle = Idle {
            hidden_for: since.elapsed(),
            keep,
            visible: w.is_visible().unwrap_or(true),
            jobs: JOBS.load(Ordering::SeqCst),
            page_busy: page_busy(&w),
        };
        if may_destroy(idle) {
            destroy(app, seq);
            return;
        }
        std::thread::sleep(recheck);
    }
}

fn destroy(app: &AppHandle, seq: u64) {
    let a = app.clone();
    // последняя проверка — в главном потоке, где обрабатывается и открытие окна
    let _ = app.run_on_main_thread(move || {
        if SEQ.load(Ordering::SeqCst) != seq {
            return;
        }
        let Some(w) = a.get_webview_window(LABEL) else { return };
        CLOSING.store(true, Ordering::SeqCst);
        match w.destroy() {
            Ok(()) => log("главное окно долго спрятано — память освобождена"),
            Err(e) => {
                CLOSING.store(false, Ordering::SeqCst);
                log(format!("главное окно не закрылось: {e}"));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destroys_only_a_long_hidden_idle_window() {
        let idle = Idle { hidden_for: KEEP_HIDDEN, keep: KEEP_HIDDEN, visible: false, jobs: 0, page_busy: Some(false) };
        assert!(may_destroy(idle));
        assert!(!may_destroy(Idle { visible: true, ..idle }), "окно на экране");
        assert!(!may_destroy(Idle { hidden_for: KEEP_HIDDEN - Duration::from_secs(1), ..idle }), "спрятано недавно");
        assert!(!may_destroy(Idle { jobs: 1, ..idle }), "идёт экспорт, монтаж или открыт диалог");
        assert!(!may_destroy(Idle { page_busy: Some(true), ..idle }), "открыт редактор или начат монтаж");
        assert!(!may_destroy(Idle { page_busy: None, ..idle }), "страница не ответила — не рискуем");
    }

    #[test]
    fn page_answer_is_read_strictly() {
        assert_eq!(parse_busy("true"), Some(true));
        assert_eq!(parse_busy("false"), Some(false));
        // исключение в странице и пустая страница дают null
        assert_eq!(parse_busy("null"), None);
        assert_eq!(parse_busy(""), None);
    }

    /// Настоящие окна WebView2, но спрятанные и со своей папкой данных: создание из отдельного
    /// потока, отказ уничтожать занятое окно, уничтожение последнего окна без выхода из
    /// программы, повторное создание с той же меткой и настоящий выход.
    /// Отдельная возможность сборки — из-за манифеста, см. build.rs.
    #[cfg(feature = "window-test")]
    #[test]
    fn main_window_lifecycle() {
        let dir = std::env::temp_dir().join(format!("clipback-window-test-{}", std::process::id()));
        let mut ctx = crate::context();
        ctx.config_mut().identifier = "io.github.clipback.windowtest".into();
        let app = tauri::Builder::default().any_thread().build(ctx).unwrap();
        let settings = crate::Settings { out_dir: dir.join("clips"), ..Default::default() };
        app.manage(crate::AppState::new(settings, &dir));
        let h = app.handle().clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lifecycle(&h))).is_ok();
            let _ = tx.send(ok);
            h.exit(if ok { 0 } else { 1 });
        });
        let mut exits = 0;
        let code = app.run_return(move |a, e| {
            if let tauri::RunEvent::Exit = e {
                exits += 1;
                assert_eq!(exits, 1);
            }
            crate::on_run_event(a, e);
        });
        assert!(rx.try_recv().unwrap_or(false), "сценарий не дошёл до конца");
        assert_eq!(code, 0);
    }

    #[cfg(feature = "window-test")]
    fn until(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(secs), "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(feature = "window-test")]
    fn lifecycle(h: &AppHandle) {
        let t = Instant::now();
        let w = create(h, true).unwrap();
        assert!(!w.is_visible().unwrap());
        until("страница загрузилась", 30, || page_busy(&w) == Some(false));
        eprintln!("первое окно: {} мс", t.elapsed().as_millis());
        let (tx, rx) = mpsc::channel();
        w.eval_with_callback("window.__CLIPBACK_HIDDEN__", move |r| drop(tx.send(r))).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "true");

        // страница занята — окно остаётся
        w.eval("window.__CLIPBACK_BUSY__ = () => true").unwrap();
        let seq = SEQ.fetch_add(1, Ordering::SeqCst) + 1;
        let a = h.clone();
        let waiter = std::thread::spawn(move || destroy_later(&a, seq, Duration::from_millis(200), Duration::from_millis(100)));
        std::thread::sleep(Duration::from_millis(1200));
        assert!(h.get_webview_window(LABEL).is_some(), "занятое окно уничтожили");
        // освободилась — окно уходит, а программа остаётся (окон больше нет)
        w.eval("window.__CLIPBACK_BUSY__ = () => false").unwrap();
        waiter.join().unwrap();
        until("окно уничтожено", 5, || h.get_webview_window(LABEL).is_none());
        std::thread::sleep(Duration::from_millis(300));

        // открыли снова, и сразу после решения об уничтожении — ещё раз
        let t = Instant::now();
        wait_closed(h);
        let w = create(h, true).unwrap();
        until("страница загрузилась снова", 30, || page_busy(&w) == Some(false));
        eprintln!("второе окно: {} мс", t.elapsed().as_millis());
        destroy(h, SEQ.load(Ordering::SeqCst));
        until("уничтожение началось", 5, || CLOSING.load(Ordering::SeqCst));
        wait_closed(h);
        create(h, true).expect("метка ещё занята");

        // окно открыли до срока — отложенное уничтожение его не трогает
        let old = SEQ.fetch_add(1, Ordering::SeqCst);
        destroy(h, old);
        std::thread::sleep(Duration::from_millis(300));
        assert!(h.get_webview_window(LABEL).is_some());

        // спрятанный оверлей знает, что его не видно, а перед показом узнаёт обратное
        crate::create_overlay(h).unwrap();
        let w = h.get_webview_window("overlay").unwrap();
        let state = |want: &'static str| {
            until(want, 30, || {
                let (tx, rx) = mpsc::channel();
                w.eval_with_callback("window.__CLIPBACK_MODE__ + document.visibilityState", move |r| drop(tx.send(r))).unwrap();
                rx.recv_timeout(Duration::from_secs(5)).is_ok_and(|r| r == format!("\"overlay{want}\""))
            })
        };
        state("hidden");
        crate::set_page_visible(&w, true);
        state("visible");
        crate::set_page_visible(&w, false);
        state("hidden");
    }
}
