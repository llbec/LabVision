// Isolate the dynamically loaded native runtime from the HTTP service.
use jpeg_decoder::{Decoder, PixelFormat};
use ort::{session::Session, value::Tensor};
use std::io::{self, Read, Write};
use std::time::Instant;

pub(crate) mod hands;
pub(crate) mod pose;
const SIZE: usize = 640;
const AREA: usize = SIZE * SIZE;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

// Coordinates use ten-thousandths of the original image, independent of CSS pixels.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Roi(pub [u16; 4]);
impl Default for Roi {
    fn default() -> Self {
        Self([0, 0, 10000, 10000])
    }
}
impl Roi {
    pub fn valid(self) -> bool {
        let [x, y, r, b] = self.0;
        r <= 10000 && b <= 10000 && r.saturating_sub(x) >= 200 && b.saturating_sub(y) >= 200
    }
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Detection {
    pub id: usize,
    pub confidence: f32,
    pub bbox: [f32; 4],
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Predictions {
    pub image_width: u16,
    pub image_height: u16,
    pub persons: Vec<Detection>,
    pub inference_ms: u32,
}
struct Transform {
    original: [u16; 2],
    decoded: [usize; 2],
    crop: [usize; 4],
    scaled: [usize; 2],
}
impl Transform {
    fn new(original: [u16; 2], decoded: [usize; 2], roi: Roi) -> Self {
        let [w, h] = decoded;
        let [x, y, r, b] = roi.0.map(usize::from);
        let (x, y) = (x * w / 10000, y * h / 10000);
        let (cw, ch) = ((r * w).div_ceil(10000) - x, (b * h).div_ceil(10000) - y);
        let edge = cw.max(ch);
        let scaled = [cw, ch].map(|n| ((n * SIZE + edge / 2) / edge).max(1));
        Self {
            original,
            decoded,
            crop: [x, y, cw, ch],
            scaled,
        }
    }
    fn axis(&self, v: f32, k: usize) -> f32 {
        let s = self.scaled[k];
        let fraction = ((v - ((SIZE - s) / 2) as f32) / s as f32).clamp(0., 1.);
        (self.crop[k] as f32 + fraction * self.crop[k + 2] as f32) * self.original[k] as f32
            / self.decoded[k] as f32
    }
    fn project(&self, p: Person) -> Option<[f32; 4]> {
        let axis = |v, k| self.axis(v, k);
        let b = [
            axis(p.x, 0),
            axis(p.y, 1),
            axis(p.x + p.w, 0),
            axis(p.y + p.h, 1),
        ];
        (b[2] > b[0] && b[3] > b[1]).then_some(b)
    }
}
fn preprocess(jpeg: &[u8], roi: Roi) -> Result<(Vec<f32>, Transform)> {
    let mut d = Decoder::new(jpeg);
    d.set_max_decoding_buffer_size(64 * 1024 * 1024);
    d.read_info()?;
    let src = d.info().ok_or("invalid JPEG")?;
    if roi == Roi::default() {
        d.scale(SIZE as u16, SIZE as u16)?;
    }
    let pixels = d.decode()?;
    let info = d.info().ok_or("invalid JPEG")?;
    let channels = match info.pixel_format {
        PixelFormat::RGB24 => 3,
        PixelFormat::L8 => 1,
        _ => return Err("unsupported pixel format".into()),
    };
    let (w, h) = (info.width as usize, info.height as usize);
    let transform = Transform::new([src.width, src.height], [w, h], roi);
    let [ox, oy, cw, ch] = transform.crop;
    let [dw, dh] = transform.scaled;
    let mut rgb = vec![114. / 255.; AREA * 3];
    // Letterbox with centered pixel sampling, planar RGB in [0,1].
    for y in 0..dh {
        let sy = oy + (2 * y + 1) * ch / (2 * dh);
        for x in 0..dw {
            let sx = ox + (2 * x + 1) * cw / (2 * dw);
            let pos = (sy * w + sx) * channels;
            let i = (y + (SIZE - dh) / 2) * SIZE + x + (SIZE - dw) / 2;
            for k in 0..3 {
                rgb[k * AREA + i] = pixels[pos + k.min(channels - 1)] as f32 / 255.;
            }
        }
    }
    Ok((rgb, transform))
}

#[derive(Clone, Copy)]
struct Person {
    index: usize,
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
fn people(data: &[f32], n: usize, threshold: u8) -> Result<Vec<Person>> {
    candidates(data, n, threshold, 84)
}
fn candidates(data: &[f32], n: usize, threshold: u8, channels: usize) -> Result<Vec<Person>> {
    if n == 0 || data.len() != channels * n {
        return Err("invalid output".into());
    }
    let mut candidates = Vec::new();
    for i in 0..n {
        let score = data[4 * n + i];
        if !score.is_finite() {
            return Err("invalid confidence".into());
        }
        if score < threshold as f32 / 100.
            || channels == 84 && (5..84).any(|k| data[k * n + i] > score)
        {
            continue;
        }
        let (w, h) = (data[2 * n + i], data[3 * n + i]);
        if w > 0. && h > 0. {
            candidates.push(Person {
                index: i,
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
    Ok(kept)
}
fn detect(session: &mut Session, jpeg: &[u8], roi: Roi, threshold: u8) -> Result<Predictions> {
    let (rgb, t) = preprocess(jpeg, roi)?;
    let input = Tensor::from_array(([1, 3, SIZE, SIZE], rgb))?;
    let start = Instant::now();
    let out = session.run(ort::inputs![input])?;
    let ms = start.elapsed().as_millis() as u32;
    let (shape, data) = out[0].try_extract_tensor::<f32>()?;
    if shape.len() != 3 || shape[0] != 1 || shape[1] != 84 {
        return Err("wrong model".into());
    }
    let persons = people(data, shape[2] as usize, threshold)?
        .into_iter()
        .filter_map(|p| Some((t.project(p)?, p.score)))
        .enumerate()
        .map(|(i, (bbox, confidence))| Detection {
            id: i + 1,
            confidence,
            bbox,
        })
        .collect();
    Ok(Predictions {
        image_width: t.original[0],
        image_height: t.original[1],
        persons,
        inference_ms: ms,
    })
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

pub fn worker(check: bool, pose: bool, hands: bool) -> Result<()> {
    let dir = std::env::current_exe()?.parent().unwrap().join("ai");
    let lib = dir.join(library());
    let model = dir.join(if hands {
        hands::MODEL
    } else if pose {
        "yolo11n-pose.onnx"
    } else {
        "yolo11n.onnx"
    });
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
        people(data, shape[2] as usize, 40)?;
        println!("OK: ONNX Runtime CPU + YOLO11n inference");
        let mut ps = Session::builder()?
            .with_intra_threads(2)?
            .commit_from_file(dir.join("yolo11n-pose.onnx"))?;
        let blank = Tensor::from_array(([1, 3, SIZE, SIZE], vec![0f32; AREA * 3]))?;
        let preds = ps.run(ort::inputs![blank])?;
        let (shape, data) = preds[0].try_extract_tensor::<f32>()?;
        pose::parse(
            shape,
            data,
            40,
            &Transform::new([640; 2], [640; 2], Roi::default()),
        )?;
        println!("YOLO11n-Pose output {shape:?}");
        let mut hs = Session::builder()?
            .with_intra_threads(2)?
            .commit_from_file(dir.join(hands::MODEL))?;
        let mut jpeg = Vec::new();
        jpeg_encoder::Encoder::new(&mut jpeg, 85).encode(
            &[128; 64 * 64 * 3],
            64,
            64,
            jpeg_encoder::ColorType::Rgb,
        )?;
        hands::run(
            &mut hs,
            &jpeg,
            hands::Request {
                prompts: hands::Prompts { visual: None },
                crops: vec![[16., 16., 48., 48.]],
                roi: Roi::default(),
            },
        )?;
        println!("OK: YOLOE hands-v1 inference");
        return Ok(());
    }
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    output.write_all(b"LV43")?;
    output.flush()?;
    let mut header = [0; 4];
    while input.read_exact(&mut header).is_ok() {
        let size = u32::from_le_bytes(header) as usize;
        if !(4..=8 * 1024 * 1024).contains(&size) {
            return Err("invalid input".into());
        }
        if hands {
            let mut len = [0; 4];
            input.read_exact(&mut len)?;
            let len = u32::from_le_bytes(len) as usize;
            if len > 65536 {
                return Err("invalid request".into());
            }
            let mut buf = vec![0; len];
            input.read_exact(&mut buf)?;
            let mut jpeg = vec![0; size];
            input.read_exact(&mut jpeg)?;
            let json = serde_json::to_vec(&hands::run(
                &mut session,
                &jpeg,
                serde_json::from_slice(&buf)?,
            )?)?;
            output.write_all(&(json.len() as u32).to_le_bytes())?;
            output.write_all(&json)?;
            output.flush()?;
            continue;
        }
        let mut raw = [0u16; 4];
        for v in &mut raw {
            let mut buf = [0; 2];
            input.read_exact(&mut buf)?;
            *v = u16::from_le_bytes(buf)
        }
        let roi = Roi(raw);
        if !roi.valid() {
            return Err("invalid ROI".into());
        }
        let mut threshold = [0];
        input.read_exact(&mut threshold)?;
        if !(1..=99).contains(&threshold[0]) {
            return Err("invalid threshold".into());
        }
        let mut jpeg = vec![0; size];
        input.read_exact(&mut jpeg)?;
        let json = if pose {
            serde_json::to_vec(&pose::detect(&mut session, &jpeg, roi, threshold[0])?)?
        } else {
            serde_json::to_vec(&detect(&mut session, &jpeg, roi, threshold[0])?)?
        };
        output.write_all(&(json.len() as u32).to_le_bytes())?;
        output.write_all(&json)?;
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
    assert_eq!(people(&data, 4, 40).unwrap().len(), 2);
    assert_eq!(people(&[0.; 84], 1, 40).unwrap().len(), 0);
    assert!(people(&[], 0, 40).is_err());
    assert_eq!(people(&data, 4, 85).unwrap().len(), 1);
    assert!(people(&data, 4, 95).unwrap().is_empty());
}

#[test]
fn map_roi_and_letterbox() {
    let t = Transform::new([2560, 1440], [1280, 720], Roi([2500, 2500, 7500, 7500]));
    let p = Person {
        index: 0,
        x: 0.,
        y: 140.,
        w: 640.,
        h: 360.,
        score: 1.,
    };
    assert_eq!(t.project(p), Some([640., 360., 1920., 1080.]));
    assert_eq!(
        t.project(Person {
            y: 10.,
            h: 30.,
            ..p
        }),
        None
    );
    assert_eq!(
        t.project(Person {
            x: 320.,
            w: 500.,
            ..p
        }),
        Some([1280., 360., 1920., 1080.])
    );
    let portrait = Transform::new([800, 1600], [800, 1600], Roi::default());
    assert_eq!(
        portrait.project(Person {
            x: 160.,
            y: 0.,
            w: 320.,
            h: 640.,
            ..p
        }),
        Some([0., 0., 800., 1600.])
    );
}
#[test]
fn reject_invalid_regions() {
    for r in [
        [0, 0, 10001, 500],
        [10, 0, 5, 600],
        [0, 0, 500, 199],
        [0, 0, 0, 0],
    ] {
        assert!(!Roi(r).valid())
    }
    assert!(Roi::default().valid());
}
