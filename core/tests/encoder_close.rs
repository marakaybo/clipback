//! Кодировщик бросают, пока внутри него ещё есть кадры (отмена экспорта, ошибка, остановка записи).
//! До 0.6 это иногда роняло весь процесс: поток NVENC заходил в уже удалённую критическую секцию.
//! Падение убивает процесс целиком, поэтому проверка идёт в дочерних процессах, а родитель
//! считает, сколько из них упало. Нужны видеокарта и свободная минута, игру лучше закрыть:
//!   cargo test --release --test encoder_close -- --ignored --nocapture cancelled
//!
//! Падает не каждый раз, поэтому число процессов и повторов можно поднять:
//! `CLIPBACK_CLOSE_PROCS`, `CLIPBACK_CLOSE_ROUNDS`; `CLIPBACK_CLOSE_LOAD=0` — без нагрузки на видеокарту;
//! `CLIPBACK_CLOSE_ONLY=dropped|finished|export|whole|recorder` — только один случай
//! (`recorder` запускает настоящий захват экрана, поэтому идёт лишь по прямой просьбе).

use clipback_core::convert::Converter;
use clipback_core::encoder::{Encoder, EncoderSettings, Packet};
use clipback_core::media::{transcode, Quality};
use clipback_core::{mux, Config, Recorder};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Media::MediaFoundation::{MFShutdown, MFStartup, MFSTARTUP_FULL, MF_VERSION};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

const W: u32 = 2560;
const H: u32 = 1440;
const FPS: u32 = 60;
const FRAME: i64 = 10_000_000 / FPS as i64;
/// Сколько дочерних процессов работает сразу (у NVENC есть предел одновременных сеансов).
const AT_ONCE: usize = 2;

fn device() -> (ID3D11Device, ID3D11DeviceContext) {
    use windows::core::Interface;
    let (mut d, mut c) = (None, None);
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&mut d),
            None,
            Some(&mut c),
        )
        .unwrap();
    }
    let d: ID3D11Device = d.unwrap();
    unsafe {
        let _ = d.cast::<ID3D11Multithread>().unwrap().SetMultithreadProtected(true);
    }
    (d, c.unwrap())
}

/// Кадр NV12 с шумом: кодировщику есть над чем работать.
fn noise(dev: &ID3D11Device, w: u32, h: u32, mut seed: u32) -> ID3D11Texture2D {
    let data: Vec<u8> = (0..w * h * 3 / 2)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            64 + (seed >> 25) as u8
        })
        .collect();
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_NV12,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_DECODER.0 as u32,
        ..Default::default()
    };
    let init = D3D11_SUBRESOURCE_DATA { pSysMem: data.as_ptr() as *const _, SysMemPitch: w, SysMemSlicePitch: 0 };
    let mut t = None;
    unsafe { dev.CreateTexture2D(&desc, Some(&init), Some(&mut t)).unwrap() };
    t.unwrap()
}

/// Закодировать `frames` кадров и бросить кодировщик; `finish` — дать ему закончить.
/// Возвращает пакеты и то, сколько заняло закрытие кодировщика.
fn encode(frames: usize, finish: bool) -> (Vec<Arc<Packet>>, Duration) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
    }
    let mut packets = Vec::new();
    let spent;
    {
        let (dev, ctx) = device();
        let src = [noise(&dev, W, H, 0x1234_5678), noise(&dev, W, H, 0x8765_4321)];
        let mut enc = Encoder::new(&dev, &EncoderSettings { width: W, height: H, fps: FPS, bitrate: 20_000_000 }).unwrap();
        // порядок создания и закрытия — как в `transcode_with_audio`: текстуры уходят раньше кодировщика
        let conv = Converter::for_video(&dev, &ctx, W, H, W, H, FPS).unwrap();
        let pool: Vec<_> = (0..8).map(|_| conv.make_target(&dev).unwrap()).collect();
        for i in 0..frames {
            enc.wait_ready(&mut |p| packets.push(Arc::new(p))).unwrap();
            let (target, view) = &pool[i % pool.len()];
            conv.convert_texture(&src[i % 2], 0, view).unwrap();
            enc.push_at(target, i as i64 * FRAME, FRAME).unwrap();
        }
        if finish {
            enc.finish(&mut |p| packets.push(Arc::new(p))).unwrap();
        }
        drop(pool);
        drop(conv);
        let t = Instant::now();
        drop(enc);
        spent = t.elapsed();
    }
    unsafe {
        let _ = MFShutdown();
    }
    (packets, spent)
}

/// Занять видеокарту, как игра: под нагрузкой кадры дольше стоят внутри кодировщика.
fn load_gpu(stop: Arc<AtomicBool>) {
    let (dev, ctx) = device();
    let src = noise(&dev, W, H, 0x0bad_cafe);
    let conv = Converter::for_video(&dev, &ctx, W, H, 3840, 2160, FPS).unwrap();
    let (_tex, view) = conv.make_target(&dev).unwrap();
    let mut q = None;
    unsafe { dev.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut q)).unwrap() };
    let q = q.unwrap();
    while !stop.load(Ordering::Relaxed) {
        for _ in 0..16 {
            conv.convert_texture(&src, 0, &view).unwrap();
        }
        unsafe {
            ctx.End(&q);
            ctx.Flush();
            // данных у этого запроса нет: S_FALSE (ещё не готово) windows-rs тоже считает успехом,
            // поэтому просто даём видеокарте немного времени
            let _ = ctx.GetData(&q, None, 0, 0);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn number(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// Напечатать, где упал дочерний процесс: адрес и модули на стеке. Без окна и отчёта Windows.
mod fault {
    use std::ffi::c_void;
    #[repr(C)]
    struct Record {
        code: u32,
        flags: u32,
        next: *mut c_void,
        addr: *mut c_void,
        count: u32,
        info: [usize; 15],
    }
    #[repr(C)]
    struct Pointers {
        record: *const Record,
        context: *mut c_void,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn SetErrorMode(mode: u32) -> u32;
        fn AddVectoredExceptionHandler(first: u32, f: extern "system" fn(*const Pointers) -> i32) -> *mut c_void;
        fn RtlCaptureStackBackTrace(skip: u32, count: u32, out: *mut *mut c_void, hash: *mut u32) -> u16;
        fn GetModuleHandleExW(flags: u32, addr: *const c_void, module: *mut *mut c_void) -> i32;
        fn GetModuleFileNameW(module: *mut c_void, name: *mut u16, len: u32) -> u32;
    }

    extern "system" fn report(p: *const Pointers) -> i32 {
        unsafe {
            let r = &*(*p).record;
            if r.code == 0xC000_0005 {
                let mut stack = [std::ptr::null_mut(); 40];
                let n = RtlCaptureStackBackTrace(0, 40, stack.as_mut_ptr(), std::ptr::null_mut()) as usize;
                let mut names: Vec<String> = Vec::new();
                for a in &stack[..n] {
                    let (mut m, mut name) = (std::ptr::null_mut(), [0u16; 260]);
                    // 6 — найти модуль по адресу, не меняя счётчик ссылок
                    let name = if GetModuleHandleExW(6, *a, &mut m) == 0 {
                        "?".to_string()
                    } else {
                        let len = GetModuleFileNameW(m, name.as_mut_ptr(), 260) as usize;
                        String::from_utf16_lossy(&name[..len]).rsplit('\\').next().unwrap_or("?").to_string()
                    };
                    if names.last() != Some(&name) {
                        names.push(name);
                    }
                }
                println!("FAULT {}@{:#x} {}", if r.info[0] == 1 { "write" } else { "read" }, r.info[1], names.join("<"));
            }
        }
        0
    }

    pub fn watch() {
        unsafe {
            SetErrorMode(0x0001 | 0x0002);
            AddVectoredExceptionHandler(1, report);
        }
    }
}

/// Тело дочернего процесса; сам по себе (без `CLIPBACK_CLOSE_CLIP`) ничего не делает.
#[test]
#[ignore]
fn child() {
    let Ok(clip) = std::env::var("CLIPBACK_CLOSE_CLIP") else { return };
    fault::watch();

    let clip = PathBuf::from(clip);
    let dst = clip.with_extension(format!("{}.mp4", std::process::id()));
    let rounds = number("CLIPBACK_CLOSE_ROUNDS", 6);
    let stop = Arc::new(AtomicBool::new(false));
    let load = (number("CLIPBACK_CLOSE_LOAD", 1) != 0).then(|| {
        let stop = stop.clone();
        std::thread::spawn(move || load_gpu(stop))
    });
    let only = std::env::var("CLIPBACK_CLOSE_ONLY").unwrap_or_default();
    let wanted = |case: &str| only == case || (only.is_empty() && case != "recorder");
    let mut spent = Vec::new();
    for n in 0..rounds {
        // сам кодировщик: бросаем на разном числе кадров, в том числе без единого
        if wanted("dropped") {
            spent.push(encode(n % 14, false).1);
        }
        // закончил как положено и сразу закрыт
        if wanted("finished") {
            spent.push(encode(1 + n % 14, true).1);
        }
        // настоящий экспорт — вместе с декодером и чтением файла: отменённый и доведённый до конца
        if wanted("export") {
            assert!(export(&clip, &dst, Some(n % 9)).is_err(), "отмена не сработала");
        }
        if wanted("whole") {
            export(&clip, &dst, None).unwrap();
        }
        // остановка записи (и сразу новый запуск, как при смене настроек); на диск ничего не пишется
        if wanted("recorder") {
            let cfg = Config { buffer_secs: 3, out_dir: std::env::temp_dir(), ..Config::default() };
            let (rec, _) = Recorder::start(cfg).unwrap();
            std::thread::sleep(Duration::from_millis(400 + n as u64 % 10 * 7));
            let t = Instant::now();
            drop(rec);
            spent.push(t.elapsed());
        }
    }
    stop.store(true, Ordering::Relaxed);
    if let Some(t) = load {
        t.join().unwrap();
    }
    let _ = std::fs::remove_file(&dst);
    let ms: Vec<String> = spent.iter().map(|d| d.as_millis().to_string()).collect();
    println!("CLOSE_MS {}", ms.join(" "));
}

/// Перекодировать клип целиком или отменить после `cancel_after` кадров.
fn export(clip: &Path, dst: &Path, cancel_after: Option<usize>) -> anyhow::Result<()> {
    let cancel = AtomicBool::new(false);
    let mut frames = 0;
    let q = Quality { max_height: 1080, bits_per_pixel: 0.0, fixed_bitrate: Some(8_000_000) };
    let mut progress = |_| {
        frames += 1;
        if cancel_after.is_some_and(|n| frames > n) {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    transcode(clip, dst, 0.0, 10.0, None, None, &q, &mut progress, &cancel).map(|_| ())
}

fn spawn(clip: &Path) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child", "--ignored", "--nocapture"])
        .env("CLIPBACK_CLOSE_CLIP", clip)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
#[ignore]
fn cancelled_encoder_does_not_crash() {
    let clip = std::env::temp_dir().join(format!("clipback-close-{}.mp4", std::process::id()));
    let (packets, _) = encode(60, true);
    mux::write_av(&clip, &packets, &[], W, H).unwrap();

    let procs = number("CLIPBACK_CLOSE_PROCS", 12);
    let (mut started, mut ok, mut bad, mut spent) = (0, 0, Vec::new(), Vec::<u64>::new());
    let mut running: Vec<(Child, Instant)> = Vec::new();
    while started < procs || !running.is_empty() {
        while started < procs && running.len() < AT_ONCE {
            running.push((spawn(&clip), Instant::now()));
            started += 1;
        }
        std::thread::sleep(Duration::from_millis(50));
        let mut i = 0;
        while i < running.len() {
            let late = running[i].1.elapsed() > Duration::from_secs(120);
            if late {
                let _ = running[i].0.kill();
            }
            if running[i].0.try_wait().unwrap().is_none() {
                i += 1;
                continue;
            }
            let out = running.swap_remove(i).0.wait_with_output().unwrap();
            if out.status.success() {
                ok += 1;
                let text = String::from_utf8_lossy(&out.stdout);
                let line = text.lines().find_map(|l| l.split("CLOSE_MS").nth(1)).expect("дочерний процесс ничего не проверил");
                spent.extend(line.split_whitespace().filter_map(|n| n.parse::<u64>().ok()));
            } else if late {
                bad.push("завис".to_string());
            } else {
                let text = String::from_utf8_lossy(&out.stdout);
                let place = text.lines().find_map(|l| l.split("FAULT ").nth(1)).unwrap_or("место неизвестно");
                bad.push(format!("{:#x} {place}", out.status.code().unwrap_or(0)));
            }
        }
    }
    let _ = std::fs::remove_file(&clip);
    spent.sort_unstable();
    println!(
        "процессов {procs}: без падения {ok}, упало {}; закрытие: обычно {} мс, самое долгое {} мс ({} замеров)",
        bad.len(),
        spent.get(spent.len() / 2).copied().unwrap_or(0),
        spent.last().copied().unwrap_or(0),
        spent.len()
    );
    let mut places = std::collections::BTreeMap::new();
    bad.iter().for_each(|b| *places.entry(b).or_insert(0) += 1);
    places.iter().for_each(|(place, n)| println!("  {n} × {place}"));
    assert!(bad.is_empty(), "закрытие кодировщика уронило процесс");
}
