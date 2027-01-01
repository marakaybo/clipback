//! Файлы для отправки: копия клипа с одной звуковой дорожкой. Плееры, Discord и мессенджеры
//! играют только первую дорожку, поэтому «Копировать» и перетаскивание в другие программы
//! отдают такую копию (из временной папки), а «Одна дорожка» сохраняет её рядом с оригиналом.
//! Здесь же общая «Отмена» долгих сохранений и ход работы для интерфейса.

use crate::{blocking, checked_path, clips, clips_changed, inherit_hidden, log, out_dir, storage, winutil, Res};
use clipback_core::media::ExportAudio;
use clipback_core::{mux, util};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Emitter};

/// «Отмена» в интерфейсе: сохранение проверяет флаг между кадрами.
pub static CANCEL: AtomicBool = AtomicBool::new(false);

#[tauri::command]
pub fn cancel_export() {
    CANCEL.store(true, Ordering::SeqCst);
}

/// Ход работы для интерфейса: событие `export-progress` (0…1), не чаще чем на 1 %.
pub fn progress(app: &AppHandle) -> impl FnMut(f64) {
    let app = app.clone();
    let mut last = -1.0;
    move |f: f64| {
        if f - last >= 0.01 || (f >= 1.0 && last < 1.0) {
            last = f;
            let _ = app.emit("export-progress", f);
        }
    }
}

fn needs_one_track(count: usize, keep: Option<&[usize]>, gains: Option<&[f32]>) -> bool {
    count > 1 || (count == 1 && (keep.is_some_and(|k| !k.contains(&0)) || gains.and_then(|g| g.first()).is_some_and(|&g| g != 1.0)))
}

// ---------- «Одна дорожка» рядом с оригиналом ----------

/// «<имя> (одна дорожка).mp4» рядом с каждым клипом. Ход работы — общий на все клипы.
#[tauri::command]
pub async fn one_track_clips(app: AppHandle, paths: Vec<String>, audio_keep: Option<Vec<usize>>, audio_gains: Option<Vec<f32>>) -> Res<Vec<clips::ClipEntry>> {
    CANCEL.store(false, Ordering::SeqCst);
    blocking(move || {
        let n = paths.len().max(1) as f64;
        let mut emit = progress(&app);
        let mut out = Vec::new();
        for (i, path) in paths.iter().enumerate() {
            let p = checked_path(&app, path)?;
            let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            storage::ensure_space(&app, size, "копия с одной дорожкой не сохранена")?;
            let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let dir = p.parent().ok_or("нет папки")?;
            let dst = util::unique_path(dir, &format!("{stem} (одна дорожка)"), "mp4");
            mux::one_track_selected(&p, &dst, audio_keep.as_deref(), audio_gains.as_deref(), &mut |f| emit((i as f64 + f) / n), &CANCEL).map_err(|e| {
                let e = format!("{e:#}");
                if e != "отменено" {
                    log(format!("одна дорожка: {e}"));
                }
                e
            })?;
            let mut clip = clips::entry(&dst).map_err(|e| format!("{e:#}"))?;
            inherit_hidden(&app, &p, &mut clip);
            log(format!("одна дорожка: {}", clip.path));
            out.push(clip);
        }
        clips_changed(&app);
        Ok(out)
    })
    .await
}

// ---------- копия для «Копировать» и перетаскивания ----------

/// Временные копии живут сутки: Discord и мессенджеры читают файл, когда его отправляют.
const SHARE_KEEP: Duration = Duration::from_secs(24 * 3600);
/// И не больше пяти — каждая размером с клип.
const SHARE_MAX: usize = 5;
static SHARE_FILES: Mutex<()> = Mutex::new(());

pub fn share_dir() -> PathBuf {
    std::env::temp_dir().join("Clipback").join("share")
}

/// Папка копии: своя для каждого клипа (по пути, размеру, времени изменения) и громкости.
fn share_key(p: &Path, keep: Option<&[usize]>, gains: Option<&[f32]>) -> String {
    let mut h = std::hash::DefaultHasher::new();
    p.hash(&mut h);
    if let Ok(m) = std::fs::metadata(p) {
        m.len().hash(&mut h);
        m.modified().ok().hash(&mut h);
    }
    keep.hash(&mut h);
    gains.map(|g| g.iter().map(|x| x.to_bits()).collect::<Vec<_>>()).hash(&mut h);
    format!("{:016x}", h.finish())
}

/// Готовая копия: в своей папке, с именем оригинала (так её и увидит получатель).
fn share_path(p: &Path, keep: Option<&[usize]>, gains: Option<&[f32]>) -> Option<PathBuf> {
    Some(share_dir().join(share_key(p, keep, gains)).join(p.file_name()?))
}

/// Убрать копии старше суток и лишние сверх пяти (новые остаются).
pub fn clean_share(keep: Option<&Path>) {
    let _guard = SHARE_FILES.lock().unwrap_or_else(|e| e.into_inner());
    clean_dir(&share_dir(), SHARE_MAX, keep);
}

/// Убрать из `root` папки старше суток и лишние сверх `max` (новые остаются).
fn clean_dir(root: &Path, max: usize, keep: Option<&Path>) {
    let Ok(rd) = std::fs::read_dir(root) else { return };
    let now = SystemTime::now();
    let mut dirs: Vec<(SystemTime, PathBuf)> = rd
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| (e.metadata().and_then(|m| m.modified()).unwrap_or(now), e.path()))
        .collect();
    dirs.sort_by(|a, b| b.0.cmp(&a.0));
    for (k, (t, d)) in dirs.iter().enumerate() {
        let old = now.duration_since(*t).unwrap_or_default() > SHARE_KEEP;
        if (old || k >= max) && keep.is_none_or(|x| !x.starts_with(d)) {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

/// Путь, который отдать другой программе: копия с одной дорожкой (сделать, если её нет)
/// или сам клип, если звуковая дорожка у него одна.
fn share_file(app: &AppHandle, p: &Path, keep: Option<&[usize]>, gains: Option<&[f32]>) -> Res<PathBuf> {
    if !p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")) {
        return Ok(p.to_path_buf());
    }
    let info = match mux::clip_info(p) {
        Ok(info) => info,
        Err(_) if keep.is_none() && gains.is_none() => return Ok(p.to_path_buf()),
        Err(e) => return Err(format!("{e:#}")),
    };
    if !needs_one_track(info.audio_tracks, keep, gains) {
        return Ok(p.to_path_buf());
    }
    let _guard = SHARE_FILES.lock().unwrap_or_else(|e| e.into_inner());
    let dst = share_path(p, keep, gains).ok_or("нет имени файла")?;
    if dst.exists() {
        return Ok(dst);
    }
    let dir = dst.parent().ok_or("нет папки")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{e:#}"))?;
    let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    if !storage::enough_space(winutil::free_space(dir), size) {
        return Err(format!("Мало места на диске {} для копии", storage::drive_name(dir)));
    }
    CANCEL.store(false, Ordering::SeqCst);
    let t = std::time::Instant::now();
    let mut emit = progress(app);
    mux::one_track_selected(p, &dst, keep, gains, &mut emit, &CANCEL).map_err(|e| {
        let _ = std::fs::remove_dir_all(dir);
        format!("{e:#}")
    })?;
    log(format!("копия с одной дорожкой для отправки за {:.1} с: {}", t.elapsed().as_secs_f64(), dst.display()));
    clean_dir(&share_dir(), SHARE_MAX, Some(&dst));
    Ok(dst)
}

/// Подготовить файл для отправки; возвращает его путь (интерфейсу — чтобы знать, что готово).
#[tauri::command]
pub async fn share_copy(app: AppHandle, path: String, audio_keep: Option<Vec<usize>>, audio_gains: Option<Vec<f32>>) -> Res<String> {
    let p = checked_path(&app, &path)?;
    blocking(move || share_file(&app, &p, audio_keep.as_deref(), audio_gains.as_deref()).map(|d| d.to_string_lossy().into_owned())).await
}

/// «Копировать»: в буфер обмена кладётся файл с одной дорожкой.
#[tauri::command]
pub async fn copy_clip(app: AppHandle, path: String, audio_keep: Option<Vec<usize>>, audio_gains: Option<Vec<f32>>) -> Res<()> {
    let p = checked_path(&app, &path)?;
    blocking(move || {
        let f = share_file(&app, &p, audio_keep.as_deref(), audio_gains.as_deref())?;
        winutil::copy_file_to_clipboard(&f).map_err(|e| format!("{e:#}"))
    })
    .await
}

// ---------- отрезок или монтаж для отправки ----------

/// Что вырезать для отправки: куски клипа, дорожки с громкостью и качество (None — как есть).
#[derive(Clone, Copy)]
struct Cut<'a> {
    pieces: &'a [(f64, f64)],
    keep: Option<&'a [usize]>,
    gains: Option<&'a [f32]>,
    quality: Option<&'a str>,
}

impl Cut<'_> {
    fn key(&self, p: &Path) -> String {
        let mut h = std::hash::DefaultHasher::new();
        share_key(p, self.keep, self.gains).hash(&mut h);
        self.pieces.iter().map(|(s, e)| (s.to_bits(), e.to_bits())).collect::<Vec<_>>().hash(&mut h);
        self.quality.hash(&mut h);
        format!("{:016x}", h.finish())
    }

    /// Имя — как у сохранённого отрезка: если файл бросят в папку с оригиналом,
    /// проводник не предложит заменить им сам клип.
    fn path(&self, root: &Path, p: &Path) -> Option<PathBuf> {
        let what = if self.pieces.len() > 1 { "монтаж" } else { "отрезок" };
        let name = format!("{} ({what}).mp4", p.file_stem()?.to_string_lossy());
        Some(root.join(self.key(p)).join(name))
    }

    fn check(&self) -> Res<()> {
        if self.pieces.is_empty() {
            return Err("нечего копировать: не выбран ни один кусок".into());
        }
        if self.pieces.iter().any(|(s, e)| !s.is_finite() || !e.is_finite() || e <= s) {
            return Err("конец отрезка раньше начала".into());
        }
        Ok(())
    }

    fn save(&self, p: &Path, dst: &Path, progress: &mut dyn FnMut(f64)) -> anyhow::Result<()> {
        // одна дорожка: плееры и мессенджеры играют только первую
        let audio = ExportAudio { keep: self.keep, gains: self.gains, mixdown: true };
        match self.pieces {
            [(start, end)] => clips::trim_into(p, dst, *start, *end, audio, self.quality, progress, &CANCEL).map(|_| ()),
            many => crate::montage::save(p, dst, many, audio, self.quality, progress).map(|_| ()),
        }
    }
}

/// Вырезать во временную папку `root` (или взять уже готовый файл, если ничего не менялось).
fn share_cut(root: &Path, p: &Path, cut: &Cut, progress: &mut dyn FnMut(f64)) -> Res<PathBuf> {
    if !p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")) {
        return Err("отрезок можно вырезать только из видео".into());
    }
    cut.check()?;
    let _guard = SHARE_FILES.lock().unwrap_or_else(|e| e.into_inner());
    let dst = cut.path(root, p).ok_or("нет имени файла")?;
    if dst.exists() {
        return Ok(dst);
    }
    let dir = dst.parent().ok_or("нет папки")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{e:#}"))?;
    let fail = |e: String| {
        let _ = std::fs::remove_dir_all(dir);
        e
    };
    let secs: f64 = cut.pieces.iter().map(|(s, e)| e - s).sum();
    // вдвое: пока оглавление переставляется в начало, на диске лежат обе копии
    let expected = storage::trim_expected_for(p, 0.0, secs, cut.quality).saturating_mul(2);
    if !storage::enough_space(winutil::free_space(dir), expected) {
        return Err(fail(format!("Мало места на диске {} для копии", storage::drive_name(dir))));
    }
    CANCEL.store(false, Ordering::SeqCst);
    let t = std::time::Instant::now();
    cut.save(p, &dst, progress).map_err(|e| {
        let e = format!("{e:#}");
        if e != "отменено" {
            log(format!("отрезок для отправки: {e}"));
        }
        fail(e)
    })?;
    log(format!(
        "отрезок для отправки ({} шт., {secs:.1} с, качество {}) за {:.1} с: {}",
        cut.pieces.len(),
        cut.quality.unwrap_or("оригинал"),
        t.elapsed().as_secs_f64(),
        dst.display()
    ));
    clean_dir(root, SHARE_MAX, Some(&dst));
    Ok(dst)
}

async fn cut_for_sharing(
    app: AppHandle,
    path: String,
    pieces: Vec<(f64, f64)>,
    keep: Option<Vec<usize>>,
    gains: Option<Vec<f32>>,
    quality: Option<String>,
    clipboard: bool,
) -> Res<String> {
    let p = checked_path(&app, &path)?;
    blocking(move || {
        let cut = Cut { pieces: &pieces, keep: keep.as_deref(), gains: gains.as_deref(), quality: quality.as_deref().filter(|q| *q != "original") };
        let f = share_cut(&share_dir(), &p, &cut, &mut progress(&app))?;
        if clipboard {
            winutil::copy_file_to_clipboard(&f).map_err(|e| format!("{e:#}"))?;
        }
        Ok(f.to_string_lossy().into_owned())
    })
    .await
}

/// «Копировать» с выделением: вырезанный отрезок (один кусок) или монтаж (несколько) — в буфер
/// обмена файлом с одной дорожкой. В папке клипов ничего не появляется. Возвращает путь к файлу.
#[tauri::command]
pub async fn copy_trim(
    app: AppHandle,
    path: String,
    pieces: Vec<(f64, f64)>,
    audio_keep: Option<Vec<usize>>,
    audio_gains: Option<Vec<f32>>,
    quality: Option<String>,
) -> Res<String> {
    cut_for_sharing(app, path, pieces, audio_keep, audio_gains, quality, true).await
}

/// То же без буфера обмена — для перетаскивания в другую программу (`start_drag`).
#[tauri::command]
pub async fn share_trim(
    app: AppHandle,
    path: String,
    pieces: Vec<(f64, f64)>,
    audio_keep: Option<Vec<usize>>,
    audio_gains: Option<Vec<f32>>,
    quality: Option<String>,
) -> Res<String> {
    cut_for_sharing(app, path, pieces, audio_keep, audio_gains, quality, false).await
}

// ---------- дорожки для плеера ----------

/// Звуковые дорожки клипа отдельными файлами: `<video>` играет только первую, а плеер
/// должен звучать как сохранённый отрезок — с выключенными дорожками и их громкостью.
pub fn tracks_dir() -> PathBuf {
    std::env::temp_dir().join("Clipback").join("tracks")
}

/// Файлы .m4a дорожек `tracks` (номера в клипе), в том же порядке. Делаются один раз на
/// версию клипа (копирование без перекодирования — доли секунды), хранятся сутки.
#[tauri::command]
pub async fn preview_tracks(app: AppHandle, path: String, tracks: Vec<usize>) -> Res<Vec<String>> {
    let p = checked_path(&app, &path)?;
    blocking(move || {
        static PREVIEW_FILES: Mutex<()> = Mutex::new(());
        let _guard = PREVIEW_FILES.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tracks_dir().join(share_key(&p, None, None));
        let mut out = Vec::new();
        for i in tracks {
            let f = dir.join(format!("{i}.m4a"));
            if !f.exists() {
                mux::extract_audio(&p, &f, i).map_err(|e| format!("{e:#}"))?;
            }
            out.push(f.to_string_lossy().into_owned());
        }
        clean_dir(&tracks_dir(), 8, Some(&dir));
        Ok(out)
    })
    .await
}

/// Что можно отдать перетаскиванием: клип из папки клипов или его готовая копия для отправки.
pub fn drag_path(app: &AppHandle, path: &str) -> Res<PathBuf> {
    let p = Path::new(path);
    if let Ok(inside) = clips::ensure_inside(&share_dir(), p) {
        if inside.is_file() {
            return Ok(inside);
        }
    }
    clips::ensure_inside(&out_dir(app), p).map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_copy_is_keyed_by_clip_selection_and_volumes() {
        let dir = std::env::temp_dir().join("clipback-share-test");
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.mp4");
        std::fs::write(&a, b"one").unwrap();
        let k1 = share_key(&a, None, None);
        assert_eq!(k1, share_key(&a, None, None), "та же копия — без повторной работы");
        assert_ne!(k1, share_key(&a, None, Some(&[1.0, 1.0, 0.5])), "другая громкость — другая копия");
        assert_ne!(k1, share_key(&a, Some(&[]), None));
        assert_ne!(share_key(&a, Some(&[0]), None), share_key(&a, Some(&[1]), None));
        std::fs::write(&a, b"changed").unwrap();
        assert_ne!(k1, share_key(&a, None, None), "клип изменился (обрезали) — копия заново");
        let p = share_path(&a, None, None).unwrap();
        assert_eq!(p.file_name().unwrap(), "a.mp4", "получатель видит имя оригинала");
        assert!(p.starts_with(share_dir()));
    }

    #[test]
    fn cut_copy_is_keyed_by_pieces_and_quality() {
        let p = Path::new("G:\\Клипы\\Battlefield 6.mp4");
        let whole = Cut { pieces: &[(1.0, 5.0)], keep: None, gains: None, quality: None };
        let k = whole.key(p);
        assert_eq!(k, Cut { ..whole }.key(p), "тот же отрезок — готовый файл");
        assert_ne!(k, share_key(p, None, None), "отрезок — не копия всего клипа");
        for other in [
            Cut { pieces: &[(1.0, 5.1)], ..whole },
            Cut { pieces: &[(1.0, 2.0), (3.0, 5.0)], ..whole },
            Cut { quality: Some("discord:10"), ..whole },
            Cut { keep: Some(&[0]), ..whole },
            Cut { gains: Some(&[0.5]), ..whole },
        ] {
            assert_ne!(k, other.key(p), "{:?} {:?}", other.pieces, other.quality);
        }
        // куски не склеиваются в одинаковый набор чисел
        assert_ne!(Cut { pieces: &[(1.0, 2.0), (3.0, 4.0)], ..whole }.key(p), Cut { pieces: &[(1.0, 2.0), (3.0, 4.5)], ..whole }.key(p));

        let name = |c: &Cut| c.path(&share_dir(), p).unwrap().file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(name(&whole), "Battlefield 6 (отрезок).mp4");
        assert_eq!(name(&Cut { pieces: &[(1.0, 2.0), (3.0, 4.0)], ..whole }), "Battlefield 6 (монтаж).mp4");
        assert!(whole.path(&share_dir(), p).unwrap().starts_with(share_dir()));
    }

    /// Клип на 4 с с двумя дорожками в своей временной папке: (папка, клип, корень для копий).
    fn cut_fixture(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("clipback-cut-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (src, root) = (dir.join("игра.mp4"), dir.join("share"));
        let fixture = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=4", "-f", "lavfi", "-i", "sine=440:r=48000:d=4"])
            .args(["-f", "lavfi", "-i", "sine=660:r=48000:d=4", "-map", "0:v", "-map", "1:a", "-map", "2:a", "-c:v", "libx264", "-bf", "0"])
            .args(["-g", "30", "-c:a", "aac", "-ac", "2"])
            .arg(&src)
            .output()
            .unwrap();
        assert!(fixture.status.success(), "{}", String::from_utf8_lossy(&fixture.stderr));
        mux::write_track_names(&src, &["Микрофон".into(), "Discord".into()]).unwrap();
        (dir, src, root)
    }

    /// Копия готова: одна дорожка, 2 с, оглавление в начале, рядом ничего лишнего, второй раз не режется.
    fn check_cut(root: &Path, src: &Path, cut: &Cut) {
        let mut last = 0.0;
        let f = share_cut(root, src, cut, &mut |x| {
            assert!(x >= last, "ход работы пошёл назад");
            last = x;
        })
        .unwrap();
        assert_eq!(last, 1.0);
        let info = mux::clip_info(&f).unwrap();
        assert_eq!(info.audio_tracks, 1, "{f:?}");
        assert!((info.duration - 2.0).abs() < 0.1, "{}", info.duration);
        let b = std::fs::read(&f).unwrap();
        let at = |tag: &[u8]| b.windows(4).position(|w| w == tag).unwrap();
        assert!(at(b"moov") < at(b"mdat"), "оглавление не в начале: {f:?}");
        assert_eq!(std::fs::read_dir(f.parent().unwrap()).unwrap().count(), 1, "остались временные файлы");
        assert_eq!(share_cut(root, src, cut, &mut |_| panic!("вырезано заново")).unwrap(), f);
    }

    /// Отмена на полпути: ни файла, ни папки.
    fn check_cancel(root: &Path, src: &Path, cut: &Cut) {
        let e = share_cut(root, src, cut, &mut |_| cancel_export()).unwrap_err();
        CANCEL.store(false, Ordering::SeqCst);
        assert_eq!(e, "отменено");
        assert!(!cut.path(root, src).unwrap().parent().unwrap().exists());
    }

    /// Без перекодирования видео — видеокарта не нужна.
    #[test]
    #[ignore = "нужен ffmpeg"]
    fn plain_cut_for_sharing() {
        let (dir, src, root) = cut_fixture("plain");
        let original = std::fs::read(&src).unwrap();
        let cut = Cut { pieces: &[(1.0, 3.0)], keep: None, gains: None, quality: None };
        check_cut(&root, &src, &cut);
        check_cancel(&root, &src, &Cut { pieces: &[(0.0, 3.5)], ..cut });
        assert_eq!(std::fs::read(&src).unwrap(), original, "исходник не тронут");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "нужны ffmpeg и аппаратный кодировщик"]
    fn montage_cut_for_sharing() {
        let (dir, src, root) = cut_fixture("montage");
        check_cut(&root, &src, &Cut { pieces: &[(0.0, 1.0), (2.0, 3.0)], keep: None, gains: None, quality: Some("low") });
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Отмена посреди кодирования, обычная и в монтаже. До 0.6 она изредка роняла весь процесс
    /// (см. `RELEASE_DELAY` в `core/src/encoder.rs`). Отменяем подряд: закрытые кодировщики ещё
    /// лежат в памяти, и новым это мешать не должно; в конце ждём, пока их освободят.
    #[test]
    #[ignore = "нужны ffmpeg и аппаратный кодировщик"]
    fn cancel_while_encoding() {
        let (dir, src, root) = cut_fixture("cancel");
        for _ in 0..10 {
            for pieces in [&[(0.0, 3.5)][..], &[(0.0, 1.0), (2.0, 3.0)][..]] {
                check_cancel(&root, &src, &Cut { pieces, keep: None, gains: None, quality: Some("low") });
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(4));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bad_pieces_are_refused() {
        let cut = |pieces| Cut { pieces, keep: None, gains: None, quality: None };
        assert!(cut(&[(0.0, 1.0)]).check().is_ok());
        assert!(cut(&[]).check().is_err());
        assert!(cut(&[(2.0, 1.0)]).check().is_err());
        assert!(cut(&[(0.0, 1.0), (f64::NAN, 2.0)]).check().is_err());
    }

    #[test]
    fn share_single_track_respects_selection_and_gain() {
        assert!(!needs_one_track(1, None, None));
        assert!(!needs_one_track(1, Some(&[0]), Some(&[1.0])));
        assert!(needs_one_track(1, Some(&[]), None));
        assert!(needs_one_track(1, None, Some(&[0.5])));
        assert!(needs_one_track(1, None, Some(&[0.0])));
    }
}
