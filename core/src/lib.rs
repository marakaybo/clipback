//! Ядро Clipback: захват экрана, аппаратное кодирование, буфер последних минут
//! и сохранение клипов без перекодирования.
//!
//! Конвейер (всё на видеокарте, кадр не уходит в процессор):
//!   DXGI Desktop Duplication (BGRA) -> D3D11 Video Processor (NV12)
//!   -> Media Foundation H.264 (NVENC/AMF/QSV) -> кольцевой буфер в ОЗУ -> MP4

pub mod aac;
pub mod appicon;
pub mod audio;
mod audio_watch;
pub mod capture;
pub mod convert;
pub mod cursor;
pub mod encoder;
mod freeze_watch;
pub mod gpu;
pub mod hotkey;
pub mod journal;
pub mod live;
pub mod media;
mod mic_watch;
pub mod mux;
pub mod recorder;
mod redraw;
pub mod mixer;
pub mod proctree;
pub mod montage;
pub mod ring;
pub mod shot;
pub mod sysload;
pub mod util;
pub mod voicemix;
pub mod volume;

pub use recorder::{Command, Config, Event, Recorder};
