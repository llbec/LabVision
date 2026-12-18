// Same crop and same backbone for both prompt types. No result goes to the alert engine.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(crate) const MODEL: &str = "yoloe-hands-v1.onnx";
const SIDE: usize = 320;
const DIM: usize = 512;
#[derive(Serialize, Deserialize)]
pub(crate) struct Prompts {
    pub visual: Option<[String; 2]>,
}
impl Prompts {
    pub fn decode(&self) -> Option<Vec<f32>> {
        let Some(pair) = &self.visual else {
            return Some(vec![0.; 2 * DIM]);
        };
        if pair[0] == pair[1] {
            return None;
        }
        let mut refs = Vec::with_capacity(2 * DIM);
        for s in pair {
            let bytes = STANDARD.decode(s).ok()?;
            if bytes.len() != 4 * DIM {
                return None;
            }
            let vector = bytes
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                .collect::<Vec<_>>();
            let norm = vector.iter().map(|x| x * x).sum::<f32>();
            if !(0.98..=1.02).contains(&norm) {
                return None;
            }
            refs.extend(vector);
        }
        Some(refs)
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Request {
    pub prompts: Prompts,
    pub crops: Vec<[f32; 4]>,
    pub roi: Roi,
}
struct Frame {
    rgb: Vec<u8>,
    w: usize,
    h: usize,
    channels: usize,
}
impl Frame {
    fn decode(jpeg: &[u8]) -> Result<Self> {
        let mut d = Decoder::new(jpeg);
        d.set_max_decoding_buffer_size(64 * 1024 * 1024);
        let rgb = d.decode()?;
        let info = d.info().ok_or("invalid JPEG")?;
        let channels = match info.pixel_format {
            PixelFormat::RGB24 => 3,
            PixelFormat::L8 => 1,
            _ => return Err("invalid pixel format".into()),
        };
        Ok(Self {
            rgb,
            w: info.width as usize,
            h: info.height as usize,
            channels,
        })
    }
    // The center half is the prompt mask. Outside the ROI is always padded.
    fn patch(&self, r: [f32; 4], roi: Roi) -> Vec<f32> {
        let mut input = vec![114. / 255.; 3 * SIDE * SIDE];
        let [x, y, right, bottom] = roi.0.map(usize::from);
        let coords = |a: f32, b: f32, i: usize| {
            (a + (b - a) * (2. * (i as f32 + 0.5) / SIDE as f32 - 0.5)).floor() as isize
        };
        for j in 0..SIDE {
            let sy = coords(r[1], r[3], j) as usize;
            if sy < y * self.h / 10000 || sy >= bottom * self.h / 10000 {
                continue;
            }
            for i in 0..SIDE {
                let sx = coords(r[0], r[2], i) as usize;
                if sx < x * self.w / 10000 || sx >= right * self.w / 10000 {
                    continue;
                }
                let pos = (sy * self.w + sx) * self.channels;
                for c in 0..3 {
                    input[c * SIDE * SIDE + j * SIDE + i] =
                        self.rgb[pos + c.min(self.channels - 1)] as f32 / 255.;
                }
            }
        }
        input
    }
}

fn classify(scores: [f32; 2]) -> Value {
    let [worn, bare] = scores;
    let status = if worn.max(bare) < 0.25 || (worn - bare).abs() < 0.10 {
        "unknown"
    } else if worn > bare {
        "worn"
    } else {
        "bare"
    };
    json!({"status":status,"worn":worn,"bare":bare})
}
fn scores(boxes: &[f32], n: usize) -> Result<[f32; 4]> {
    if n == 0 || boxes.len() != 8 * n || boxes.iter().any(|x| !x.is_finite()) {
        return Err("invalid hand detections".into());
    }
    let mut best = [0f32; 4];
    for i in 0..n {
        let [x, y, w, h] = [boxes[i], boxes[n + i], boxes[2 * n + i], boxes[3 * n + i]];
        // Ignore other objects in the context margin and tiny incidental matches.
        if !(80.0..=240.).contains(&x) || !(80.0..=240.).contains(&y) || w < 24. || h < 24. {
            continue;
        }
        for k in 0..4 {
            best[k] = best[k].max(boxes[(4 + k) * n + i]);
        }
    }
    Ok(best)
}
pub(super) fn run(session: &mut Session, jpeg: &[u8], req: Request) -> Result<Value> {
    let start = Instant::now();
    let refs = req.prompts.decode().ok_or("invalid visual prompts")?;
    let frame = Frame::decode(jpeg)?;
    let mut results = Vec::new();
    for crop in req.crops {
        let image = Tensor::from_array(([1, 3, SIDE, SIDE], frame.patch(crop, req.roi)))?;
        let visual = Tensor::from_array(([1, 2, DIM], refs.clone()))?;
        let outputs = session.run(ort::inputs!["image"=>image,"visual"=>visual])?;
        let (shape, data) = outputs["boxes"].try_extract_tensor::<f32>()?;
        if shape.len() != 3 || shape[0] != 1 || shape[1] != 8 {
            return Err("invalid YOLOE output".into());
        }
        let [w, b, vw, vb] = scores(data, shape[2] as usize)?;
        let (_, embedding) = outputs["embedding"].try_extract_tensor::<f32>()?;
        if embedding.len() != DIM || embedding.iter().any(|x| !x.is_finite()) {
            return Err("invalid embedding".into());
        }
        let bytes: Vec<_> = embedding.iter().flat_map(|x| x.to_le_bytes()).collect();
        results.push(json!({"text":classify([w,b]),"visual":req.prompts.visual.as_ref().map(|_|classify([vw,vb])),"embedding":STANDARD.encode(bytes)}))
    }
    Ok(json!({"results":results,"elapsed_ms":start.elapsed().as_millis(),"version":"hands-v1"}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ambiguous_or_weak_matches_are_unknown() {
        for (pair, expected) in [
            ([0.24, 0.], "unknown"),
            ([0.75, 0.81], "unknown"),
            ([0.25, 0.], "worn"),
            ([0.1, 0.5], "bare"),
        ] {
            assert_eq!(classify(pair)["status"], expected);
        }
    }

    #[test]
    fn excludes_context_and_small_boxes() {
        let mut row = [160., 160., 50., 50., 0.6, 0.2, 0.1, 0.9];
        assert_eq!(scores(&row, 1).unwrap(), row[4..]);
        row[0] = 79.;
        assert_eq!(scores(&row, 1).unwrap(), [0.; 4]);
        row[0] = 100.;
        row[2] = 23.;
        assert_eq!(scores(&row, 1).unwrap(), [0.; 4]);
        row[2] = f32::NAN;
        assert!(scores(&row, 1).is_err());
    }

    #[test]
    fn prompts_require_two_distinct_unit_vectors() {
        let mut bytes = vec![0; 4 * DIM];
        let zero = STANDARD.encode(&bytes);
        bytes[..4].copy_from_slice(&1f32.to_le_bytes());
        let a = STANDARD.encode(&bytes);
        bytes[..4].copy_from_slice(&(-1f32).to_le_bytes());
        let decode = |b| {
            Prompts {
                visual: Some([a.clone(), b]),
            }
            .decode()
        };
        assert_eq!(decode(STANDARD.encode(bytes)).unwrap().len(), 2 * DIM);
        for invalid in [zero, a.clone(), "!!!".into()] {
            assert!(decode(invalid).is_none());
        }
    }
}
