use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

pub(crate) struct AudioMeter {
    level_bits: Arc<AtomicU32>,
    pub(crate) status: String,
    _stream: Option<cpal::Stream>,
}

impl AudioMeter {
    pub(crate) fn new() -> Self {
        let level_bits = Arc::new(AtomicU32::new(0.0f32.to_bits()));
        match build_audio_stream(level_bits.clone()) {
            Ok(stream) => {
                let status = if stream.play().is_ok() {
                    "麦克风电平采样已启用".to_owned()
                } else {
                    "麦克风电平采样启动失败，波形会使用动画占位".to_owned()
                };
                Self {
                    level_bits,
                    status,
                    _stream: Some(stream),
                }
            }
            Err(err) => Self {
                level_bits,
                status: format!("麦克风电平采样不可用：{err}"),
                _stream: None,
            },
        }
    }

    pub(crate) fn level(&self) -> f32 {
        f32::from_bits(self.level_bits.load(Ordering::Relaxed)).clamp(0.0, 1.0)
    }
}

fn build_audio_stream(level_bits: Arc<AtomicU32>) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or_else(|| "找不到默认输入设备".to_owned())?;
    let supported = device
        .default_input_config()
        .map_err(|err| format!("读取默认输入配置失败：{err}"))?;
    let config = supported.config();
    let err_fn = |_err| {};

    match supported.sample_format() {
        cpal::SampleFormat::F32 => device
            .build_input_stream(
                &config,
                move |data: &[f32], _| {
                    store_level(data.iter().map(|sample| sample.abs()), &level_bits)
                },
                err_fn,
                None,
            )
            .map_err(|err| format!("创建 f32 输入流失败：{err}")),
        cpal::SampleFormat::I16 => device
            .build_input_stream(
                &config,
                move |data: &[i16], _| {
                    store_level(
                        data.iter()
                            .map(|sample| (*sample as f32 / i16::MAX as f32).abs()),
                        &level_bits,
                    )
                },
                err_fn,
                None,
            )
            .map_err(|err| format!("创建 i16 输入流失败：{err}")),
        cpal::SampleFormat::U16 => device
            .build_input_stream(
                &config,
                move |data: &[u16], _| {
                    store_level(
                        data.iter()
                            .map(|sample| ((*sample as f32 - 32768.0) / 32768.0).abs()),
                        &level_bits,
                    )
                },
                err_fn,
                None,
            )
            .map_err(|err| format!("创建 u16 输入流失败：{err}")),
        other => Err(format!("暂不支持的输入采样格式：{other:?}")),
    }
}

fn store_level(samples: impl Iterator<Item = f32>, level_bits: &AtomicU32) {
    let mut peak = 0.0_f32;
    let mut energy = 0.0_f32;
    let mut count = 0.0_f32;

    for sample in samples {
        let sample = sample.clamp(0.0, 1.0);
        peak = peak.max(sample);
        energy += sample * sample;
        count += 1.0;
    }

    let rms = if count > 0.0 {
        (energy / count).sqrt()
    } else {
        0.0
    };
    let signal = (rms * 3.6 + peak * 0.55).clamp(0.0, 1.0);
    let target = if signal < 0.012 {
        0.0
    } else {
        ((signal - 0.012) / 0.26).clamp(0.0, 1.0).powf(0.58)
    };

    let previous = f32::from_bits(level_bits.load(Ordering::Relaxed)).clamp(0.0, 1.0);
    let smoothed = if target > previous {
        previous * 0.28 + target * 0.72
    } else {
        previous * 0.78 + target * 0.22
    };
    level_bits.store(smoothed.to_bits(), Ordering::Relaxed);
}
