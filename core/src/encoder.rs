//! Аппаратный H.264 через Media Foundation (у NVIDIA это NVENC, у AMD — AMF, у Intel — QuickSync).
//! Кадры подаются прямо D3D11-текстурами, в процессор ничего не копируется.

use anyhow::{bail, Context, Result};
use crate::media::MfScope;
use std::mem::ManuallyDrop;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};
use windows::core::{Interface, GUID};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::Variant::VARIANT;

pub struct Packet {
    /// H.264 в формате Annex-B (с 00 00 00 01 перед каждым NAL).
    pub data: Vec<u8>,
    /// Время в единицах 100 нс.
    pub pts: i64,
    pub key: bool,
}

pub struct EncoderSettings {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate: u32,
}

/// Сколько ждать последние кадры в конце файла.
const FINISH_LIMIT: Duration = Duration::from_secs(10);
/// Сколько вызывающий ждёт закрытия кодировщика. Обычно это миллисекунды; дольше —
/// только если завис драйвер, и тогда закрытие продолжается в фоне.
const CLOSE_WAIT: Duration = Duration::from_secs(1);
/// Сколько закрытый кодировщик ещё лежит в памяти. «Закончил» NVENC сообщает изнутри своей
/// работы в очереди пула, а ссылку на кодировщик эта работа не держит: освободить его сразу —
/// она зайдёт в удалённую критическую секцию, и упадёт весь процесс. Окно — микросекунды
/// (без паузы падало, с паузой 2 мс — уже нет), остальное — запас на занятый процессор.
const RELEASE_DELAY: Duration = Duration::from_secs(3);

pub struct Encoder {
    /// Освобождает только `close`.
    mft: ManuallyDrop<Mft>,
    pub name: String,
    need_input: u32,
    fps: u32,
    /// Внутри не осталось ни кадров, ни отложенной работы (`finish` прошёл до конца).
    drained: bool,
}

/// Сам кодировщик Media Foundation и всё, что должно его пережить.
struct Mft {
    mft: IMFTransform,
    events: IMFMediaEventGenerator,
    _manager: IMFDXGIDeviceManager,
    provides_samples: bool,
    out_buf_size: u32,
    // последним: Media Foundation выключается после кодировщика
    _mf: MfScope,
}

// Асинхронный MFT сам работает в потоках пула и рассчитан на вызовы из любого потока (MTA);
// одновременно из двух потоков мы его не зовём — при закрытии он переезжает целиком.
unsafe impl Send for Mft {}

/// Absolute frame boundary in Media Foundation's 100 ns units. Rounding the
/// period before multiplying loses four microseconds per second at 60 fps.
pub(crate) fn frame_pts(index: i64, fps: u32) -> i64 {
    (i128::from(index) * 10_000_000 / i128::from(fps)) as i64
}

fn set_codec(api: &ICodecAPI, key: &GUID, v: VARIANT, what: &str) {
    if let Err(e) = unsafe { api.SetValue(key, &v) } {
        crate::util::log(format!("кодировщик: не удалось задать {what}: {e}"));
    }
}

/// Потолок битрейта относительно среднего. Динамичная игра держится у потолка, поэтому
/// и память под буфер считать надо от него.
pub const PEAK_RATIO: f64 = 1.5;

fn peak_bitrate(mean: u32) -> u32 {
    (f64::from(mean) * PEAK_RATIO) as u32
}

impl Encoder {
    pub fn new(device: &ID3D11Device, s: &EncoderSettings) -> Result<Self> {
        let mf = MfScope::new()?;
        unsafe {
            let (mft, name) = find_hardware_h264().context("не найден аппаратный кодировщик H.264")?;

            let attrs = mft.GetAttributes()?;
            attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
            let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);

            // передаём кодировщику наше D3D-устройство, чтобы он брал кадры прямо с видеокарты
            let mut token = 0u32;
            let mut manager = None;
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.unwrap();
            manager.ResetDevice(device, token)?;
            mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)
                .context("кодировщик не принимает D3D11-устройство")?;

            if let Ok(api) = mft.cast::<ICodecAPI>() {
                // 1 = переменный битрейт с потолком. Без потолка (2) NVENC в динамичных играх
                // давал почти вдвое больше заданного (BF6: 11–13 Мбит/с при 6) — буфер в памяти
                // и клипы на диске были больше, чем обещают настройки. Потолок — `PEAK_RATIO` от среднего.
                set_codec(&api, &CODECAPI_AVEncCommonRateControlMode, VARIANT::from(1u32), "режим битрейта");
                set_codec(&api, &CODECAPI_AVEncCommonMeanBitRate, VARIANT::from(s.bitrate), "битрейт");
                set_codec(&api, &CODECAPI_AVEncCommonMaxBitRate, VARIANT::from(peak_bitrate(s.bitrate)), "предел битрейта");
                // ключевой кадр каждую секунду — отрезок можно начать почти с любого места
                set_codec(&api, &CODECAPI_AVEncMPVGOPSize, VARIANT::from(s.fps), "интервал ключевых кадров");
                // без B-кадров: проще и надёжнее резать без перекодирования
                // NVENC через MF и так не делает B-кадры и этот параметр не принимает
                let _ = api.SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &VARIANT::from(0u32));
                set_codec(&api, &CODECAPI_AVLowLatencyMode, VARIANT::from(true), "низкую задержку");
            }

            let out_type = MFCreateMediaType()?;
            out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            out_type.SetUINT32(&MF_MT_AVG_BITRATE, s.bitrate)?;
            out_type.SetUINT64(&MF_MT_FRAME_SIZE, ((s.width as u64) << 32) | s.height as u64)?;
            out_type.SetUINT64(&MF_MT_FRAME_RATE, ((s.fps as u64) << 32) | 1)?;
            out_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)?;
            out_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            out_type.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            set_bt709(&out_type);
            mft.SetOutputType(0, &out_type, 0).context("кодировщик не принял параметры выхода")?;

            let mut in_type = None;
            for i in 0.. {
                let t = match mft.GetInputAvailableType(0, i) {
                    Ok(t) => t,
                    Err(_) => break,
                };
                if t.GetGUID(&MF_MT_SUBTYPE)? == MFVideoFormat_NV12 {
                    in_type = Some(t);
                    break;
                }
            }
            let in_type = in_type.context("кодировщик не принимает NV12")?;
            in_type.SetUINT64(&MF_MT_FRAME_SIZE, ((s.width as u64) << 32) | s.height as u64)?;
            in_type.SetUINT64(&MF_MT_FRAME_RATE, ((s.fps as u64) << 32) | 1)?;
            set_bt709(&in_type);
            mft.SetInputType(0, &in_type, 0).context("кодировщик не принял параметры входа")?;

            let info = mft.GetOutputStreamInfo(0)?;
            let provides_samples = info.dwFlags
                & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0 as u32)
                != 0;

            let events: IMFMediaEventGenerator = mft.cast()?;
            // с началом потока у кодировщика появляется работа в фоне — дальше только через `Drop`
            let enc = Self {
                mft: ManuallyDrop::new(Mft {
                    mft,
                    events,
                    _manager: manager,
                    provides_samples,
                    out_buf_size: info.cbSize.max(s.width * s.height),
                    _mf: mf,
                }),
                name,
                need_input: 0,
                fps: s.fps,
                drained: false,
            };
            enc.mft.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            enc.mft.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(enc)
        }
    }

    /// Разобрать накопившиеся события кодировщика, не блокируясь.
    /// Готовые пакеты отдаются в `on_packet`.
    pub fn poll(&mut self, on_packet: &mut dyn FnMut(Packet)) -> Result<()> {
        while let Some(ty) = self.mft.next_event()? {
            if ty == METransformNeedInput.0 as u32 {
                self.need_input += 1;
            } else if ty == METransformHaveOutput.0 as u32 {
                if let Some(p) = self.mft.pull_output()? {
                    on_packet(p);
                }
            }
        }
        Ok(())
    }

    /// Готов ли кодировщик принять ещё один кадр.
    pub fn wants_input(&self) -> bool {
        self.need_input > 0
    }

    pub fn push(&mut self, tex: &ID3D11Texture2D, frame_index: i64) -> Result<()> {
        let pts = frame_pts(frame_index, self.fps);
        self.push_at(tex, pts, frame_pts(frame_index + 1, self.fps) - pts)
    }

    /// Подать кадр с явным временем (единицы 100 нс).
    pub fn push_at(&mut self, tex: &ID3D11Texture2D, pts: i64, dur: i64) -> Result<()> {
        if self.need_input == 0 {
            bail!("кодировщик не готов");
        }
        unsafe {
            let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, tex, 0, false)?;
            if let Ok(b2) = buffer.cast::<IMF2DBuffer>() {
                buffer.SetCurrentLength(b2.GetContiguousLength()?)?;
            }
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(pts)?;
            sample.SetSampleDuration(dur)?;
            self.drained = false;
            self.mft.mft.ProcessInput(0, &sample, 0)?;
        }
        self.need_input -= 1;
        Ok(())
    }

    /// Дождаться, пока кодировщик попросит кадр (готовые пакеты отдаются в `on_packet`).
    pub fn wait_ready(&mut self, on_packet: &mut dyn FnMut(Packet)) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.poll(on_packet)?;
            if self.wants_input() {
                return Ok(());
            }
            if Instant::now() > deadline {
                bail!("кодировщик перестал отвечать");
            }
            std::thread::sleep(Duration::from_micros(300));
        }
    }

    /// Закончить поток: забрать все оставшиеся кадры.
    pub fn finish(&mut self, on_packet: &mut dyn FnMut(Packet)) -> Result<()> {
        self.mft.drain(FINISH_LIMIT, on_packet)?;
        self.drained = true;
        Ok(())
    }
}

impl Mft {
    /// Вид следующего события кодировщика, если оно уже есть.
    fn next_event(&self) -> Result<Option<u32>> {
        match unsafe { self.events.GetEvent(MF_EVENT_FLAG_NO_WAIT) } {
            Ok(ev) => Ok(Some(unsafe { ev.GetType()? })),
            Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Попросить кодировщик доделать всё, что в него подано, и дождаться ответа «закончил».
    fn drain(&self, limit: Duration, on_packet: &mut dyn FnMut(Packet)) -> Result<()> {
        unsafe {
            self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0)?;
            self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)?;
        }
        let deadline = Instant::now() + limit;
        loop {
            match self.next_event()? {
                Some(ty) if ty == METransformHaveOutput.0 as u32 => {
                    if let Some(p) = self.pull_output()? {
                        on_packet(p);
                    }
                }
                Some(ty) if ty == METransformDrainComplete.0 as u32 => return Ok(()),
                Some(_) => {}
                None if Instant::now() > deadline => bail!("кодировщик не закончил поток"),
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        }
    }

    fn pull_output(&self) -> Result<Option<Packet>> {
        unsafe {
            let own_sample = if self.provides_samples {
                None
            } else {
                let s = MFCreateSample()?;
                s.AddBuffer(&MFCreateMemoryBuffer(self.out_buf_size)?)?;
                Some(s)
            };
            let mut out = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: ManuallyDrop::new(own_sample),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            }];
            let mut status = 0u32;
            let r = self.mft.ProcessOutput(0, &mut out, &mut status);
            let sample = ManuallyDrop::take(&mut out[0].pSample);
            drop(ManuallyDrop::take(&mut out[0].pEvents));

            match r {
                Ok(()) => {}
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    // кодировщик поменял формат выхода — принимаем предложенный
                    let t = self.mft.GetOutputAvailableType(0, 0)?;
                    self.mft.SetOutputType(0, &t, 0)?;
                    return Ok(None);
                }
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
                Err(e) => return Err(e.into()),
            }
            let Some(sample) = sample else { return Ok(None) };

            let pts = sample.GetSampleTime().unwrap_or(0);
            let key = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) == 1;
            let buf = sample.ConvertToContiguousBuffer()?;
            let mut ptr = std::ptr::null_mut();
            let mut len = 0u32;
            buf.Lock(&mut ptr, None, Some(&mut len))?;
            let data = std::slice::from_raw_parts(ptr, len as usize).to_vec();
            buf.Unlock()?;
            Ok(Some(Packet { data, pts, key }))
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: `mft` больше никто не тронет — `Encoder` уничтожается
        let mft = ManuallyDrop::new(unsafe { ManuallyDrop::take(&mut self.mft) });
        let drained = self.drained;
        if !within(CLOSE_WAIT, move |done| close(mft, drained, done)) {
            crate::util::log("кодировщик не закрылся за секунду — закрывается в фоне");
        }
    }
}

/// Закрыть кодировщик: дать ему доделать поданные кадры, выключить, отпустить вызывающего
/// (`done`) и только потом, с запасом по времени, освободить — см. `RELEASE_DELAY`.
/// Если кодировщик так и не закончил, он остаётся в памяти до выхода из программы:
/// утечка при зависшем драйвере лучше падения вместе с буфером повтора.
fn close(mut mft: ManuallyDrop<Mft>, drained: bool, done: Sender<()>) {
    unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let ready = if drained { Ok(()) } else { mft.drain(FINISH_LIMIT, &mut |_| {}) };
        match ready {
            Ok(()) => {
                let _ = mft.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
                let _ = mft.events.cast::<IMFShutdown>().map(|s| s.Shutdown());
                let _ = done.send(());
                std::thread::sleep(RELEASE_DELAY);
                // SAFETY: дальше `mft` не используется
                ManuallyDrop::drop(&mut mft);
            }
            Err(e) => {
                let _ = done.send(());
                crate::util::log(format!("кодировщик не отдал последние кадры и оставлен в памяти: {e:#}"));
            }
        }
        if com {
            CoUninitialize();
        }
    }
}

/// Выполнить `work` в отдельном потоке и ждать, пока она не сообщит «можно идти дальше»,
/// но не дольше `limit`. `false` — не сообщила (продолжает сама по себе) или поток не
/// создался; зависший драйвер так не держит программу.
fn within(limit: Duration, work: impl FnOnce(Sender<()>) + Send + 'static) -> bool {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new().name("clipback-encoder-close".into()).spawn(move || work(tx)).is_ok() && rx.recv_timeout(limit).is_ok()
}

/// Пометить поток как BT.709, ограниченный диапазон — так плееры не исказят цвета.
fn set_bt709(t: &IMFMediaType) {
    unsafe {
        let _ = t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32);
        let _ = t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32);
        let _ = t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32);
        let _ = t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32);
    }
}

unsafe fn find_hardware_h264() -> Result<(IMFTransform, String)> {
    let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_NV12 };
    let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
    let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    MFTEnumEx(
        MFT_CATEGORY_VIDEO_ENCODER,
        MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
        Some(&input),
        Some(&output),
        &mut list,
        &mut count,
    )?;
    if count == 0 || list.is_null() {
        bail!("аппаратных кодировщиков H.264 нет");
    }
    let activates: Vec<Option<IMFActivate>> = (0..count as usize).map(|i| std::ptr::read(list.add(i))).collect();
    CoTaskMemFree(Some(list as *const _));

    let mut last_err = None;
    for a in activates.into_iter().flatten() {
        let name = {
            let mut p = windows::core::PWSTR::null();
            let mut n = 0u32;
            if a.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut p, &mut n).is_ok() {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const _));
                s
            } else {
                "аппаратный H.264".into()
            }
        };
        match a.ActivateObject::<IMFTransform>() {
            Ok(t) => return Ok((t, name)),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.map(Into::into).unwrap_or_else(|| anyhow::anyhow!("кодировщик не запустился")))
}

#[cfg(test)]
#[path = "tests/encoder.rs"]
mod tests;
