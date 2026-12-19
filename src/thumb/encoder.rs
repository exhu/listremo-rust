use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::os::path_is_executable_on_path;
use crate::thumb::dimensions::parse_image_dimensions;
use crate::thumb::model::{EncoderBackend, ThumbFormat};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
pub struct EncodeRequest {
    pub backend: EncoderBackend,
    pub src_path: String,
    pub format: ThumbFormat,
    pub max_size: u32,
    pub quality: u32,
    pub temp_dir: String,
    pub is_video: bool,
    pub seek_seconds: f64,
}

#[derive(Debug, Clone)]
pub struct EncodedThumbnail {
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

pub fn resolve_backend(requested: EncoderBackend) -> Result<EncoderBackend, String> {
    match requested {
        EncoderBackend::Auto | EncoderBackend::Ffmpeg => {
            if !is_executable_available("ffmpeg") {
                return Err("Required encoder 'ffmpeg' was not found on PATH.".to_string());
            }
            Ok(EncoderBackend::Ffmpeg)
        }
    }
}

pub fn is_executable_available(name: &str) -> bool {
    path_is_executable_on_path(name)
}

pub fn probe_video_duration(src_path: &str) -> f64 {
    let Ok(out) = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
            src_path,
        ])
        .output()
    else {
        return 0.0;
    };
    if !out.status.success() {
        return 0.0;
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    let dur: f64 = match raw.trim().parse() {
        Ok(v) => v,
        Err(_) => return 0.0,
    };
    if dur.is_finite() && dur > 0.0 {
        dur
    } else {
        0.0
    }
}

pub fn compute_video_seek_seconds(duration_seconds: f64) -> f64 {
    if !duration_seconds.is_finite() || duration_seconds < 1.0 {
        0.0
    } else {
        duration_seconds * 0.10
    }
}

pub fn build_ffmpeg_args(
    src_path: &str,
    dst_path: &str,
    fmt: ThumbFormat,
    max_size: u32,
    quality: u32,
) -> Vec<String> {
    let q = quality.clamp(1, 100);
    let scale = format!(
        "scale='min({max_size},iw)':'min({max_size},ih)':force_original_aspect_ratio=decrease"
    );
    let mut args = vec![
        "-y", "-nostdin", "-v", "error", "-threads", "1", "-i", src_path, "-frames:v", "1",
        "-map_metadata", "-1", "-filter_threads", "1", "-vf", &scale,
    ]
    .into_iter()
    .map(String::from)
    .collect::<Vec<_>>();
    args.extend(build_ffmpeg_codec_args(fmt, q));
    args.push(dst_path.to_string());
    args
}

pub fn build_ffmpeg_video_args(
    src_path: &str,
    dst_path: &str,
    fmt: ThumbFormat,
    max_size: u32,
    quality: u32,
    seek_seconds: f64,
) -> Vec<String> {
    let q = quality.clamp(1, 100);
    let vf = format!("{},thumbnail=30", build_video_scale_filter(max_size));
    let mut args = vec!["-y", "-nostdin", "-v", "error", "-threads", "1"]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>();
    if seek_seconds.is_finite() && seek_seconds > 0.0 {
        args.push("-ss".to_string());
        args.push(format!("{seek_seconds:.3}"));
    }
    args.extend(
        [
            "-i", src_path, "-map", "0:V:0", "-an", "-sn", "-dn", "-frames:v", "1",
            "-map_metadata", "-1", "-filter_threads", "1", "-vf", &vf,
        ]
        .into_iter()
        .map(String::from),
    );
    args.extend(build_ffmpeg_codec_args(fmt, q));
    args.push(dst_path.to_string());
    args
}

pub fn build_ffmpeg_video_fallback_args(
    src_path: &str,
    dst_path: &str,
    fmt: ThumbFormat,
    max_size: u32,
    quality: u32,
) -> Vec<String> {
    let q = quality.clamp(1, 100);
    let vf = build_video_scale_filter(max_size);
    let mut args = vec![
        "-y", "-nostdin", "-v", "error", "-threads", "1", "-i", src_path, "-an", "-sn", "-dn",
        "-frames:v", "1", "-map_metadata", "-1", "-filter_threads", "1", "-vf", &vf,
    ]
    .into_iter()
    .map(String::from)
    .collect::<Vec<_>>();
    args.extend(build_ffmpeg_codec_args(fmt, q));
    args.push(dst_path.to_string());
    args
}

pub fn encode_thumbnail(req: &EncodeRequest) -> Result<EncodedThumbnail, String> {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = Path::new(&req.temp_dir)
        .join(format!("thumb_{}_{seq}.{}", std::process::id(), req.format.extension()))
        .to_string_lossy()
        .into_owned();

    let result = (|| {
        if req.is_video {
            let primary = build_ffmpeg_video_args(
                &req.src_path,
                &tmp_path,
                req.format,
                req.max_size,
                req.quality,
                req.seek_seconds,
            );
            if let Err(_first_err) = run_ffmpeg(&primary, &tmp_path) {
                let _ = fs::remove_file(&tmp_path);
                let fallback = build_ffmpeg_video_fallback_args(
                    &req.src_path,
                    &tmp_path,
                    req.format,
                    req.max_size,
                    req.quality,
                );
                run_ffmpeg(&fallback, &tmp_path)?;
            }
        } else {
            let args = build_ffmpeg_args(
                &req.src_path,
                &tmp_path,
                req.format,
                req.max_size,
                req.quality,
            );
            run_ffmpeg(&args, &tmp_path)?;
        }

        let bytes = fs::read(&tmp_path).map_err(|e| format!("Failed reading encoded thumb: {e}"))?;
        let dims = parse_image_dimensions(&bytes, req.format);
        Ok(EncodedThumbnail {
            data: bytes,
            width: dims.width,
            height: dims.height,
        })
    })();

    let _ = fs::remove_file(&tmp_path);
    result
}

fn build_video_scale_filter(max_size: u32) -> String {
    format!(
        "scale='min({max_size},iw*sar)':'min({max_size},ih)':force_original_aspect_ratio=decrease,setsar=1"
    )
}

fn build_ffmpeg_codec_args(fmt: ThumbFormat, quality: u32) -> Vec<String> {
    match fmt {
        ThumbFormat::Webp => vec!["-c:v", "libwebp", "-quality", &quality.to_string(), "-f", "webp"]
            .into_iter()
            .map(String::from)
            .collect(),
        ThumbFormat::Jpeg => {
            let q_scale = 2 + ((100 - quality) * 29) / 99;
            vec!["-c:v", "mjpeg", "-q:v", &q_scale.to_string(), "-f", "image2"]
                .into_iter()
                .map(String::from)
                .collect()
        }
        ThumbFormat::Png => vec!["-c:v", "png", "-compression_level", "6", "-f", "image2"]
            .into_iter()
            .map(String::from)
            .collect(),
        ThumbFormat::Jxl => {
            let dist = jxl_distance_from_quality(quality);
            vec![
                "-c:v".into(),
                "libjxl".into(),
                "-distance".into(),
                format!("{dist:.2}"),
                "-f".into(),
                "image2".into(),
            ]
        }
    }
}

fn jxl_distance_from_quality(quality: u32) -> f64 {
    if quality >= 100 {
        return 0.0;
    }
    let raw = if quality >= 30 {
        0.1 + (100 - quality) as f64 * 0.09
    } else {
        6.4 + (30 - quality) as f64 * 0.25
    };
    raw.clamp(0.0, 15.0)
}

fn run_ffmpeg(args: &[String], tmp_path: &str) -> Result<(), String> {
    let out = Command::new("ffmpeg")
        .args(args)
        .output()
        .map_err(|e| format!("Failed to spawn ffmpeg: {e}"))?;
    let size = fs::metadata(tmp_path).map(|m| m.len()).unwrap_or(0);
    if out.status.success() && size > 0 {
        return Ok(());
    }
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if stderr.is_empty() {
            Err(format!("ffmpeg exited with {}", out.status))
        } else {
            Err(format!("ffmpeg exited with {}: {stderr}", out.status))
        }
    } else {
        Err("ffmpeg produced no output frame".to_string())
    }
}
