//! Уведомление в углу экрана: своё окно Windows с попиксельной прозрачностью, как значок записи
//! (`indicator`), а не ещё одна страница WebView2. Рисует процессор (Direct2D без видеокарты):
//! у игры ничего не отнимается. Фокус окно не забирает, клики проходят насквозь, в запись
//! и на скриншоты оно не попадает.

use crate::log;
use std::cell::RefCell;
use std::time::Instant;
use windows::core::{w, Result, HSTRING};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT,
    D2D_RECT_F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1GeometrySink, ID2D1StrokeStyle, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE,
    D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_LINE_JOIN_ROUND, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES,
    D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextLayout, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_TEXT_METRICS,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, KillTimer, RegisterClassW, SetTimer, SetWindowDisplayAffinity, UpdateLayeredWindow, ULW_ALPHA,
    WDA_EXCLUDEFROMCAPTURE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_POPUP,
};
use windows_numerics::Vector2;

// ---------- вид (размеры — в точках при масштабе 100 %) ----------

const WIDTH: f32 = 348.0;
/// От края экрана до карточки.
const MARGIN: f32 = 26.0;
const RADIUS: f32 = 8.0;
const PAD_X: f32 = 15.0;
const PAD_Y: f32 = 11.0;
const ICON: f32 = 20.0;
const GAP: f32 = 12.0;
const TITLE: TextStyle = TextStyle { size: 13.0, line: 19.0, weight: DWRITE_FONT_WEIGHT_SEMI_BOLD };
const SUB: TextStyle = TextStyle { size: 12.0, line: 17.0, weight: DWRITE_FONT_WEIGHT_NORMAL };
/// Строк во второй части. У ошибки — на одну больше: в конце обычно и сказано, что делать.
const SUB_LINES: u32 = 2;
const SUB_LINES_ERROR: u32 = 3;

const BACK: D2D1_COLOR_F = rgb(0x202125, 0.97);
const LINE: D2D1_COLOR_F = rgb(0xffffff, 0.07);
const TEXT: D2D1_COLOR_F = rgb(0xededef, 1.0);
const TEXT_SUB: D2D1_COLOR_F = rgb(0x8b8f97, 1.0);
const ACCENT: D2D1_COLOR_F = rgb(0x4da8ff, 1.0);
const ERROR: D2D1_COLOR_F = rgb(0xe5484d, 1.0);

struct TextStyle {
    size: f32,
    line: f32,
    weight: DWRITE_FONT_WEIGHT,
}

const fn rgb(c: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: (c >> 16 & 255) as f32 / 255.0, g: (c >> 8 & 255) as f32 / 255.0, b: (c & 255) as f32 / 255.0, a }
}

/// Значок 24×24 — те же рисунки, что в интерфейсе (`ICONS` в app.js).
struct Icon {
    paths: &'static [&'static str],
    /// (x, y, радиус, закрашен)
    circles: &'static [(f32, f32, f32, bool)],
}

fn icon(name: &str) -> Icon {
    const RING: (f32, f32, f32, bool) = (12.0, 12.0, 9.0, false);
    match name {
        "replay" => Icon { paths: &["M3 12a9 9 0 1 0 3-6.7", "M3 4v5h5"], circles: &[] },
        "camera" => Icon { paths: &["M4 8h3l2-3h6l2 3h3v11H4z"], circles: &[(12.0, 13.0, 3.5, false)] },
        "trash" => Icon { paths: &["M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13"], circles: &[] },
        "rec" => Icon { paths: &[], circles: &[RING, (12.0, 12.0, 4.0, true)] },
        "error" => Icon { paths: &["M12 8v5M12 16h.01"], circles: &[RING] },
        _ => Icon { paths: &["M12 8h.01M11 12h1v5h1"], circles: &[RING] },
    }
}

/// Кусок контура. Понимаем только то, что есть в наших значках: M, L, H, V, A, Z.
#[derive(Debug, PartialEq, Clone, Copy)]
enum Seg {
    Move(f32, f32),
    Line(f32, f32),
    Arc { r: f32, large: bool, sweep: bool, x: f32, y: f32 },
    Close,
}

fn parse_path(d: &str) -> Vec<Seg> {
    let b = d.as_bytes();
    let mut i = 0;
    // число: знак, цифры, одна точка; следующее может начаться сразу («3-6.7», «h.01»)
    let num = |i: &mut usize| {
        while *i < b.len() && matches!(b[*i], b' ' | b',') {
            *i += 1;
        }
        let from = *i;
        let mut dot = false;
        while *i < b.len() {
            match b[*i] {
                b'-' if *i == from => {}
                b'.' if !dot => dot = true,
                b'0'..=b'9' => {}
                _ => break,
            }
            *i += 1;
        }
        d[from..*i].parse::<f32>().unwrap_or(0.0)
    };
    let (mut x, mut y, mut start) = (0.0, 0.0, (0.0, 0.0));
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i];
        i += 1;
        let (ox, oy) = if c.is_ascii_lowercase() { (x, y) } else { (0.0, 0.0) };
        match c.to_ascii_uppercase() {
            b'M' | b'L' => {
                (x, y) = (ox + num(&mut i), oy + num(&mut i));
                if c.eq_ignore_ascii_case(&b'M') {
                    start = (x, y);
                    out.push(Seg::Move(x, y));
                } else {
                    out.push(Seg::Line(x, y));
                }
            }
            b'H' => {
                x = ox + num(&mut i);
                out.push(Seg::Line(x, y));
            }
            b'V' => {
                y = oy + num(&mut i);
                out.push(Seg::Line(x, y));
            }
            b'A' => {
                let (r, _, _) = (num(&mut i), num(&mut i), num(&mut i));
                let (large, sweep) = (num(&mut i) != 0.0, num(&mut i) != 0.0);
                (x, y) = (ox + num(&mut i), oy + num(&mut i));
                out.push(Seg::Arc { r, large, sweep, x, y });
            }
            b'Z' => {
                (x, y) = start;
                out.push(Seg::Close);
            }
            _ => {}
        }
    }
    out
}

// ---------- рисование ----------

/// Готовая картинка: BGRA с умноженной альфой — в таком виде её ждёт UpdateLayeredWindow.
struct Picture {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    size: SIZE,
    #[cfg(test)]
    bits: *const u8,
}

impl Picture {
    fn new(size: SIZE) -> Result<Picture> {
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.cx,
                biHeight: -size.cy, // сверху вниз
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            match CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bmp) => Ok(Picture {
                    dc,
                    bmp,
                    old: SelectObject(dc, bmp.into()),
                    size,
                    #[cfg(test)]
                    bits: bits as _,
                }),
                Err(e) => {
                    let _ = DeleteDC(dc);
                    Err(e)
                }
            }
        }
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

struct Fonts {
    factory: IDWriteFactory,
    family: HSTRING,
}

impl Fonts {
    fn new() -> Result<Fonts> {
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            // шрифт интерфейса; в Windows 10 его нет — там обычный Segoe UI
            let mut all = None;
            factory.GetSystemFontCollection(&mut all, false)?;
            let (mut i, mut found) = (0, windows::core::BOOL(0));
            if let Some(all) = all {
                all.FindFamilyName(w!("Segoe UI Variable Text"), &mut i, &mut found)?;
            }
            let family = if found.as_bool() { "Segoe UI Variable Text" } else { "Segoe UI" };
            Ok(Fonts { factory, family: family.into() })
        }
    }

    /// Текст не шире `width` и не выше `lines` строк; что не поместилось — многоточием.
    /// Возвращает и высоту получившегося.
    fn layout(&self, text: &str, style: &TextStyle, width: f32, lines: u32) -> Result<(IDWriteTextLayout, f32)> {
        // переводы строк в сообщениях об ошибках ломали бы вёрстку
        let text: Vec<u16> = text.trim().chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().encode_utf16().collect();
        unsafe {
            let f = self.factory.CreateTextFormat(
                &self.family,
                None,
                style.weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                style.size,
                w!("ru-RU"),
            )?;
            f.SetWordWrapping(if lines == 1 { DWRITE_WORD_WRAPPING_NO_WRAP } else { DWRITE_WORD_WRAPPING_WRAP })?;
            // базовая линия Segoe UI: 1,079 размера сверху, 1,33 — вся высота букв
            let baseline = (style.line - 1.33 * style.size) / 2.0 + 1.079 * style.size;
            f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, style.line, baseline)?;
            let dots = self.factory.CreateEllipsisTrimmingSign(&f)?;
            f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &dots)?;
            let l = self.factory.CreateTextLayout(&text, &f, width, style.line * lines as f32 + 0.5)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)?;
            Ok((l, style.line * m.lineCount.clamp(1, lines) as f32))
        }
    }
}

fn render(title: &str, sub: &str, icon_name: &str, scale: f32) -> Result<Picture> {
    let error = icon_name == "error";
    let fonts = Fonts::new()?;
    let width = WIDTH - PAD_X * 2.0 - ICON - GAP;
    let (title, title_h) = fonts.layout(title, &TITLE, width, 1)?;
    let sub = if sub.trim().is_empty() { None } else { Some(fonts.layout(sub, &SUB, width, if error { SUB_LINES_ERROR } else { SUB_LINES })?) };
    let text_h = title_h + sub.as_ref().map_or(0.0, |s| s.1);
    let height = text_h.max(ICON) + PAD_Y * 2.0;

    let px = |v: f32| (v * scale).round() as i32;
    let size = SIZE { cx: px(WIDTH), cy: px(height) };
    let pic = Picture::new(size)?;
    unsafe {
        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let rt = d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0 * scale,
            dpiY: 96.0 * scale,
            ..Default::default()
        })?;
        rt.BindDC(pic.dc, &RECT { left: 0, top: 0, right: size.cx, bottom: size.cy })?;
        rt.BeginDraw();
        rt.Clear(None);
        // ClearType на прозрачном окне портит альфу — только оттенки серого
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

        let brush = |c: D2D1_COLOR_F| rt.CreateSolidColorBrush(&c, None);
        // рамка — ровно один пиксель экрана при любом масштабе
        let hair = 1.0 / scale;
        let card = |inset: f32| D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left: inset, top: inset, right: size.cx as f32 / scale - inset, bottom: size.cy as f32 / scale - inset },
            radiusX: RADIUS - inset,
            radiusY: RADIUS - inset,
        };
        rt.FillRoundedRectangle(&card(0.0), &brush(BACK)?);
        rt.DrawRoundedRectangle(&card(hair / 2.0), &brush(LINE)?, hair, None);

        draw_icon(&d2d, &rt, &icon(icon_name), (PAD_X, (height - ICON) / 2.0), if error { ERROR } else { ACCENT })?;

        let (x, mut y) = (PAD_X + ICON + GAP, (height - text_h) / 2.0);
        rt.DrawTextLayout(Vector2 { X: x, Y: y }, &title, &brush(TEXT)?, D2D1_DRAW_TEXT_OPTIONS_NONE);
        y += title_h;
        if let Some((l, _)) = &sub {
            rt.DrawTextLayout(Vector2 { X: x, Y: y }, l, &brush(TEXT_SUB)?, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
        rt.EndDraw(None, None)?;
    }
    Ok(pic)
}

unsafe fn draw_icon(d2d: &ID2D1Factory, rt: &ID2D1DCRenderTarget, icon: &Icon, at: (f32, f32), color: D2D1_COLOR_F) -> Result<()> {
    let k = ICON / 24.0;
    let p = |x: f32, y: f32| Vector2 { X: at.0 + x * k, Y: at.1 + y * k };
    let brush = rt.CreateSolidColorBrush(&color, None)?;
    let round: ID2D1StrokeStyle = d2d.CreateStrokeStyle(
        &D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 1.0,
            ..Default::default()
        },
        None,
    )?;
    for &(x, y, r, filled) in icon.circles {
        let e = D2D1_ELLIPSE { point: p(x, y), radiusX: r * k, radiusY: r * k };
        if filled {
            rt.FillEllipse(&e, &brush);
        } else {
            rt.DrawEllipse(&e, &brush, 2.0 * k, None);
        }
    }
    for d in icon.paths {
        let g = d2d.CreatePathGeometry()?;
        let sink: ID2D1GeometrySink = g.Open()?;
        let mut open = false;
        for s in parse_path(d) {
            match s {
                Seg::Move(x, y) => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    sink.BeginFigure(p(x, y), D2D1_FIGURE_BEGIN_HOLLOW);
                    open = true;
                }
                Seg::Line(x, y) => sink.AddLine(p(x, y)),
                Seg::Arc { r, large, sweep, x, y } => sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: p(x, y),
                    size: D2D_SIZE_F { width: r * k, height: r * k },
                    rotationAngle: 0.0,
                    sweepDirection: if sweep { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE },
                    arcSize: if large { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                }),
                Seg::Close => {
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    open = false;
                }
            }
        }
        if open {
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        sink.Close()?;
        rt.DrawGeometry(&g, &brush, 2.0 * k, &round);
    }
    Ok(())
}

// ---------- окно ----------

const FADE_IN_MS: u64 = 200;
const FADE_OUT_MS: u64 = 150;
/// Сколько уведомление видно до начала угасания.
const SHOW_MS: u64 = 3200;
/// При появлении карточка съезжает сверху на столько точек.
const SLIDE: f32 = 8.0;
const TIMER: usize = 1;

/// Вид в данный момент: прозрачность, сдвиг вверх и когда рисовать следующий кадр.
#[derive(Debug, PartialEq, Clone, Copy)]
struct Frame {
    alpha: u8,
    up: f32,
    next_ms: u32,
}

/// None — время вышло, пора прятать.
fn frame_at(ms: u64) -> Option<Frame> {
    const TICK: u32 = 15;
    if ms < FADE_IN_MS {
        // быстро в начале, мягко в конце
        let left = (1.0 - ms as f32 / FADE_IN_MS as f32).powi(3);
        return Some(Frame { alpha: ((1.0 - left) * 255.0) as u8, up: SLIDE * left, next_ms: TICK });
    }
    if ms < SHOW_MS {
        return Some(Frame { alpha: 255, up: 0.0, next_ms: (SHOW_MS - ms) as u32 });
    }
    let t = (ms - SHOW_MS) as f32 / FADE_OUT_MS as f32;
    (t < 1.0).then_some(Frame { alpha: ((1.0 - t) * 255.0) as u8, up: 0.0, next_ms: TICK })
}

struct Shown {
    pic: Picture,
    pos: POINT,
    scale: f32,
    since: Instant,
}

struct Window {
    hwnd: HWND,
    /// Картинка живёт, только пока уведомление на экране.
    shown: Option<Shown>,
}

thread_local! {
    // окно и его таймер — только в главном потоке
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_TIMER && w.0 == TIMER {
        WINDOW.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut() {
                if let Some(win) = g.as_mut() {
                    win.step();
                }
            }
        });
        return LRESULT(0);
    }
    DefWindowProcW(h, m, w, l)
}

impl Window {
    fn create() -> Result<Window> {
        unsafe {
            let inst = GetModuleHandleW(None)?;
            let class = w!("ClipbackToast");
            let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: inst.into(), lpszClassName: class, ..Default::default() };
            RegisterClassW(&wc);
            let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let hwnd = CreateWindowExW(ex, class, w!("Clipback — уведомление"), WS_POPUP, 0, 0, 1, 1, None, None, Some(inst.into()), None)?;
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
            Ok(Window { hwnd, shown: None })
        }
    }

    fn show(&mut self, s: Shown) {
        self.shown = Some(s);
        // сначала первый кадр (ещё прозрачный), потом показ — старая картинка не мелькнёт
        self.step();
        crate::winutil::show_no_activate(self.hwnd.0 as isize);
    }

    /// Нарисовать текущий кадр и завести таймер на следующий.
    fn step(&mut self) {
        let Some(s) = &self.shown else { return };
        let frame = frame_at(s.since.elapsed().as_millis() as u64);
        let Some(f) = frame else {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER);
            }
            crate::winutil::hide(self.hwnd.0 as isize);
            self.shown = None;
            return;
        };
        let pos = POINT { x: s.pos.x, y: s.pos.y - (f.up * s.scale).round() as i32 };
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: f.alpha, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
        unsafe {
            let r = UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&pos),
                Some(&s.pic.size),
                Some(s.pic.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            if let Err(e) = r {
                log(format!("уведомление: {e}"));
            }
            SetTimer(Some(self.hwnd), TIMER, f.next_ms, None);
        }
    }
}

/// Основной монитор: левый верхний угол, ширина в пикселях и масштаб.
#[derive(Clone, Copy, Debug)]
pub struct Screen {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub scale: f32,
}

fn place(screen: Screen, width: i32) -> POINT {
    let margin = (MARGIN * screen.scale).round() as i32;
    POINT { x: screen.x + screen.width - width - margin, y: screen.y + margin }
}

/// Показать уведомление (новое заменяет старое). Вызывать из главного потока:
/// там очередь сообщений, без неё не пойдёт таймер.
pub fn show(title: &str, sub: &str, icon: &str, screen: Screen) {
    let r = render(title, sub, icon, screen.scale).and_then(|pic| {
        WINDOW.with(|c| {
            let mut g = c.borrow_mut();
            if g.is_none() {
                *g = Some(Window::create()?);
            }
            if let Some(win) = g.as_mut() {
                win.show(Shown { pos: place(screen, pic.size.cx), pic, scale: screen.scale, since: Instant::now() });
            }
            Ok(())
        })
    });
    if let Err(e) = r {
        log(format!("уведомление не показано: {e}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels(p: &Picture) -> &[u8] {
        unsafe { std::slice::from_raw_parts(p.bits, (p.size.cx * p.size.cy * 4) as usize) }
    }

    #[test]
    fn icon_paths_are_parsed() {
        assert_eq!(
            parse_path("M3 12a9 9 0 1 0 3-6.7"),
            [Seg::Move(3.0, 12.0), Seg::Arc { r: 9.0, large: true, sweep: false, x: 6.0, y: 5.3 }]
        );
        assert_eq!(parse_path("M12 8h.01M4 7V4h6z"), [
            Seg::Move(12.0, 8.0),
            Seg::Line(12.01, 8.0),
            Seg::Move(4.0, 7.0),
            Seg::Line(4.0, 4.0),
            Seg::Line(10.0, 4.0),
            Seg::Close
        ]);
    }

    #[test]
    fn fades_in_holds_and_hides() {
        assert_eq!(frame_at(0), Some(Frame { alpha: 0, up: SLIDE, next_ms: 15 }));
        // на месте — ни одного лишнего пробуждения до начала угасания
        assert_eq!(frame_at(FADE_IN_MS), Some(Frame { alpha: 255, up: 0.0, next_ms: 3000 }));
        assert!(frame_at(SHOW_MS + 100).is_some_and(|f| f.alpha < 120));
        assert_eq!(frame_at(SHOW_MS + FADE_OUT_MS), None);
    }

    #[test]
    fn sits_in_the_corner_of_the_primary_monitor() {
        let p = place(Screen { x: 0, y: 0, width: 2560, scale: 1.0 }, 348);
        assert_eq!((p.x, p.y), (2560 - 348 - 26, 26));
        let p = place(Screen { x: -100, y: 50, width: 3840, scale: 1.5 }, 522);
        assert_eq!((p.x, p.y), (-100 + 3840 - 522 - 39, 89));
    }

    #[test]
    fn card_grows_with_text_and_scale() {
        let long = "Параметры → Конфиденциальность → Микрофон: включите доступ для классических приложений";
        let h = |sub: &str, icon: &str, scale: f32| render("Заголовок", sub, icon, scale).unwrap().size;
        let one = h("1:59", "replay", 1.0);
        let two = h(long, "replay", 1.0);
        assert_eq!((one.cx, one.cy), (348, 58));
        assert_eq!(two.cy, 58 + 17);
        // сколько бы текста ни было, карточка не растёт дальше двух строк, у ошибки — трёх
        let endless = long.repeat(5);
        assert_eq!(h(&endless, "replay", 1.0).cy, two.cy);
        assert_eq!(h(&endless, "error", 1.0).cy, two.cy + 17);
        assert_eq!((h("", "replay", 1.0).cx, h("", "replay", 1.0).cy), (348, 42));
        let big = h("1:59", "replay", 2.0);
        assert_eq!((big.cx, big.cy), (696, 116));
    }

    #[test]
    fn pixels_are_premultiplied() {
        let p = render("Повтор сохранён", "1:59 · Battlefield 6", "replay", 1.25).unwrap();
        let px = pixels(&p);
        assert_eq!(&px[..4], &[0, 0, 0, 0], "угол скруглён — прозрачный");
        // ни один канал не ярче своей альфы, иначе UpdateLayeredWindow рисует мусор
        assert!(px.as_chunks::<4>().0.iter().all(|c| c[0] <= c[3] && c[1] <= c[3] && c[2] <= c[3]));
        let mid = ((p.size.cy / 2 * p.size.cx + p.size.cx - 20) * 4) as usize;
        assert_eq!(px[mid + 3], 247, "подложка почти непрозрачная");
    }

    /// Настоящее окно — за краем экрана, чтобы никому не мешать.
    #[test]
    fn window_never_takes_focus_and_hides_itself() {
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, GetForegroundWindow, GetWindowDisplayAffinity, GetWindowLongPtrW, IsWindowVisible, PeekMessageW, GWL_EXSTYLE, MSG,
            PM_REMOVE,
        };
        let hwnd = || WINDOW.with(|c| c.borrow().as_ref().map(|w| w.hwnd));
        let busy = || WINDOW.with(|c| c.borrow().as_ref().is_some_and(|w| w.shown.is_some()));
        let pump = |ms: u64| {
            let t = Instant::now();
            while t.elapsed().as_millis() < ms as u128 && busy() {
                let mut m = MSG::default();
                while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                    unsafe { DispatchMessageW(&m) };
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        let off = Screen { x: -30_000, y: -30_000, width: 1000, scale: 1.0 };
        show("Первое", "проверка", "replay", off);
        let h = hwnd().expect("окно не создано");
        unsafe {
            assert!(IsWindowVisible(h).as_bool());
            assert_ne!(GetForegroundWindow(), h, "окно забрало фокус");
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            for s in [WS_EX_LAYERED, WS_EX_TRANSPARENT, WS_EX_TOPMOST, WS_EX_TOOLWINDOW, WS_EX_NOACTIVATE] {
                assert_eq!(ex & s.0, s.0);
            }
            let mut affinity = 0;
            GetWindowDisplayAffinity(h, &mut affinity).unwrap();
            assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0, "попадёт в запись");
        }
        // второе уведомление живёт свой полный срок, а не остаток первого
        pump(700);
        let t = Instant::now();
        show("Второе", "", "error", off);
        pump(10_000);
        assert!(!busy() && !unsafe { IsWindowVisible(h) }.as_bool(), "не спряталось");
        let shown = t.elapsed().as_millis() as u64;
        // сверху запас большой: на загруженном компьютере (сборка рядом) тест получает мало времени
        assert!((SHOW_MS + FADE_OUT_MS..SHOW_MS + FADE_OUT_MS + 4000).contains(&shown), "{shown} мс");
        assert_eq!(hwnd(), Some(h), "окно одно на все уведомления");
    }

    /// Картинки для просмотра глазами: cargo test --lib toast_sheet -- --ignored
    /// (папка — в CLIPBACK_TOAST_DIR, иначе временная).
    #[test]
    #[ignore = "writes PNG files for a visual check"]
    fn toast_sheet() {
        let dir = std::env::var_os("CLIPBACK_TOAST_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let samples = [
            ("Повтор сохранён", "1:59 · Battlefield 6 2027-01-01 19-38-54", "replay"),
            ("Запись началась", "Alt+F9 — остановить", "rec"),
            ("Скриншот сохранён", "И скопирован — Ctrl+V вставит его в чат", "camera"),
            ("Автоочистка", "В корзину: 12 шт., 8.4 ГБ", "trash"),
            ("Клип не сохранён", "", "info"),
            ("Микрофон не слышно в записи", "Windows видит звук, а в запись идёт тишина. Откройте «Настройки → Звук» — там подсказка", "error"),
            (
                "Counter-Strike 2: очень длинное название игры не записывается",
                "G:\\Видео\\Клипы\\Очень длинная папка с клипами\\Battlefield 6 не отвечает: устройство не готово. Проверьте, подключён ли диск, и попробуйте сохранить повтор ещё раз — он пока в памяти",
                "error",
            ),
            ("Повтор сохранён", "Очень длинное имя файла, которое человек придумал сам и которое не влезает даже в две строки уведомления целиком, хоть тресни", "replay"),
        ];
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let t = Instant::now();
            let pics: Vec<Picture> = samples.iter().map(|(t, s, i)| render(t, s, i, scale).unwrap()).collect();
            eprintln!("{scale}: {:.1} мс на уведомление", t.elapsed().as_secs_f64() * 1000.0 / pics.len() as f64);
            let gap = (12.0 * scale) as i32;
            let w = pics[0].size.cx + gap * 2;
            let h: i32 = pics.iter().map(|p| p.size.cy + gap).sum::<i32>() + gap;
            // подложка — светлый и тёмный «кадр игры», чтобы видеть края и прозрачность
            let mut out: Vec<u8> = (0..w * h).flat_map(|i| if i % w < w / 2 { [120, 140, 90] } else { [30, 50, 80] }).collect();
            let mut top = gap;
            for p in &pics {
                let src = pixels(p);
                for y in 0..p.size.cy {
                    for x in 0..p.size.cx {
                        let s = &src[((y * p.size.cx + x) * 4) as usize..][..4];
                        let d = &mut out[(((top + y) * w + gap + x) * 3) as usize..][..3];
                        for c in 0..3 {
                            d[c] = (s[2 - c] as u32 + d[c] as u32 * (255 - s[3] as u32) / 255) as u8;
                        }
                    }
                }
                top += p.size.cy + gap;
            }
            let f = std::fs::File::create(dir.join(format!("toast-{}.png", (scale * 100.0) as u32))).unwrap();
            let mut e = png::Encoder::new(f, w as u32, h as u32);
            e.set_color(png::ColorType::Rgb);
            e.write_header().unwrap().write_image_data(&out).unwrap();
        }
    }
}
