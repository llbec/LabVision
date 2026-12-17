// Isolate the dynamically loaded native runtime from the HTTP service.
use jpeg_decoder::{Decoder, PixelFormat};
use ort::{session::Session, value::Tensor};
use std::io::{self, Read, Write};
use std::time::Instant;

const SIZE: usize = 640;
const AREA: usize = SIZE * SIZE;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn preprocess(jpeg: &[u8]) -> Result<Vec<f32>> {
    let mut d = Decoder::new(jpeg);
    d.set_max_decoding_buffer_size(64 * 1024 * 1024);
    d.scale(SIZE as u16, SIZE as u16)?;
    let pixels = d.decode()?;
    let info = d.info().ok_or("invalid JPEG")?;
    let channels = match info.pixel_format {
        PixelFormat::RGB24 => 3,
        PixelFormat::L8 => 1,
        _ => return Err("unsupported pixel format".into()),
    };
    let (w, h) = (info.width as usize, info.height as usize);
    let edge = w.max(h);
    let (dw, dh) = ((w * SIZE + edge / 2) / edge, (h * SIZE + edge / 2) / edge);
    let mut rgb = vec![114. / 255.; AREA * 3];
    // Letterbox with centered pixel sampling, planar RGB in [0,1].
    for y in 0..dh {
        let sy = (2 * y + 1) * h / (2 * dh);
        for x in 0..dw {
            let sx = (2 * x + 1) * w / (2 * dw);
            let pos = (sy * w + sx) * channels;
            let i = (y + (SIZE - dh) / 2) * SIZE + x + (SIZE - dw) / 2;
            for k in 0..3 {
                rgb[k * AREA + i] = pixels[pos + k.min(channels - 1)] as f32 / 255.;
            }
        }
    }
    Ok(rgb)
}

#[derive(Clone, Copy)]
struct Person {
    score: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}
impl Person {
    fn overlaps(self, b: Self) -> bool {
        let intersect = |x: f32, w: f32, y: f32, h: f32| ((x + w).min(y + h) - x.max(y)).max(0.);
        let area = intersect(self.x, self.w, b.x, b.w) * intersect(self.y, self.h, b.y, b.h);
        area > 0.45 * (self.w * self.h + b.w * b.h - area)
    }
}
fn people(data: &[f32], n: usize) -> Result<u32> {
    if n == 0 || data.len() != 84 * n {
        return Err("invalid output".into());
    }
    let mut candidates = Vec::new();
    for i in 0..n {
        let score = data[4 * n + i];
        if !score.is_finite() {
            return Err("invalid confidence".into());
        }
        if score < 0.4 || (5..84).any(|k| data[k * n + i] > score) {
            continue;
        }
        let (w, h) = (data[2 * n + i], data[3 * n + i]);
        if w > 0. && h > 0. {
            candidates.push(Person {
                score,
                x: data[i] - w / 2.,
                y: data[n + i] - h / 2.,
                w,
                h,
            });
        }
    }
    candidates.sort_unstable_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Person> = Vec::new();
    for p in candidates {
        if !kept.iter().any(|q| q.overlaps(p)) {
            kept.push(p)
        }
    }
    Ok(kept.len() as u32)
}
fn count(session: &mut Session, jpeg: &[u8]) -> Result<(u32, u32)> {
    let input = Tensor::from_array(([1, 3, SIZE, SIZE], preprocess(jpeg)?))?;
    let start = Instant::now();
    let out = session.run(ort::inputs![input])?;
    let ms = start.elapsed().as_millis() as u32;
    let (shape, data) = out[0].try_extract_tensor::<f32>()?;
    if shape.len() != 3 || shape[0] != 1 || shape[1] != 84 {
        return Err("wrong model".into());
    }
    Ok((people(data, shape[2] as usize)?, ms))
}

pub fn library() -> String {
    format!(
        "{}onnxruntime{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    )
}
#[cfg(windows)]
fn preload(path: &std::path::Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LoadLibraryExW,
    };
    let load = |file: &std::path::Path, flags| {
        let wide: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
        // Keep the module loaded for the isolated worker lifetime. Search the
        // absolute runtime directory and trusted system/application locations.
        if unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), flags) }.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    };
    let flags = LOAD_LIBRARY_SEARCH_DEFAULT_DIRS | LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR;
    if let Err(error) = load(path, flags) {
        for dll in [
            "VCRUNTIME140.dll",
            "VCRUNTIME140_1.dll",
            "MSVCP140.dll",
            "MSVCP140_1.dll",
        ] {
            let local = path.with_file_name(dll);
            let check = if local.is_file() {
                load(&local, flags)
            } else {
                load(std::path::Path::new(dll), LOAD_LIBRARY_SEARCH_DEFAULT_DIRS)
            };
            if let Err(cause) = check {
                return Err(format!(
                    "vc_runtime dll={dll} win32={:?} {cause}",
                    cause.raw_os_error()
                )
                .into());
            }
        }
        return Err(format!(
            "runtime_load dll=onnxruntime.dll win32={:?} {error}",
            error.raw_os_error()
        )
        .into());
    }
    Ok(())
}

pub fn worker(check: bool) -> Result<()> {
    let dir = std::env::current_exe()?.parent().unwrap().join("ai");
    let lib = dir.join(library());
    let model = dir.join("yolo11n.onnx");
    let bytes = model
        .metadata()
        .map_err(|e| format!("model_read {e}"))?
        .len();
    if check {
        println!("YOLO11n model_bytes={bytes} runtime={}", library());
    }
    lib.metadata().map_err(|e| format!("runtime_load {e}"))?;
    #[cfg(windows)]
    preload(&lib)?;
    ort::init_from(lib.display())
        .with_telemetry(false)
        .commit()
        .map_err(|e| format!("runtime_init {e}"))?;
    let builder = Session::builder()
        .and_then(|b| b.with_intra_threads(3))
        .map_err(|e| format!("session_init {e}"))?;
    let mut session = builder
        .commit_from_file(model)
        .map_err(|e| format!("model_load bytes={bytes} {e}"))?;
    if check {
        let blank = Tensor::from_array(([1, 3, SIZE, SIZE], vec![0f32; AREA * 3]))?;
        let out = session.run(ort::inputs![blank])?;
        let (shape, data) = out[0].try_extract_tensor::<f32>()?;
        if shape.len() != 3 || shape[0] != 1 || shape[1] != 84 {
            return Err("model_output unexpected shape".into());
        }
        people(data, shape[2] as usize)?;
        println!("OK: ONNX Runtime CPU + YOLO11n inference");
        return Ok(());
    }
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    output.write_all(b"LV41")?;
    output.flush()?;
    let mut header = [0; 4];
    while input.read_exact(&mut header).is_ok() {
        let size = u32::from_le_bytes(header) as usize;
        if !(4..=8 * 1024 * 1024).contains(&size) {
            return Err("invalid input".into());
        }
        let mut jpeg = vec![0; size];
        input.read_exact(&mut jpeg)?;
        let (num, ms) = count(&mut session, &jpeg)?;
        output.write_all(&num.to_le_bytes())?;
        output.write_all(&ms.to_le_bytes())?;
        output.flush()?;
    }
    Ok(())
}
#[test]
fn suppress_duplicates_and_other_classes() {
    let mut data = vec![0.; 84 * 4];
    data[..20].copy_from_slice(&[
        10., 11., 40., 60., 10., 10., 10., 10., 10., 10., 10., 10., 10., 10., 10., 10., 0.9, 0.8,
        0.7, 0.6,
    ]);
    data[23] = 0.95;
    assert_eq!(people(&data, 4).unwrap(), 2);
    assert_eq!(people(&[0.; 84], 1).unwrap(), 0);
    assert!(people(&[], 0).is_err());
}
